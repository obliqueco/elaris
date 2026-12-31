// SPDX-License-Identifier: GPL-3.0-only

struct PickedStep {
    JsonObject const* node;
    JsonObject const* parent;
};

static void inspector_tree(ElarisLadybirdView*, JsonObject const&);

static void supersede_dom_trees(ElarisLadybirdView& handle) {
    handle.dom_tree_reader = nullptr;
    ++handle.dom_tree_generation;
}

static void inspect_dom_tree(ElarisLadybirdView& handle) {
    handle.view->inspect_dom_tree([&handle, weak = std::weak_ptr(handle.snapshot_generation),
                                   generation = ++handle.dom_tree_generation](ErrorOr<JsonValue> result) {
        if (weak.expired() || generation != handle.dom_tree_generation)
            return;
        JsonObject tree;
        if (!result.is_error() && result.value().is_object())
            tree = AK::move(result.value().as_object());
        if (handle.inspector)
            inspector_tree(&handle, tree);
        else if (auto reader = std::exchange(handle.dom_tree_reader, {}))
            reader(AK::move(tree));
    });
}

// Reads the page as it is now, in place of any read still under way.
static void read_dom_tree(ElarisLadybirdView& handle, Function<void(JsonObject)> reader) {
    supersede_dom_trees(handle);
    handle.dom_tree_reader = AK::move(reader);
    inspect_dom_tree(handle);
}

static bool is_element(JsonValue const& child) {
    return child.is_object() && child.as_object().get_string("type"sv) == "element"sv &&
           !child.as_object().has("pseudo-element"sv);
}

// Page rules cannot reach into a frame or shadow tree, so their nodes stand for the element that contains them.
template <typename Callback> static void for_each_embedded_tree(JsonObject const& element, Callback callback) {
    auto children = element.get_array("children"sv);
    if (!children.has_value())
        return;
    for (auto const& child : children->values()) {
        if (!child.is_object())
            continue;
        auto type = child.as_object().get_string("type"sv);
        if (type == "document"sv || type == "shadow-root"sv)
            callback(child.as_object());
    }
}

template <typename Callback> static void for_each_descendant(JsonObject const& tree, Callback callback) {
    Vector<JsonObject const*> pending;
    pending.append(&tree);
    while (!pending.is_empty()) {
        auto children = pending.take_last()->get_array("children"sv);
        if (!children.has_value())
            continue;
        for (auto const& child : children->values()) {
            if (!child.is_object())
                continue;
            if (!callback(child))
                return;
            pending.append(&child.as_object());
        }
    }
}

static bool is_picked(JsonObject const& element, Web::UniqueNodeID target) {
    if (element.get_i64("id"sv) == target.value())
        return true;
    bool found = false;
    for_each_embedded_tree(element, [&](JsonObject const& tree) {
        for_each_descendant(tree, [&](JsonValue const& child) {
            found |= child.as_object().get_i64("id"sv) == target.value();
            return !found;
        });
    });
    return found;
}

static bool find_picked_path(JsonObject const& parent, Web::UniqueNodeID target, Vector<PickedStep>& path,
                             unsigned depth) {
    auto children = parent.get_array("children"sv);
    if (!children.has_value() || depth >= 64)
        return false;
    for (auto const& child : children->values()) {
        if (!is_element(child))
            continue;
        auto const& node = child.as_object();
        if (is_picked(node, target) || find_picked_path(node, target, path, depth + 1)) {
            path.append({&node, &parent});
            return true;
        }
    }
    return false;
}

static Vector<StringView> element_classes(JsonObject const& element) {
    auto attributes = element.get_object("attributes"sv);
    auto classes = attributes.has_value() ? attributes->get_string("class"sv) : Optional<String const&>{};
    if (!classes.has_value())
        return {};
    return classes->bytes_as_string_view().split_view_if(is_ascii_space);
}

// The classes a rule can name. Their order gives each its bit in a class mask.
static Vector<StringView> rule_classes(JsonObject const& element) {
    Vector<StringView> classes;
    for (auto name : element_classes(element)) {
        bool simple = name.length() <= 80 &&
                      all_of(name, [](char c) { return is_ascii_alphanumeric(c) || c == '-' || c == '_'; });
        if (simple && !classes.contains_slow(name) && classes.size() < 8)
            classes.append(name);
    }
    return classes;
}

