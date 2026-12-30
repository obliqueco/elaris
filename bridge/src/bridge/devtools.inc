// SPDX-License-Identifier: GPL-3.0-only

static void inspector_event(ElarisLadybirdView* handle, StringView kind, JsonObject payload = {}) {
    if (!handle->inspector)
        return;
    payload.set("kind"sv, kind);
    auto json = payload.serialized().to_byte_string();
    emit(handle, ELARIS_LADYBIRD_DEVTOOLS, {json.characters(), json.length()}, 0, handle->inspector->document);
}

static void attach_network(ElarisLadybirdView*);

static void inspector_error(ElarisLadybirdView* handle, StringView message) {
    JsonObject event;
    event.set("message"sv, message);
    inspector_event(handle, "error"sv, AK::move(event));
}

static void schedule_tree_refresh(Inspector& inspector) {
    if (inspector.tree_dirty && !inspector.tree_pending) {
        auto delay = std::clamp<size_t>(inspector.tree_size / 4, 400, 2000);
        inspector.refresh->start(AK::Duration::from_milliseconds(delay));
    }
}

static void inspector_tree(ElarisLadybirdView* handle, JsonObject const& tree) {
    auto& inspector = *handle->inspector;
    inspector.tree_pending = false;
    if (!inspector.elements_visible)
        return;
    struct Entry {
        JsonObject const* node;
        i64 parent;
    };
    Vector<Entry> pending;
    pending.append(Entry{&tree, 0});
    JsonArray nodes;
    while (!pending.is_empty()) {
        auto [node, parent] = pending.take_last();
        auto id = node->get_i64("id"sv).value_or(0);
        if (!id || node->has("pseudo-element"sv))
            continue;
        JsonObject row;
        row.set("parent"sv, parent);
        for (auto key : {"id"sv, "name"sv, "type"sv, "attributes"sv, "text"sv, "data"sv, "display"sv, "scrollable"sv}) {
            if (auto value = node->get(key); value.has_value())
                row.set(key, *value);
        }
        nodes.must_append(AK::move(row));
        if (auto children = node->get_array("children"sv); children.has_value()) {
            for (auto const& child : children->values().in_reverse()) {
                if (child.is_object())
                    pending.append(Entry{&child.as_object(), id});
            }
        }
    }
    inspector.tree_size = nodes.size();
    JsonObject event;
    event.set("nodes"sv, AK::move(nodes));
    inspector_event(handle, "tree"sv, AK::move(event));
    schedule_tree_refresh(inspector);
}

static void inspector_log(ElarisLadybirdView* handle, WebView::ConsoleOutput const& output) {
    JsonObject event;
    auto location = [&](WebView::StackFrame const& frame) {
        if (frame.file.has_value())
            event.set("file"sv, *frame.file);
        if (frame.line.has_value())
            event.set("line"sv, *frame.line);
    };
    if (auto log = output.output.get_pointer<WebView::ConsoleLog>()) {
        using Level = WebView::ConsoleLogLevel;
        auto error = log->level == Level::Error || log->level == Level::Assert ||
                     log->type == WebView::ConsoleLogType::LogPointError;
        event.set("level"sv, error ? "error"sv : log->level == Level::Warn ? "warn"sv : "log"sv);
        JsonArray args;
        for (auto const& value : log->arguments)
            args.must_append(value);
        event.set("args"sv, AK::move(args));
        if (log->location.has_value())
            location(*log->location);
    } else if (auto error = output.output.get_pointer<WebView::ConsoleError>()) {
        event.set("level"sv, "error"sv);
        event.set("message"sv, MUST(String::formatted("{}: {}", error->name, error->message)));
        if (!error->trace.is_empty())
            location(error->trace.first());
    } else if (auto trace = output.output.get_pointer<WebView::ConsoleTrace>()) {
        event.set("level"sv, "log"sv);
        event.set("message"sv, trace->label);
        if (!trace->stack.is_empty())
            location(trace->stack.first());
    } else {
        return;
    }
    inspector_event(handle, "console"sv, AK::move(event));
}

