// History activation and the end of parsing can arrive in either order. Wait for both before reading source.
static void show_restored_source(ElarisLadybirdView* handle) {
    if (!handle->source_after_restore || handle->pending_restore_steps || handle->view->is_loading())
        return;
    handle->source_after_restore = false;
    auto& traversable = handle->view->traversable();
    if (traversable.active_document_is(traversable.session_history().current_entry()))
        elaris_ladybird_view_source(handle);
}

// Ladybird falls back to the focused document's viewport origin when no focused element is visible.
static bool use_selection_for_keyboard_menu(WebView::ViewImplementation const& view,
                                            WebView::ContextMenuRequest const& menu) {
    if (!menu.dictionary_lookup.has_value() || !menu.dictionary_lookup->baseline_origin.has_value() ||
        !view.has_traversable())
        return false;
    Gfx::IntRect viewport{{}, view.viewport_size().to_type<int>()};
    if (!viewport.contains(menu.dictionary_lookup_position))
        return false;

    auto const& traversable = view.traversable();
    auto const& id = traversable.focused_navigable_id();
    if (!id.has_value() || *id == traversable.id())
        return menu.widget_position.is_zero();

    auto frame = traversable.find(*id);
    if (!frame.has_value() || !frame->parent() || !frame->viewport_rect().has_value())
        return false;
    // The frame rect already includes local ancestors. Only its parent's local root needs translating.
    auto origin = (frame->viewport_rect()->location() + traversable.local_root_offset(*frame->parent())).to_type<int>();
    auto visible = frame->viewport_intersection().to_type<int>();
    return menu.widget_position == view.to_widget_position(origin) &&
           visible.contains(*menu.dictionary_lookup->baseline_origin - origin);
}