// How many elements carry each combination of the step's classes, as a bit mask over them.
struct ClassCounts {
    HashMap<u32, u32> masks;

    void add(Vector<StringView> const& wanted, Vector<StringView> const& classes) {
        u32 mask = 0;
        for (size_t bit = 0; bit < wanted.size(); ++bit)
            mask |= classes.contains_slow(wanted[bit]) ? 1u << bit : 0;
        ++masks.ensure(mask);
    }
    JsonArray json() const {
        JsonArray counts;
        for (auto const& [mask, count] : masks) {
            JsonArray entry;
            entry.must_append(mask);
            entry.must_append(count);
            counts.must_append(AK::move(entry));
        }
        return counts;
    }
};

// A page in quirks mode ignores the case of IDs and classes in rules, and the tree does not tell its mode.
static bool same_in_quirks_mode(StringView a, StringView b) {
    return a.equals_ignoring_ascii_case(b);
}

static bool is_html(JsonObject const& element) {
    return element.get_string("namespace"sv) == "http://www.w3.org/1999/xhtml"sv;
}

// The tag a rule for the element names. The tree has HTML tags in upper case and all others as written.
static Optional<String> rule_tag(JsonObject const& element) {
    auto name = element.get_string("name"sv);
    // What precedes a colon is a prefix, which rules leave out, or part of the name. The tree does not tell which.
    if (!name.has_value() || name->bytes().size() > 64 || name->contains(':'))
        return {};
    return is_html(element) ? name->to_ascii_lowercase() : *name;
}

enum class TagMatch { No, Unknown, Yes };

// Whether a rule that names `tag` applies to the element. Rules name no namespace, and only HTML ignores the case.
static TagMatch match_rule_tag(JsonObject const& element, StringView tag) {
    auto name = element.get_string("name"sv);
    if (!name.has_value())
        return TagMatch::No;
    auto local = name->bytes_as_string_view();
    auto colon = local.find(':');
    if (colon.has_value())
        local = local.substring_view(*colon + 1);
    if (is_html(element) ? !local.equals_ignoring_ascii_case(tag) : local != tag)
        return TagMatch::No;
    return colon.has_value() ? TagMatch::Unknown : TagMatch::Yes;
}