static String console_result(WebView::DebuggerValue const& value) {
    using Type = WebView::DebuggerValueType;
    switch (value.type) {
    case Type::Boolean:
        return value.boolean_value ? "true"_string : "false"_string;
    case Type::Number:
        return String::number(value.number_value);
    case Type::Null:
        return "null"_string;
    case Type::Object:
        return value.object_class;
    case Type::String:
    case Type::BigInt:
        return MUST(String::from_utf16_with_replacement_character(value.text));
    default:
        return "undefined"_string;
    }
}

static bool inspector_ready(ElarisLadybirdView* handle) {
    return handle->view->has_traversable() && handle->view->traversable().display_page();
}

static void refresh_inspector(ElarisLadybirdView* handle) {
    if (!handle->inspector || !handle->inspector->elements_visible || !inspector_ready(handle))
        return;
    auto& inspector = *handle->inspector;
    inspector.refresh->stop();
    inspector.tree_dirty = false;
    inspector.tree_pending = true;
    handle->view->page().async_watch_next_dom_change();
    inspect_dom_tree(*handle);
}

static void show_elements(ElarisLadybirdView* handle, bool visible) {
    auto& inspector = *handle->inspector;
    if (inspector.elements_visible == visible)
        return;
    inspector.elements_visible = visible;
    if (visible)
        return refresh_inspector(handle);
    inspector.refresh->stop();
    if (inspector_ready(handle))
        handle->view->set_listen_for_dom_mutations(false);
}

static void inspect_document(ElarisLadybirdView* handle) {
    static u64 next_document = 0;
    auto& inspector = *handle->inspector;
    inspector.document = ++next_document;
    inspector.overlay_node = 0;
    inspector.tree_size = 0;
    inspector.refresh->stop();
    inspector_event(handle, "reset"sv);
    if (!inspector_ready(handle))
        return;
    auto& view = *handle->view;
    view.stop_node_picker();
    refresh_inspector(handle);
}

static void detach_inspector(ElarisLadybirdView* handle) {
    if (!handle->inspector)
        return;
    handle->inspector->refresh->stop();
    handle->inspector.reset();
    auto& view = *handle->view;
    supersede_dom_trees(*handle);
    view.on_dom_mutation_received = nullptr;
    view.on_console_message = nullptr;
    view.on_network_request_started = nullptr;
    view.on_network_response_headers_received = nullptr;
    view.on_network_response_body_received = nullptr;
    view.on_network_request_finished = nullptr;
    if (!inspector_ready(handle))
        return;
    view.stop_node_picker();
    view.clear_highlighted_dom_node();
    view.clear_inspected_dom_node();
    view.set_listen_for_dom_mutations(false);
    view.did_disconnect_devtools_client();
}

using InspectorProperty = WebView::DOMNodeProperties::Type;

static void attach_inspector(ElarisLadybirdView* handle) {
    auto& view = *handle->view;
    if (handle->inspector)
        return;
    if (!inspector_ready(handle) || view.has_devtools_client()) {
        emit(handle, ELARIS_LADYBIRD_DEVTOOLS, R"({"kind":"unavailable"})");
        return;
    }
    cancel_element_pick(handle);
    finish_reader(handle);
    end_element_preview(handle);
    handle->inspector = std::make_unique<Inspector>();
    handle->inspector->refresh =
        Core::Timer::create_single_shot(AK::Duration::from_milliseconds(400), [handle] { refresh_inspector(handle); });
    view.on_dom_mutation_received = [handle](WebView::Mutation) {
        auto& inspector = *handle->inspector;
        if (!inspector.elements_visible || inspector.tree_dirty)
            return;
        inspector.tree_dirty = true;
        schedule_tree_refresh(inspector);
    };
    view.on_console_message = [handle](WebView::ConsoleOutput output) { inspector_log(handle, output); };
    view.did_connect_devtools_client();
    attach_network(handle);
    inspect_document(handle);
    view.start_sending_console_output(true, true);
}