static int32_t create_view(ElarisLadybird* bridge, uint64_t view_id, WebView::BrowsingSession& session,
                           ElarisLadybirdView** out_view, WebView::CanonicalTraversable* popup = nullptr,
                           WebView::ViewImplementation* owner = nullptr, Optional<u64> sidebar_window = {}) {
    if (out_view)
        *out_view = nullptr;
    if (!bridge || !out_view || !s_application)
        return fail("invalid bridge or output pointer");
    if (!on_owner_thread(bridge))
        return fail("view creation must run on the initialization thread");
    if (session.retired())
        return fail("session has retired");
    if (bridge->clearing.contains(session.id()))
        return fail("session is clearing");
    auto theme = default_page_theme();
    if (theme.is_error())
        return fail("could not load Ladybird's Default.ini theme");

    auto size = owner                        ? WebView::ExtensionPopup::minimum_size.to_type<Web::DevicePixels>()
                : sidebar_window.has_value() ? Web::DevicePixelSize{320, 600}
                                             : Web::DevicePixelSize{1024, 768};
    auto result = ElarisWebView::create(theme.release_value(), size, session, popup, owner, sidebar_window);
    if (result.is_error())
        return fail("could not initialize Ladybird view");
    auto view = result.release_value();
    auto* handle = new ElarisLadybirdView{.bridge = bridge, .id = view_id, .view = AK::move(view)};
    bridge->views.push_back(handle);
    s_application->send_extensions(*handle);
    handle->view->on_activate_tab_and_window = [handle] {
        if (handle->id)
            emit(handle, ELARIS_LADYBIRD_ACTIVATE);
        else
            handle->activate_on_adoption = true;
    };
    if (session.is_private() == WebView::IsPrivate::Yes) {
        auto const& content_settings = WebView::Application::settings().content_settings();
        handle->view->set_private_force_dark_settings(content_settings.enable_force_dark,
                                                      bridge->private_force_dark_overrides);
    }
    if (auto dark = bridge->session_force_dark.find(session.id()); dark != bridge->session_force_dark.end())
        handle->view->set_force_dark_settings(dark->second.enabled, dark->second.overrides);
    // The callbacks live in the view, which the handle owns, so they never outlive it.

    install_form_pickers(*handle);
    handle->passkeys =
        std::make_unique<Elaris::PasskeyPrompter>(*handle->view, [handle](uint64_t id, std::string const& json) {
            emit(handle, ELARIS_LADYBIRD_PASSKEY, json, !json.empty(), id);
        });
    handle->view->on_request_permission = [handle](auto const& request, auto reply) {
        if (!permission_supported_by_elaris(request.name) || request.is_file || request.top_level_origin.is_opaque() ||
            !handle->bridge->callback || handle->view->session().retired() ||
            blocked_by_policy(*handle->bridge, handle->view->session(), request.name)) {
            reply(Web::Permissions::PromptOutcome::Cancelled);
            return;
        }
        auto id = request.document_id.value_or(handle->view->traversable().active_document().id());
        auto* document = active_permission_document(*handle, id);
        if (!document) {
            reply(Web::Permissions::PromptOutcome::Cancelled);
            return;
        }
        auto origin = document->origin().serialize().to_byte_string();
        auto generation = handle->view->session()
                              .permission_manager->site_permission(request.name, request.top_level_origin)
                              .decision_generation;
        handle->permissions.push_back(
            {++handle->bridge->next_request, id, request, generation, AK::move(reply), origin.characters()});
        if (handle->permissions.size() == 1)
            emit_permission_prompt(*handle);
    };
    handle->view->on_cancel_permission_prompts = [handle] {
        if (handle->permissions.empty())
            return;
        handle->permissions.clear();
        emit_permission_prompt(*handle);
    };
    install_accessibility(*handle);
    handle->view->on_request_external_url_confirmation = [handle](auto const& url, auto const& origin,
                                                                  auto const& application, auto reply) {
        if (!handle->id) {
            reply(false);
            return;
        }
        show_external_url(*handle, 1, to_utf8(url), origin.serialize().to_byte_string().characters(),
                          application.application_name().to_byte_string().characters(), AK::move(reply));
    };
    handle->view->on_tab_indicator_change = [handle](WebView::TabIndicator indicator, bool visible) {
        switch (indicator) {
        case WebView::TabIndicator::UsingLocation:
            emit(handle, ELARIS_LADYBIRD_PERMISSION_USE, "location", visible);
            break;
        case WebView::TabIndicator::UsingMicrophone:
            emit(handle, ELARIS_LADYBIRD_PERMISSION_USE, "microphone", visible);
            break;
        case WebView::TabIndicator::UsingCamera:
            emit(handle, ELARIS_LADYBIRD_PERMISSION_USE, "camera", visible);
            break;
        case WebView::TabIndicator::SharingDisplay:
            emit(handle, ELARIS_LADYBIRD_PERMISSION_USE, "display-capture", visible);
            break;
        case WebView::TabIndicator::PlayingAudio:
            // A change in a background session may leave Ladybird's global Now Playing state unchanged.
            handle->bridge->playback_dirty = true;
            emit(handle, ELARIS_LADYBIRD_PLAYING_AUDIO, {}, visible);
            break;
        }
    };
    handle->view->on_screen_wake_lock_state_changed = [handle](auto state) {
        emit(handle, ELARIS_LADYBIRD_SCREEN_WAKE_LOCK, {}, state == Web::ScreenWakeLockState::Acquired);
    };
    handle->view->on_new_web_view = [handle](auto activate, auto const& hints, auto& traversable) -> String {
        // The popup gets Ladybird's actual traversable, so window.opener and the returned WindowProxy
        // continue to work. A pending popup has no host view id until the tab strip adopts it.
        if (!handle->id || !handle->bridge->callback)
            return {};
        ElarisLadybirdView* child{};
        if (create_view(handle->bridge, 0, handle->view->session(), &child, &traversable) != 0)
            return {};
        child->popup_source = handle;
        child->popup_request = ++handle->bridge->next_request;
        ElarisLadybirdEvent event{};
        event.kind = ELARIS_LADYBIRD_POPUP;
        event.view_id = handle->id;
        event.request_id = child->popup_request;
        event.value = hints.popup ? 3 : activate == Web::HTML::ActivateTab::Yes;
        handle->bridge->callback(handle->bridge->context, &event);
        return child->view->handle();
    };
    if (popup || (!view_id && !owner)) {
        handle->view->on_close = [handle] {
            handle->popup_closed = true;
            cancel_authentication(*handle);
            handle->passkeys->abandon();
            cancel_permissions(*handle);
            cancel_external_url(*handle);
            emit(handle, ELARIS_LADYBIRD_POPUP_CLOSED);
        };
    }
    handle->view->on_finish_handling_mouse_event = [handle](auto const& event, auto result) {
        handle->view->did_finish_mouse_event(event.id);
        if (event.type != Web::MouseEvent::Type::MouseWheel)
            return;
        emit(handle, ELARIS_LADYBIRD_WHEEL_RESULT, {},
             result == Web::EventResult::Cancelled ? 1
                                                   : (result == Web::EventResult::HandledScrolledHorizontally ? 2 : 0));
        wheel_finished(*handle, event.id);
    };
    handle->view->on_fullscreen_window = [handle] { set_web_fullscreen(*handle, true); };
    handle->view->on_exit_fullscreen_window = [handle] { set_web_fullscreen(*handle, false); };
    handle->view->on_request_authentication = [handle](u64 id, URL::URL const& url, auto navigation) {
        auto origin = url.origin();
        if (!handle->id || handle->popup_closed || !handle->bridge->callback || handle->view->session().retired() ||
            !url.scheme().is_one_of("http"sv, "https"sv) || origin.is_opaque()) {
            handle->view->authentication_closed(id, {});
            return;
        }
        handle->authentication_id = id;
        handle->authentication_token = ++handle->bridge->next_request;
        auto same_site = navigation == WebView::ViewImplementation::NavigatesTopLevelTraversable::Yes ||
                         origin.is_same_site(handle->view->url().origin());
        emit(handle, ELARIS_LADYBIRD_AUTHENTICATION, origin.serialize().to_byte_string().characters(),
             same_site ? 1 : 2, handle->authentication_token);
    };
    handle->view->on_cancel_authentication_request = [handle](u64 id) {
        if (handle->authentication_id == id)
            clear_authentication(*handle);
    };
    handle->view->on_page_cover_change = [handle](bool covered) {
        handle->page_covered = covered;
        emit(handle, ELARIS_LADYBIRD_PAGE_COVER, {}, covered);
    };
    handle->view->on_request_alert = [handle](URL::Origin const&, auto const& message) {
        show_page_dialog(*handle, ELARIS_LADYBIRD_DIALOG_ALERT, to_utf8(message));
    };
    handle->view->on_request_confirm = [handle](URL::Origin const&, auto const& message) {
        show_page_dialog(*handle, ELARIS_LADYBIRD_DIALOG_CONFIRM, to_utf8(message));
    };
    handle->view->on_request_prompt = [handle](URL::Origin const&, auto const& message, auto const& default_text) {
        show_page_dialog(*handle, ELARIS_LADYBIRD_DIALOG_PROMPT, to_utf8(message), default_text);
    };
    handle->view->on_request_before_unload = [handle](auto const& source, auto complete) {
        cancel_authentication(*handle);
        show_page_dialog(*handle, ELARIS_LADYBIRD_DIALOG_BEFORE_UNLOAD,
                         {reinterpret_cast<char const*>(source.bytes().data()), source.bytes().size()}, {},
                         AK::move(complete));
    };
    handle->view->on_request_set_prompt_text = [handle](auto const& text) {
        if (handle->dialog.kind == ELARIS_LADYBIRD_DIALOG_PROMPT) {
            handle->dialog.prompt_text = text;
            emit_page_dialog(*handle);
        }
    };
    handle->view->on_request_accept_dialog = [handle] {
        if (handle->dialog.id)
            finish_page_dialog(*handle, true, handle->dialog.prompt_text);
        else
            finish_authentication(*handle);
    };
    handle->view->on_request_dismiss_dialog = [handle] {
        if (handle->dialog.id)
            finish_page_dialog(*handle, false);
        else
            finish_authentication(*handle);
    };
    handle->view->on_before_browser_initiated_navigation = [handle] {
        handle->load_after_restore.clear();
        handle->source_after_restore = false;
        ++*handle->snapshot_generation;
        cancel_authentication(*handle);
        finish_page_dialog(*handle, false);
        cancel_form_picker(*handle, true);
    };
    handle->view->on_link_hover = [handle](auto const& url) {
        emit(handle, ELARIS_LADYBIRD_HOVERED_LINK, to_utf8(url));
    };
    handle->view->on_link_unhover = [handle] { emit(handle, ELARIS_LADYBIRD_HOVERED_LINK); };
    handle->view->on_enter_tooltip_area = [handle](auto const& tooltip) {
        emit(handle, ELARIS_LADYBIRD_TOOLTIP, {tooltip.characters(), tooltip.length()});
    };
    handle->view->on_leave_tooltip_area = [handle] { emit(handle, ELARIS_LADYBIRD_TOOLTIP); };
    handle->view->on_show_validation_message = [handle](auto, auto const& message) {
        if (handle->view->traversable().has_system_focus())
            emit(handle, ELARIS_LADYBIRD_VALIDATION_MESSAGE, to_utf8(message));
    };
    handle->view->on_cursor_change = [handle](Gfx::Cursor const& cursor) {
        auto const* standard = cursor.get_pointer<Gfx::StandardCursor>();
        auto name = Gfx::standard_cursor_to_string(standard ? *standard : Gfx::StandardCursor::Arrow);
        emit(handle, ELARIS_LADYBIRD_CURSOR, {name.characters_without_null_termination(), name.length()});
    };
    handle->view->on_url_change = [handle](auto const& url) {
        ++*handle->snapshot_generation;
        if (url.equals(handle->view->url(), URL::ExcludeFragment::Yes))
            emit(handle, ELARIS_LADYBIRD_DOCUMENT_URL, to_utf8(url));
        emit(handle, ELARIS_LADYBIRD_NAVIGATION, to_utf8(url));
    };
    handle->view->on_theme_color_change = [handle](Gfx::Color color) {
        emit(handle, ELARIS_LADYBIRD_THEME_COLOR, {}, static_cast<int32_t>(color.value()));
    };
    handle->view->on_page_background_color_change = [handle](Gfx::Color color) {
        emit(handle, ELARIS_LADYBIRD_BACKGROUND_COLOR, {}, static_cast<int32_t>(color.value()));
    };
    handle->view->on_title_change = [handle](auto const& title) {
        emit(handle, ELARIS_LADYBIRD_TITLE, to_utf8(title));
    };
    handle->view->on_inspect_element_request = [handle](Web::UniqueNodeID id) {
        JsonObject event;
        event.set("node"sv, id.value());
        inspector_event(handle, "picked"sv, AK::move(event));
    };
    handle->view->on_loading_state_change = [handle](bool loading) {
        emit(handle, ELARIS_LADYBIRD_LOADING, {}, loading ? 1 : 0);
        if (!loading)
            show_restored_source(handle);
        if (!loading && handle->inspector)
            refresh_inspector(handle);
    };
    handle->view->on_favicon_change = [handle](Optional<Gfx::Bitmap const&> favicon, Optional<URL::URL const&>) {
        emit_favicon(handle, favicon);
    };
    handle->view->on_ready_to_paint = [handle] { emit(handle, ELARIS_LADYBIRD_FRAME); };
    // A sleeping tab comes back from the session history it reports.
    handle->view->set_reports_session_history(true);
    handle->view->on_discard_requested = [handle](u64 generation) {
        auto& view = *handle->view;
        bool requested = std::exchange(handle->discard_requested_by_host, false);
        if (!requested || s_discarded_tabs.contains(handle->id)) {
            view.did_decline_discard(generation);
            if (requested)
                emit_discard(*handle, false);
            return;
        }
        // Ladybird has the final say, as the tab may have started to do something the user would miss, unless the user
        // asked. A forced sleep keeps the tab's history but not its sessionStorage.
        auto state_id = view.keep_state_for_discarding(generation);
        if (!state_id.has_value() && !handle->discard_forced) {
            emit_discard(*handle, false);
            return;
        }
        s_discarded_tabs[handle->id] = DiscardedTab{view.session().make_weak_ptr(), view.session_history_snapshot(),
                                                    state_id.value_or(0), view.browser_ui_load_url().copy()};
        emit_discard(*handle, true);
    };
    handle->view->on_remote_layer = [handle](u64 context_id) {
        emit(handle, ELARIS_LADYBIRD_REMOTE_LAYER, {}, 0, context_id);
    };
    handle->view->on_navigation_state_change = [handle] {
        emit_translation(*handle);
        auto const& view = *handle->view;
        emit(handle, ELARIS_LADYBIRD_HISTORY, {},
             (view.can_navigate_back() ? ELARIS_LADYBIRD_HISTORY_BACK : 0) |
                 (view.can_navigate_forward() ? ELARIS_LADYBIRD_HISTORY_FORWARD : 0));
    };
    handle->view->on_top_level_navigation_commit = [handle] {
        cancel_element_pick(handle);
        end_element_preview(handle);
        supersede_dom_trees(*handle);
        cancel_reader(handle);
        if (handle->inspector)
            inspect_document(handle);
        forget_media_session(*handle, handle->view->traversable().active_document().id());
        ++*handle->snapshot_generation;
        cancel_authentication(*handle);
        cancel_external_url(*handle);
        set_web_fullscreen(*handle, false);
        if (handle->view->zoom_level() != handle->page_zoom)
            handle->view->set_zoom(handle->page_zoom);
        cancel_form_picker(*handle, true);
        emit(handle, ELARIS_LADYBIRD_NAVIGATION_COMMITTED, to_utf8(handle->view->url()));
        auto blocked = std::exchange(handle->view->blocked_document, {});
        if (handle->view->traversable().active_document().creation_url() == URL::about_error())
            emit(handle, ELARIS_LADYBIRD_LOAD_ERROR,
                 blocked == handle->view->url() ? "Elaris Shields blocked this page."
                                                : "This page could not be loaded.");
    };
    handle->view->on_web_content_crashed = [handle](auto) {
        handle->pending_restore_steps = 0;
        handle->load_after_restore.clear();
        handle->source_after_restore = false;
        forget_media_session(*handle);
        cancel_authentication(*handle);
        if (std::exchange(handle->page_covered, false))
            emit(handle, ELARIS_LADYBIRD_PAGE_COVER);
        set_web_fullscreen(*handle, false);
        handle->passkeys->abandon();
        handle->pending_tabs.clear();
        handle->menu_request = 0;
        handle->menu_target.clear();
        handle->menu_image_copyable = false;
        handle->pending_find_requests.clear();
        supersede_dom_trees(*handle);
        handle->source_requested = false;
        cancel_permissions(*handle);
        cancel_external_url(*handle);
        emit(handle, ELARIS_LADYBIRD_PERMISSION_USE, "location", false);
        emit(handle, ELARIS_LADYBIRD_PERMISSION_USE, "microphone", false);
        emit(handle, ELARIS_LADYBIRD_PERMISSION_USE, "camera", false);
        emit(handle, ELARIS_LADYBIRD_PERMISSION_USE, "display-capture", false);
        cancel_form_picker(*handle, false);
        handle->dialog = {};
        emit_page_dialog(*handle);
    };
    handle->view->on_crash_overlay_state_change = [handle](bool active) {
        auto const& view = *handle->view;
        if (!active) {
            emit(handle, ELARIS_LADYBIRD_CRASHED, {}, 0);
            return;
        }
        emit(handle, ELARIS_LADYBIRD_CRASHED, view.crash_overlay_failed_url().to_byte_string().characters(),
             view.crash_overlay_is_for_memory_limit() ? 2 : 1);
    };
    handle->view->on_browser_history_traversal_complete = [handle] {
        cancel_authentication(*handle);
        cancel_form_picker(*handle, true);
        emit(handle, ELARIS_LADYBIRD_NAVIGATION_COMMITTED, to_utf8(handle->view->url()));
    };
    handle->view->on_find_in_page = [handle](size_t current_match_index, Optional<size_t> const& total_match_count) {
        if (!handle->bridge->callback || handle->pending_find_requests.empty())
            return;
        ElarisLadybirdEvent event{};
        event.kind = ELARIS_LADYBIRD_FIND_RESULT;
        event.view_id = handle->id;
        event.text = "";
        event.request_id = handle->pending_find_requests.front();
        handle->pending_find_requests.pop_front();
        event.current_match_index = static_cast<uint64_t>(current_match_index);
        event.has_total_match_count = total_match_count.has_value();
        if (total_match_count.has_value())
            event.total_match_count = static_cast<uint64_t>(*total_match_count);
        handle->bridge->callback(handle->bridge->context, &event);
    };
    handle->view->on_open_tab = [handle](auto navigation, auto activate) {
        if (!handle->bridge->callback)
            return;
        auto url = to_utf8(navigation.descriptor.url);
        auto request = ++handle->bridge->next_request;
        handle->pending_tabs.emplace(request, AK::move(navigation));
        ElarisLadybirdEvent event{};
        event.kind = activate == Elaris::peek_disposition ? ELARIS_LADYBIRD_PEEK : ELARIS_LADYBIRD_NEW_TAB;
        if (activate == Elaris::mini_disposition)
            event.kind = ELARIS_LADYBIRD_MINI_LINK;
        else if (activate == Elaris::window_disposition)
            event.kind = ELARIS_LADYBIRD_WINDOW_LINK;
        event.view_id = handle->id;
        event.text = url.c_str();
        event.request_id = request;
        event.value = activate == Web::HTML::ActivateTab::Yes;
        handle->bridge->callback(handle->bridge->context, &event);
    };
    handle->view->on_copy = [handle](Web::Clipboard::SystemClipboardItem const& item, bool extension_copy) {
        if (!handle->bridge->callback)
            return;
        ElarisLadybirdClipboard copy{};
        for (auto const& representation : item.system_clipboard_representations) {
            auto* data = representation.data.get_pointer<ByteString>();
            if (!data || data->is_empty())
                continue;
            auto* bytes = reinterpret_cast<uint8_t const*>(data->characters());
            if (representation.name == "text/plain"sv) {
                copy.text = bytes;
                copy.text_length = data->length();
            } else if (!extension_copy && representation.name == "text/html"sv) {
                copy.html = bytes;
                copy.html_length = data->length();
            } else if (!extension_copy && representation.name == "image/png"sv) {
                copy.png = bytes;
                copy.png_length = data->length();
            }
        }
        if (!copy.text && !copy.html && !copy.png)
            return;
        ElarisLadybirdEvent event{};
        event.kind = ELARIS_LADYBIRD_CLIPBOARD;
        event.view_id = handle->id;
        event.text = copy.text ? reinterpret_cast<char const*>(copy.text) : "";
        event.value = extension_copy;
        event.clipboard = &copy;
        handle->bridge->callback(handle->bridge->context, &event);
    };
    // Ladybird only includes the selection baseline in page menus when the view accepts dictionary lookups.
    if (!handle->view->on_request_dictionary_lookup)
        handle->view->on_request_dictionary_lookup = [](WebView::DictionaryLookup const&, Gfx::IntPoint) {};
    handle->view->on_menu = [handle](WebView::ContextMenuRequest menu, Optional<URL::URL> highlight) {
        if (!handle->bridge->callback)
            return;
        auto target = menu.kind == WebView::ContextMenuKind::Link ? WebView::ContextMenuNavigationTarget::Link
                                                                  : WebView::ContextMenuNavigationTarget::Resource;
        handle->menu_target = handle->view->take_context_menu_navigation(menu.id, target);
        handle->menu_image_copyable = menu.kind == WebView::ContextMenuKind::Image && menu.image_can_be_copied;
        auto url = handle->menu_target.has_value() ? to_utf8(handle->menu_target->descriptor.url) : std::string{};
        auto selection = menu.selected_text.value_or(String{}).to_byte_string();
        auto highlight_url = highlight.has_value() ? to_utf8(*highlight) : std::string{};
        ByteString extension_menus;
        if (!menu.extension_menus.is_empty()) {
            AK::JsonArray extensions;
            for (auto const& extension : menu.extension_menus) {
                AK::JsonArray items;
                for (auto const& item : extension.items) {
                    AK::JsonObject object;
                    object.set("id"sv, item.id);
                    if (item.parent_id.has_value())
                        object.set("parent"sv, *item.parent_id);
                    object.set("type"sv, item.type);
                    object.set("title"sv, item.title);
                    object.set("enabled"sv, item.enabled);
                    object.set("checked"sv, item.checked);
                    MUST(items.append(move(object)));
                }
                AK::JsonObject object;
                object.set("id"sv, extension.extension_id);
                object.set("name"sv, extension.extension_name);
                object.set("items"sv, move(items));
                MUST(extensions.append(move(object)));
            }
            extension_menus = extensions.serialized().to_byte_string();
        }
        ElarisLadybirdEvent event{};
        event.extension_menus = extension_menus.is_empty() ? nullptr : extension_menus.characters();
        event.kind = ELARIS_LADYBIRD_CONTEXT_MENU;
        event.view_id = handle->id;
        event.request_id = handle->menu_request = ++handle->bridge->next_request;
        auto opener = handle->view->menu_opener();
        event.press = opener.press;
        if (opener.is_key && menu.kind == WebView::ContextMenuKind::Page &&
            use_selection_for_keyboard_menu(*handle->view, menu))
            menu.widget_position = menu.dictionary_lookup_position;
        event.caret[0] = menu.widget_position.x();
        event.caret[1] = menu.widget_position.y();
        event.text = url.c_str();
        event.selection = selection.characters();
        event.destination = highlight_url.empty() ? nullptr : highlight_url.c_str();
        event.value = (menu.kind == WebView::ContextMenuKind::Image ? 1 : 0) | (menu.is_editable ? 2 : 0) |
                      (handle->menu_image_copyable ? 128 : 0) | (menu.can_inspect_element ? 256 : 0) |
                      (menu.makes_link_to_highlight ? 512 : 0) | (opener.is_key ? 1024 : 0);
        if (menu.kind == WebView::ContextMenuKind::Media && menu.media.has_value()) {
            // Bits 4 to 64: the menu is for media, and what state that media is in.
            event.value |= 4;
            event.value |= menu.media->is_playing ? 8 : 0;
            event.value |= menu.media->is_muted ? 16 : 0;
            event.value |= menu.media->can_enter_picture_in_picture ? 32 : 0;
            event.value |= menu.media->is_picture_in_picture ? 64 : 0;
        }
        handle->bridge->callback(handle->bridge->context, &event);
    };
    handle->view->on_pointer_lock_change = [handle](bool locked, String const&) {
        if (!handle->bridge->callback)
            return;
        ElarisLadybirdEvent event{};
        event.kind = ELARIS_LADYBIRD_POINTER_LOCK;
        event.view_id = handle->id;
        event.value = locked;
        handle->bridge->callback(handle->bridge->context, &event);
    };
    handle->view->on_input_method_state_change = [handle] {
        if (!handle->bridge->callback)
            return;
        auto const& state = handle->view->input_method_state();
        ElarisLadybirdEvent event{};
        event.kind = ELARIS_LADYBIRD_IME_CARET;
        event.view_id = handle->id;
        event.value = state.is_enabled;
        if (state.caret_rect.has_value()) {
            auto rect = state.caret_rect->to_type<int>();
            event.caret[0] = rect.x();
            event.caret[1] = rect.y();
            event.caret[2] = rect.width();
            event.caret[3] = rect.height();
        }
        handle->bridge->callback(handle->bridge->context, &event);
    };
    *out_view = handle;
    return succeed();
}