// An incomplete scan cannot establish that a name is unique. Reject the whole pick at the limit.
static Optional<JsonArray> describe_picked_path(JsonObject const& tree, Vector<PickedStep> const& path) {
    struct Description {
        String tag;
        Optional<String const&> id;
        Vector<StringView> classes;
        ClassCounts peers;
        // Classes that a rule may match on an element it was not counted for.
        u32 ambiguous{};
        unsigned same_id{};
    };
    Vector<Description> steps;
    for (auto const& picked : path) {
        auto tag = rule_tag(*picked.node);
        if (!tag.has_value())
            return {};
        Description step{tag.release_value(), {}, rule_classes(*picked.node), {}};
        if (auto attributes = picked.node->get_object("attributes"sv); attributes.has_value())
            step.id = attributes->get_string("id"sv);
        steps.append(AK::move(step));
    }

    size_t visited = 0;
    size_t elements = 0;
    Vector<JsonObject const*> pending;
    pending.append(&tree);
    while (!pending.is_empty()) {
        auto children = pending.take_last()->get_array("children"sv);
        if (!children.has_value())
            continue;
        for (auto const& child : children->values()) {
            if (++visited > 500'000)
                return {};
            if (!is_element(child))
                continue;
            if (++elements > 100'000)
                return {};
            auto const& node = child.as_object();
            pending.append(&node);
            auto classes = element_classes(node);
            auto attributes = node.get_object("attributes"sv);
            auto id = attributes.has_value() ? attributes->get_string("id"sv) : Optional<String const&>{};
            for (auto& step : steps) {
                if (auto match = match_rule_tag(node, step.tag); match != TagMatch::No) {
                    step.peers.add(step.classes, classes);
                    for (size_t bit = 0; bit < step.classes.size(); ++bit)
                        for (auto name : classes)
                            if ((match == TagMatch::Unknown || name != step.classes[bit]) &&
                                same_in_quirks_mode(name, step.classes[bit]))
                                step.ambiguous |= 1u << bit;
                }
                if (id.has_value() && step.id.has_value() && same_in_quirks_mode(*id, *step.id))
                    ++step.same_id;
            }
        }
    }

    JsonArray result;
    for (size_t i = 0; i < path.size(); ++i) {
        auto const& step = steps[i];
        ClassCounts siblings;
        unsigned position = 0;
        unsigned nth = 0;
        for (auto const& child : path[i].parent->get_array("children"sv)->values()) {
            if (!is_element(child))
                continue;
            auto const& node = child.as_object();
            auto match = match_rule_tag(node, step.tag);
            if (match == TagMatch::No)
                continue;
            // `nth-of-type` counts each namespace on its own, so a position could name both.
            if (match == TagMatch::Unknown || node.get_string("namespace"sv) != path[i].node->get_string("namespace"sv))
                return {};
            ++position;
            if (&node == path[i].node)
                nth = position;
            siblings.add(step.classes, element_classes(node));
        }
        JsonObject json;
        json.set("tag"sv, step.tag);
        json.set("nth"sv, nth);
        if (step.id.has_value() && step.id->bytes().size() <= 80 && step.same_id == 1)
            json.set("id"sv, *step.id);
        JsonArray classes;
        // An empty name keeps the bits of the others and never makes a rule.
        for (size_t bit = 0; bit < step.classes.size(); ++bit)
            classes.must_append(step.ambiguous & (1u << bit) ? ""sv : step.classes[bit]);
        json.set("classes"sv, AK::move(classes));
        json.set("peers"sv, step.peers.json());
        json.set("siblings"sv, siblings.json());
        result.must_append(AK::move(json));
    }
    return result;
}

static void element_geometry(ElarisLadybirdView&, WebView::DOMNodeProperties);

static void request_element_overlay(ElarisWebView& view, Web::UniqueNodeID id,
                                    DevTools::DevToolsDelegate::OnDOMNodePropertiesReceived callback) {
    JsonObject options;
    options.set("elarisOverlay"sv, true);
    view.inspect_dom_node(id, WebView::DOMNodeProperties::Type::Layout, {}, AK::move(options), AK::move(callback));
}

static bool element_document_current(ElarisLadybirdView& handle) {
    auto& view = *handle.view;
    return view.has_traversable() && view.traversable().display_page() &&
           handle.element_document == view.traversable().active_document().id();
}

static bool following_element(ElarisLadybirdView const& handle) {
    return handle.element_follow && handle.element_follow->is_active();
}

static void emit_element_outlines(ElarisLadybirdView& handle) {
    // The page answers at once but scrolls with its next frame, so these are about to be wrong.
    if (handle.wheel_due.has_value() && following_element(handle))
        return;
    auto json = handle.element_outlines.serialized().to_byte_string();
    bool same = handle.element_outlines_sent_for == handle.element_preview && handle.element_outlines_sent == json;
    if (same && following_element(handle))
        return;
    handle.element_outlines_changed = true;
    handle.element_outlines_sent = json;
    handle.element_outlines_sent_for = handle.element_preview;
    emit(&handle, ELARIS_LADYBIRD_ELEMENT_OVERLAY, {json.characters(), json.length()}, 0, handle.element_preview);
}

static void preview_nodes(ElarisLadybirdView& handle, Vector<Web::UniqueNodeID> nodes) {
    handle.element_overlay_nodes = AK::move(nodes);
    handle.element_outlines.clear();
    handle.element_outlines_moved = false;
    if (handle.element_overlay_nodes.is_empty())
        emit_element_outlines(handle);
    auto generation = ++handle.overlay_generation;
    for (auto id : handle.element_overlay_nodes)
        request_element_overlay(
            *handle.view, id,
            [&handle, weak = std::weak_ptr(handle.snapshot_generation), generation](WebView::DOMNodeProperties result) {
                if (!weak.expired() && generation == handle.overlay_generation)
                    element_geometry(handle, AK::move(result));
            });
}

// Outlines the picked node and the elements with its tag and the classes in the mask.
static void preview_matching_nodes(ElarisLadybirdView& handle, PickedNode const& picked, u32 mask) {
    // Each outline costs the page a layout query, and a page can hold thousands of matches.
    static constexpr size_t limit = 200;
    Vector<String> wanted;
    for (size_t bit = 0; bit < picked.classes.size(); ++bit)
        if (mask & (1u << bit))
            wanted.append(picked.classes[bit]);
    read_dom_tree(handle, [&handle, picked = picked.id, wanted = AK::move(wanted)](JsonObject tree) {
        if (!element_document_current(handle))
            return;
        Vector<JsonObject const*> elements;
        elements.append(&tree);
        JsonObject const* target = nullptr;
        for (size_t i = 0; i < elements.size(); ++i) {
            if (elements[i]->get_i64("id"sv) == picked.value())
                target = elements[i];
            if (auto children = elements[i]->get_array("children"sv); children.has_value())
                for (auto const& child : children->values())
                    if (is_element(child))
                        elements.append(&child.as_object());
        }
        auto tag = target ? rule_tag(*target) : Optional<String>{};
        if (!tag.has_value())
            return;
        auto matches = [&](JsonObject const& element) {
            auto classes = element_classes(element);
            return all_of(wanted, [&](auto const& name) { return classes.contains_slow(name.bytes_as_string_view()); });
        };
        Vector<Web::UniqueNodeID> nodes;
        if (matches(*target))
            nodes.append(picked);
        for (auto const* element : elements) {
            if (nodes.size() == limit)
                break;
            auto id = element->get_i64("id"sv);
            if (element == target || !id.has_value() || match_rule_tag(*element, *tag) == TagMatch::No)
                continue;
            if (matches(*element))
                nodes.append(Web::UniqueNodeID(*id));
        }
        preview_nodes(handle, AK::move(nodes));
    });
}

// Measures the outlined nodes again after they moved, once any reply from before has arrived.
static void refresh_element_outlines(ElarisLadybirdView& handle) {
    if (handle.element_overlay_nodes.is_empty())
        return;
    if (handle.element_outlines.size() < handle.element_overlay_nodes.size())
        handle.element_outlines_moved = true;
    else
        preview_nodes(handle, Vector<Web::UniqueNodeID>{handle.element_overlay_nodes});
}

static void measure_element(ElarisLadybirdView& handle) {
    // Another element can be under a pointer that stayed where it was.
    if (handle.hovering_element)
        handle.view->node_picker_hover(handle.element_hover_point);
    else if (handle.dom_tree_reader)
        return;
    refresh_element_outlines(handle);
}

// Keeps the outline on its element after a wheel. Ladybird moves the page over several frames once it has handled the
// wheel, and does not tell when it stops.
static void follow_element(ElarisLadybirdView& handle) {
    static constexpr auto interval = AK::Duration::from_milliseconds(50);
    static constexpr auto settle = AK::Duration::from_milliseconds(300);
    static constexpr auto limit = AK::Duration::from_seconds(2);
    if (!handle.element_preview || !handle.wheel_time.has_value() || following_element(handle))
        return;
    auto since = MonotonicTime::now() - *handle.wheel_time;
    if (since >= (handle.wheel_due.has_value() ? limit : settle))
        return;
    if (!handle.element_follow) {
        handle.element_follow = Core::Timer::create_repeating(interval, [&handle, weak = handle.view->make_weak_ptr()] {
            if (!weak)
                return;
            auto since = MonotonicTime::now() - *handle.wheel_time;
            if (since >= limit) {
                handle.wheel_due.clear();
                handle.element_follow->stop();
            } else if (handle.wheel_due.has_value() ||
                       handle.element_outlines.size() < handle.element_overlay_nodes.size()) {
                return;
            } else if (since >= settle && !handle.element_outlines_changed) {
                handle.element_follow->stop();
                return;
            }
            handle.element_outlines_changed = false;
            measure_element(handle);
        });
    }
    handle.element_follow->start();
}

static void wheel_sent(ElarisLadybirdView& handle, Optional<u64> event_id) {
    if (!event_id.has_value())
        return;
    handle.wheel_due = event_id;
    handle.wheel_time = MonotonicTime::now();
    follow_element(handle);
}

static void wheel_finished(ElarisLadybirdView& handle, u64 event_id) {
    if (handle.wheel_due.has_value() && *handle.wheel_due != event_id)
        return;
    handle.wheel_due.clear();
    handle.wheel_time = MonotonicTime::now();
    if (!handle.element_preview)
        return;
    follow_element(handle);
    measure_element(handle);
}

static void preview_hovered_node(ElarisLadybirdView& handle, i64 id) {
    handle.element_hovered_node = id;
    preview_nodes(handle, {Web::UniqueNodeID(handle.element_containers.get(id).value_or(id))});
}

// Finds which nodes sit in frames and shadow trees, so hovering outlines the element a pick would select.
static void read_element_containers(ElarisLadybirdView& handle) {
    auto now = MonotonicTime::now();
    if (handle.dom_tree_reader || (handle.element_containers_read.has_value() &&
                                   now - *handle.element_containers_read < AK::Duration::from_seconds(1)))
        return;
    handle.element_containers_read = now;
    read_dom_tree(handle, [&handle](JsonObject tree) {
        if (!element_document_current(handle))
            return;
        HashMap<i64, i64> containers;
        Vector<JsonObject const*> pending;
        pending.append(&tree);
        while (!pending.is_empty()) {
            auto const& parent = *pending.take_last();
            auto id = parent.get_i64("id"sv).value_or(0);
            if (&parent != &tree)
                for_each_embedded_tree(parent, [&](JsonObject const& embedded) {
                    for_each_descendant(embedded, [&](JsonValue const& child) {
                        if (auto node = child.as_object().get_i64("id"sv); node.has_value())
                            containers.set(*node, id);
                        return true;
                    });
                });
            if (auto children = parent.get_array("children"sv); children.has_value())
                for (auto const& child : children->values())
                    if (is_element(child))
                        pending.append(&child.as_object());
        }
        handle.element_containers = AK::move(containers);
        if (handle.element_hovered_node && handle.element_containers.contains(handle.element_hovered_node))
            preview_hovered_node(handle, handle.element_hovered_node);
    });
}

static void element_geometry(ElarisLadybirdView& handle, WebView::DOMNodeProperties result) {
    auto answered = handle.element_outlines.size();
    if (!element_document_current(handle) || answered >= handle.element_overlay_nodes.size() ||
        result.type != WebView::DOMNodeProperties::Type::Layout)
        return;
    JsonObject rect;
    auto const* layout = result.properties.is_object() ? &result.properties.as_object() : nullptr;
    auto node = layout ? layout->get_i64("overlayNode"sv) : Optional<i64>{};
    if (!node.has_value()) {
        // An engine without the overlay query inspected the node instead.
        handle.view->clear_inspected_dom_node();
        handle.view->highlight_dom_node(handle.element_overlay_nodes.first(), {});
    } else if (*node != handle.element_overlay_nodes[answered].value()) {
        return;
    } else if (layout->get_bool("top"sv).value_or(false)) {
        for (auto key : {"x"sv, "y"sv, "width"sv, "height"sv})
            rect.set(key, layout->get_double_with_precision_loss(key).value_or(0));
    } else if (handle.hovering_element && !handle.element_containers.contains(handle.element_hovered_node)) {
        read_element_containers(handle);
    }
    handle.element_outlines.must_append(AK::move(rect));
    if (handle.element_outlines.size() < handle.element_overlay_nodes.size())
        return;
    emit_element_outlines(handle);
    if (handle.element_outlines_moved)
        refresh_element_outlines(handle);
}

static void end_element_preview(ElarisLadybirdView* handle) {
    auto& view = *handle->view;
    if (handle->element_preview) {
        ++handle->overlay_generation;
        if (view.has_traversable() && view.traversable().display_page() && !view.has_devtools_client()) {
            if (handle->hovering_element)
                view.stop_node_picker();
            else
                view.clear_highlighted_dom_node();
            view.clear_inspected_dom_node();
        }
        if (!handle->element_pick_wait)
            supersede_dom_trees(*handle);
    }
    handle->element_preview = 0;
    if (handle->element_follow)
        handle->element_follow->stop();
    handle->element_overlay_nodes.clear();
    handle->element_outlines.clear();
    handle->element_hovered_node = 0;
    handle->element_containers.clear();
    handle->element_containers_read.clear();
    handle->hovering_element = false;
    handle->element_document.clear();
    handle->picked_nodes.clear();
}

static bool cancel_element_pick(ElarisLadybirdView*);

extern "C" int32_t elaris_ladybird_preview_element(ElarisLadybirdView* handle, uint64_t request_id, int32_t depth,
                                                   uint32_t classes, int32_t x, int32_t y) {
    if (!handle || !on_owner_thread(handle->bridge))
        return fail("element preview requires the initialization thread");
    auto& view = *handle->view;
    if (depth == -2) {
        cancel_element_pick(handle);
        end_element_preview(handle);
        return succeed();
    }
    if (!request_id || !view.has_traversable() || !view.traversable().display_page() || view.has_devtools_client() ||
        handle->inspector || handle->element_pick_wait)
        return succeed();
    if (depth >= 0) {
        if (!element_document_current(*handle) || static_cast<size_t>(depth) >= handle->picked_nodes.size())
            return succeed();
    } else if (!handle->hovering_element) {
        if (view.is_node_picker_active())
            return succeed();
        end_element_preview(handle);
        handle->element_document = view.traversable().active_document().id();
        handle->hovering_element = true;
        using Pick = DevTools::DevToolsDelegate::NodePickerEvent;
        view.start_node_picker([handle](Pick event) {
            if (event.type == Pick::Type::Hovered && event.node_id.has_value() && element_document_current(*handle))
                preview_hovered_node(*handle, event.node_id->value());
        });
        read_element_containers(*handle);
    }
    bool moved = std::exchange(handle->element_preview, request_id) != request_id;
    follow_element(*handle);
    if (depth >= 0) {
        supersede_dom_trees(*handle);
        if (classes)
            preview_matching_nodes(*handle, handle->picked_nodes[depth], classes);
        else
            preview_nodes(*handle, {handle->picked_nodes[depth].id});
    } else {
        handle->element_hover_point = {x, y};
        view.node_picker_hover(handle->element_hover_point);
        // The node picker reports only a change of node, and scrolling can move the same one.
        if (moved)
            refresh_element_outlines(*handle);
    }
    return succeed();
}

static bool cancel_element_pick(ElarisLadybirdView* handle) {
    auto wait = AK::move(handle->element_pick_wait);
    if (!wait)
        return false;
    wait->stop();
    if (handle->view->has_traversable() && handle->view->traversable().display_page())
        handle->view->stop_node_picker();
    supersede_dom_trees(*handle);
    handle->element_pick_id = 0;
    return true;
}

static void finish_element_pick(ElarisLadybirdView* handle, uint64_t request_id, std::string path = {}) {
    if (cancel_element_pick(handle))
        emit(handle, ELARIS_LADYBIRD_PICKED_ELEMENT, AK::move(path), 0, request_id);
}

static bool begin_element_pick(ElarisLadybirdView* handle, uint64_t request_id) {
    auto& view = *handle->view;
    if (!view.has_traversable() || !view.traversable().display_page() || view.has_devtools_client() ||
        handle->inspector || handle->element_pick_wait || view.is_node_picker_active())
        return false;
    auto scheme = view.traversable().active_document().creation_url().scheme();
    if (scheme != "https"sv && scheme != "http"sv)
        return false;
    handle->element_pick_wait = Core::Timer::create_single_shot(AK::Duration::from_seconds(5),
                                                                [weak = view.make_weak_ptr(), handle, request_id] {
                                                                    if (weak)
                                                                        finish_element_pick(handle, request_id);
                                                                });
    handle->element_pick_id = request_id;
    handle->element_pick_wait->start();
    return true;
}

// Reports the pick with whichever of `roots`, the body and the document element, keep the page from scrolling.
static void finish_with_scroll_locks(ElarisLadybirdView* handle, uint64_t request_id, JsonArray path,
                                     Vector<Web::UniqueNodeID> roots, size_t index = 0, JsonObject locked = {}) {
    static constexpr Array names{"body"sv, "html"sv};
    auto id = roots[index];
    handle->view->inspect_dom_node(
        id, WebView::DOMNodeProperties::Type::ComputedStyle, {}, {},
        [handle, request_id, weak = std::weak_ptr(handle->snapshot_generation), path = AK::move(path),
         roots = AK::move(roots), index, locked = AK::move(locked)](WebView::DOMNodeProperties result) mutable {
            if (weak.expired() || handle->element_pick_id != request_id)
                return;
            if (result.type != WebView::DOMNodeProperties::Type::ComputedStyle)
                return;
            if (result.properties.is_object()) {
                auto const& properties = result.properties.as_object();
                auto overflow = properties.get_string("overflow-y"sv);
                bool fixed = properties.get_string("position"sv) == "fixed"sv;
                if (fixed || overflow == "hidden"sv || overflow == "clip"sv)
                    locked.set(names[index], fixed);
            }
            if (++index < roots.size()) {
                finish_with_scroll_locks(handle, request_id, AK::move(path), AK::move(roots), index, AK::move(locked));
                return;
            }
            handle->view->clear_inspected_dom_node();
            JsonObject pick;
            pick.set("path"sv, AK::move(path));
            pick.set("locked"sv, AK::move(locked));
            auto json = pick.serialized().to_byte_string();
            finish_element_pick(handle, request_id, {json.characters(), json.length()});
        });
}

static void read_element_path(ElarisLadybirdView* handle, uint64_t request_id, Web::UniqueNodeID target) {
    read_dom_tree(*handle, [handle, request_id, target](JsonObject tree) {
        Vector<PickedStep> picked;
        if (!element_document_current(*handle) || !find_picked_path(tree, target, picked, 0) || picked.size() < 3) {
            finish_element_pick(handle, request_id);
            return;
        }
        auto path = describe_picked_path(tree, picked);
        Vector<PickedNode> nodes;
        for (auto const& step : picked) {
            PickedNode node{Web::UniqueNodeID(step.node->get_i64("id"sv).value_or(0)), {}};
            for (auto name : rule_classes(*step.node))
                node.classes.append(MUST(String::from_utf8(name)));
            nodes.append(AK::move(node));
        }
        if (!path.has_value() || any_of(nodes, [](auto const& node) { return node.id == Web::UniqueNodeID(0); })) {
            finish_element_pick(handle, request_id);
            return;
        }
        if (handle->picked_nodes.is_empty()) {
            auto roots = Vector<Web::UniqueNodeID>{nodes[nodes.size() - 2].id, nodes.last().id};
            handle->picked_nodes = AK::move(nodes);
            finish_with_scroll_locks(handle, request_id, path.release_value(), AK::move(roots));
            return;
        }
        JsonObject recheck;
        recheck.set("path"sv, path.release_value());
        auto json = recheck.serialized().to_byte_string();
        finish_element_pick(handle, request_id, {json.characters(), json.length()});
    });
}

extern "C" int32_t elaris_ladybird_pick_element(ElarisLadybirdView* handle, uint64_t request_id, int32_t x, int32_t y) {
    if (!handle || !on_owner_thread(handle->bridge))
        return fail("element picking requires a view on the initialization thread");
    end_element_preview(handle);
    if (!begin_element_pick(handle, request_id)) {
        emit(handle, ELARIS_LADYBIRD_PICKED_ELEMENT, {}, 0, request_id);
        return succeed();
    }
    auto& view = *handle->view;
    handle->element_document = view.traversable().active_document().id();
    using Pick = DevTools::DevToolsDelegate::NodePickerEvent;
    view.start_node_picker([handle, request_id](Pick pick) {
        if (pick.type != Pick::Type::Picked || !pick.node_id.has_value() || !element_document_current(*handle)) {
            finish_element_pick(handle, request_id);
            return;
        }
        read_element_path(handle, request_id, *pick.node_id);
    });
    view.node_picker_pick({x, y});
    return succeed();
}

extern "C" int32_t elaris_ladybird_recheck_element(ElarisLadybirdView* handle, uint64_t request_id, uint8_t depth) {
    if (!handle || !on_owner_thread(handle->bridge))
        return fail("element recheck requires a view on the initialization thread");
    if (!element_document_current(*handle) || depth >= handle->picked_nodes.size() ||
        !begin_element_pick(handle, request_id)) {
        emit(handle, ELARIS_LADYBIRD_PICKED_ELEMENT, {}, 0, request_id);
        return succeed();
    }
    read_element_path(handle, request_id, handle->picked_nodes[depth].id);
    return succeed();
}