static void list_inspector_sources(ElarisLadybirdView* handle, u64 document) {
    handle->view->retrieve_devtools_sources([handle, document, weak = std::weak_ptr(handle->snapshot_generation)](
                                                ErrorOr<Vector<Web::HTML::ScriptRegistryDescription>> result) {
        if (weak.expired() || !handle->inspector || handle->inspector->document != document)
            return;
        if (result.is_error())
            return inspector_error(handle, "Could not list page scripts."sv);
        JsonArray sources;
        for (auto const& source : result.value()) {
            JsonObject item;
            item.set("document"sv, source.id.document_id.value());
            item.set("script"sv, source.id.script_id);
            item.set("url"sv, MUST(String::from_utf16_with_replacement_character(source.display_url)));
            item.set("line"sv, source.source_start_line);
            item.set("inline"sv, source.is_inline_source);
            sources.must_append(AK::move(item));
        }
        JsonObject event;
        event.set("sources"sv, AK::move(sources));
        inspector_event(handle, "sources"sv, AK::move(event));
    });
}

static void inspector_source(ElarisLadybirdView* handle, u64 document, Web::HTML::ScriptRegistryIdentifier id) {
    auto& view = *handle->view;
    view.request_devtools_source(id, [handle, document, weak = std::weak_ptr(handle->snapshot_generation),
                                      id](ErrorOr<Web::HTML::ScriptRegistryContent> content) {
        if (weak.expired() || !handle->inspector || handle->inspector->document != document)
            return;
        if (content.is_error())
            return inspector_error(handle, "Script no longer available."sv);
        JsonObject event;
        event.set("document"sv, id.document_id.value());
        event.set("script"sv, id.script_id);
        event.set("text"sv, MUST(String::from_utf16_with_replacement_character(content.value().text)));
        inspector_event(handle, "source"sv, AK::move(event));
    });
}

static void inspect_property(ElarisLadybirdView* handle, Web::UniqueNodeID id, InspectorProperty property) {
    handle->view->inspect_dom_node(
        id, property, {}, {},
        [handle, id, document = handle->inspector->document,
         weak = std::weak_ptr(handle->snapshot_generation)](WebView::DOMNodeProperties result) {
            if (weak.expired() || !handle->inspector || handle->inspector->document != document)
                return;
            JsonObject event;
            event.set("node"sv, id.value());
            event.set("value"sv, AK::move(result.properties));
            auto kind = result.type == InspectorProperty::Layout          ? "layout"sv
                        : result.type == InspectorProperty::ComputedStyle ? "computed"sv
                                                                          : "styles"sv;
            inspector_event(handle, kind, AK::move(event));
        });
}

static void inspector_overlay(ElarisLadybirdView* handle, Web::UniqueNodeID id) {
    auto& view = *handle->view;
    handle->inspector->overlay_node = id.value();
    view.clear_highlighted_dom_node();
    request_element_overlay(view, id,
                            [handle, id, document = handle->inspector->document,
                             weak = std::weak_ptr(handle->snapshot_generation)](WebView::DOMNodeProperties result) {
                                if (weak.expired() || !handle->inspector || handle->inspector->document != document)
                                    return;
                                if (!result.properties.is_object() || handle->inspector->overlay_node != id.value())
                                    return;
                                auto const& layout = result.properties.as_object();
                                if (layout.get_i64("overlayNode"sv) != id.value())
                                    return;
                                if (!layout.get_bool("top"sv).value_or(true))
                                    handle->view->highlight_dom_node(id, {});
                                JsonObject event;
                                event.set("node"sv, id.value());
                                event.set("value"sv, AK::move(result.properties));
                                inspector_event(handle, "hover"sv, AK::move(event));
                            });
}

static void inspector_pick(ElarisLadybirdView* handle, bool pick, Web::DevicePixelPoint point) {
    auto& view = *handle->view;
    if (!view.is_node_picker_active()) {
        using Pick = DevTools::DevToolsDelegate::NodePickerEvent;
        view.start_node_picker([handle](Pick event) {
            if (!event.node_id.has_value())
                return;
            auto id = *event.node_id;
            JsonObject payload;
            payload.set("node"sv, id.value());
            if (event.type == Pick::Type::Picked) {
                handle->inspector->overlay_node = 0;
                handle->view->stop_node_picker();
                inspector_event(handle, "picked"sv, AK::move(payload));
                refresh_inspector(handle);
            } else if (event.type == Pick::Type::Hovered) {
                inspector_overlay(handle, id);
            }
        });
    }
    if (pick)
        view.node_picker_pick(point);
    else
        view.node_picker_hover(point);
}

extern "C" int32_t elaris_ladybird_devtools(ElarisLadybirdView* handle, uint64_t document, char const* command) {
    if (!handle || !on_owner_thread(handle->bridge) || !command)
        return fail("DevTools requires a view on the initialization thread");
    auto data = JsonValue::from_string(StringView{command, strlen(command)});
    if (data.is_error() || !data.value().is_object())
        return fail("invalid DevTools command");
    auto const& args = data.value().as_object();
    auto kind = args.get_string("kind"sv).value_or({});
    auto& view = *handle->view;
    if (kind == "open"sv) {
        attach_inspector(handle);
        if (handle->inspector)
            show_elements(handle, true);
        if (handle->inspector && args.get_bool("context"sv).value_or(false))
            view.inspect_context_menu_element();
        return succeed();
    }
    if (kind == "close"sv) {
        detach_inspector(handle);
        return succeed();
    }
    if (kind == "record"sv) {
        if (handle->inspector)
            handle->inspector->recording = args.get_bool("enabled"sv).value_or(true);
        return succeed();
    }
    if (kind == "elements"sv) {
        if (handle->inspector)
            show_elements(handle, args.get_bool("visible"sv).value_or(false));
        return succeed();
    }
    if (!handle->inspector || document != handle->inspector->document || !inspector_ready(handle))
        return succeed();
    auto id = Web::UniqueNodeID(args.get_i64("node"sv).value_or(0));
    auto text = args.get_string("text"sv).value_or({});
    auto edited = [handle, document, weak = std::weak_ptr(handle->snapshot_generation)](
                      IPC::ReplyOr<Optional<Web::UniqueNodeID>> result) {
        if (weak.expired() || !handle->inspector || handle->inspector->document != document)
            return;
        if (result.is_error() || !result.value().has_value())
            inspector_error(handle, "The node could not be edited."sv);
        else
            inspector_event(handle, "edited"sv);
        refresh_inspector(handle);
    };
    if (kind == "refresh"sv)
        refresh_inspector(handle);
    else if (kind == "sources"sv)
        list_inspector_sources(handle, document);
    else if (kind == "source"sv)
        inspector_source(
            handle, document,
            {Web::UniqueNodeID(args.get_i64("document"sv).value_or(0)), args.get_u64("script"sv).value_or(0)});
    else if (kind == "evaluate"sv)
        view.js_console_input(text, [handle, document, weak = std::weak_ptr(handle->snapshot_generation)](
                                        ErrorOr<WebView::DebuggerValue> value) {
            if (weak.expired() || !handle->inspector || handle->inspector->document != document)
                return;
            if (value.is_error())
                return inspector_error(handle, "Could not evaluate the expression."sv);
            JsonObject event;
            event.set("level"sv, "result"sv);
            event.set("message"sv, console_result(value.value()));
            inspector_event(handle, "console"sv, AK::move(event));
        });
    else if (kind == "hover"sv || kind == "pick"sv)
        inspector_pick(handle, kind == "pick"sv, {args.get_i32("x"sv).value_or(0), args.get_i32("y"sv).value_or(0)});
    else if (kind == "clear"sv) {
        handle->inspector->overlay_node = 0;
        view.stop_node_picker();
        view.clear_highlighted_dom_node();
        JsonObject event;
        event.set("node"sv, 0);
        event.set("value"sv, JsonObject{});
        inspector_event(handle, "hover"sv, AK::move(event));
    } else if (kind == "highlight"sv)
        inspector_overlay(handle, id);
    else if (kind == "inspect"sv) {
        inspect_property(handle, id, InspectorProperty::AppliedStyleRules);
        inspect_property(handle, id, InspectorProperty::ComputedStyle);
        inspect_property(handle, id, InspectorProperty::Layout);
    } else if (kind == "attribute"sv) {
        auto name = args.get_string("name"sv).value_or({});
        WebView::Attribute attribute{Utf16FlyString::from_utf8(name), Utf16String::from_utf8(text)};
        view.add_dom_node_attributes(id, {&attribute, 1}, AK::move(edited));
    } else if (kind == "text"sv)
        view.set_dom_node_text(id, text, AK::move(edited));
    else
        return fail("unknown DevTools command");
    return succeed();
}
