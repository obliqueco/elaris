extern "C" int32_t elaris_ladybird_discard(ElarisLadybirdView* handle, int32_t memory_pressure, int32_t force) {
    if (!handle)
        return fail("view is required");
    if (!on_owner_thread(handle->bridge))
        return fail("tabs must be put to sleep on the initialization thread");
    auto reason = memory_pressure ? WebView::ViewImplementation::DiscardReason::MemoryPressure
                                  : WebView::ViewImplementation::DiscardReason::Inactivity;
    handle->discard_for_memory_pressure = memory_pressure != 0;
    handle->discard_forced = force != 0;
    auto blockers = handle->view->discard_blockers(reason, MonotonicTime::now());
    if (force ? has_flag(blockers, WebView::DiscardBlockers::Visible) : blockers != WebView::DiscardBlockers::None) {
        emit_discard(*handle, false);
        return succeed();
    }
    // The tab's pages save the state of their history entries first, then on_discard_requested runs.
    handle->discard_requested_by_host = true;
    handle->view->request_discard(reason);
    return succeed();
}

extern "C" int32_t elaris_ladybird_restore_discarded(ElarisLadybirdView* handle) {
    if (!handle)
        return fail("view is required");
    if (!on_owner_thread(handle->bridge))
        return fail("tabs must wake on the initialization thread");
    auto discarded = s_discarded_tabs.find(handle->id);
    if (discarded == s_discarded_tabs.end())
        return 0;
    if (discarded->second.session.ptr() != &handle->view->session() || handle->view->session().retired())
        return fail("discarded tab cannot cross browsing sessions");
    auto tab = AK::move(discarded->second);
    s_discarded_tabs.erase(discarded);
    handle->view->restore_state_of_discarded_tab(tab.state_id);
    if (handle->view->restore_session_history_from_snapshot(AK::move(tab.history)).is_error())
        return 0;
    if (tab.pending_load.has_value())
        handle->view->load_from_browser_ui(tab.pending_load.release_value());
    return 1;
}

extern "C" void elaris_ladybird_forget_discarded(uint64_t view_id) {
    auto discarded = s_discarded_tabs.find(view_id);
    if (discarded == s_discarded_tabs.end())
        return;
    WebView::ViewImplementation::forget_state_of_discarded_tab(discarded->second.state_id);
    s_discarded_tabs.erase(discarded);
}

extern "C" int32_t elaris_ladybird_take_screenshot(ElarisLadybirdView* handle, int32_t full) {
    if (!handle)
        return fail("view is required");
    if (!on_owner_thread(handle->bridge))
        return fail("screenshots must be taken on the initialization thread");
    auto type =
        full ? WebView::ViewImplementation::ScreenshotType::Full : WebView::ViewImplementation::ScreenshotType::Visible;
    auto weak_view = handle->view->make_weak_ptr();
    handle->view->take_screenshot(type)
        ->when_resolved([weak_view, handle](LexicalPath const& path) {
            if (weak_view)
                emit(handle, ELARIS_LADYBIRD_SCREENSHOT, path.string().characters(), 1);
        })
        .when_rejected([weak_view, handle](Error const& error) {
            if (weak_view)
                emit(handle, ELARIS_LADYBIRD_SCREENSHOT, ByteString::formatted("{}", error).characters(), 0);
        });
    return succeed();
}

extern "C" int32_t elaris_ladybird_selected_text(ElarisLadybirdView* handle, uint64_t request_id) {
    if (!handle)
        return fail("view is required");
    if (!on_owner_thread(handle->bridge))
        return fail("selected text must be read on the initialization thread");
    auto weak_view = handle->view->make_weak_ptr();
    handle->view->selected_text()->when_resolved(
        [weak_view = AK::move(weak_view), handle, request_id](ByteString const& selection) {
            if (!weak_view || !handle->bridge->callback)
                return;
            ElarisLadybirdEvent event{};
            event.kind = ELARIS_LADYBIRD_SELECTED_TEXT;
            event.view_id = handle->id;
            event.text = selection.is_empty() ? "" : selection.characters();
            event.request_id = request_id;
            handle->bridge->callback(handle->bridge->context, &event);
        });
    return succeed();
}

extern "C" int32_t elaris_ladybird_paste(ElarisLadybirdView* handle, ElarisLadybirdClipboard const* clipboard,
                                         int32_t plain_text_only) {
    if (!handle || !clipboard || (!clipboard->text && clipboard->text_length) ||
        (!clipboard->html && clipboard->html_length) || (!clipboard->png && clipboard->png_length))
        return fail("view and clipboard are required");
    if (!on_owner_thread(handle->bridge))
        return fail("edits must be sent on the initialization thread");

    // The engine reads the clipboard the application holds, so the paste puts its representations there first.
    Vector<Web::Clipboard::SystemClipboardRepresentation> representations;
    auto add = [&](String name, uint8_t const* bytes, size_t length) {
        if (length)
            representations.append(
                {.name = AK::move(name), .data = ByteString(reinterpret_cast<char const*>(bytes), length)});
    };
    add("text/plain"_string, clipboard->text, clipboard->text_length);
    add("text/html"_string, clipboard->html, clipboard->html_length);
    add("image/png"_string, clipboard->png, clipboard->png_length);
    if (representations.is_empty())
        return succeed();

    s_application->insert_clipboard_item(
        Web::Clipboard::SystemClipboardItem{.system_clipboard_representations = AK::move(representations)});
    handle->view->paste_from_clipboard(plain_text_only ? Web::Clipboard::PasteMode::PlainTextOnly
                                                       : Web::Clipboard::PasteMode::AllMimeTypes);
    return succeed();
}

extern "C" int32_t elaris_ladybird_answer_pointer_lock(ElarisLadybirdView* handle, int32_t granted) {
    if (!handle)
        return fail("view is required");
    if (!on_owner_thread(handle->bridge))
        return fail("pointer lock must be answered on the initialization thread");
    if (granted)
        handle->view->did_capture_pointer();
    else
        handle->view->exit_pointer_lock();
    return succeed();
}

extern "C" int32_t elaris_ladybird_release_pointer_lock(ElarisLadybirdView* handle) {
    if (!handle)
        return fail("view is required");
    if (!on_owner_thread(handle->bridge))
        return fail("pointer lock must be released on the initialization thread");
    handle->view->exit_pointer_lock();
    return succeed();
}

extern "C" int32_t elaris_ladybird_edit(ElarisLadybirdView* handle, ElarisEdit command, uint8_t const* bytes,
                                        size_t length) {
    if (!handle || !on_owner_thread(handle->bridge) || (!bytes && length))
        return fail("invalid edit");
    auto text = AK::StringView(reinterpret_cast<char const*>(bytes), length);
    auto& view = *handle->view;
    switch (command) {
    case ELARIS_EDIT_COPY:
        view.copy_selection();
        break;
    case ELARIS_EDIT_CUT:
        view.cut_selection();
        break;
    case ELARIS_EDIT_SELECT_ALL:
        view.select_all();
        break;
    case ELARIS_EDIT_MARK:
        view.set_marked_text_from_input_method(Utf16String::from_utf8(text));
        break;
    case ELARIS_EDIT_COMMIT:
        view.commit_text_from_input_method(Utf16String::from_utf8(text));
        break;
    default:
        return fail("unknown edit");
    }
    return succeed();
}

extern "C" int32_t elaris_ladybird_navigation_items(ElarisLadybirdView* handle, int32_t direction, uint64_t request) {
    if (!handle || !on_owner_thread(handle->bridge))
        return fail("session history requires a live view on the initialization thread");
    if (direction != -1 && direction != 1)
        return fail("invalid session history direction");

    AK::JsonArray items;
    for (auto const& target : handle->view->session_history_traversal_items(direction)) {
        AK::JsonObject item;
        item.set("step"sv, target.step);
        item.set("url"sv, target.url.to_string());
        items.must_append(AK::move(item));
    }
    auto json = items.serialized().to_byte_string();
    ElarisLadybirdEvent event{};
    event.kind = ELARIS_LADYBIRD_NAVIGATION_ITEMS;
    event.view_id = handle->id;
    event.request_id = request;
    event.text = json.characters();
    if (handle->bridge->callback)
        handle->bridge->callback(handle->bridge->context, &event);
    return succeed();
}

extern "C" int32_t elaris_ladybird_traverse_to_step(ElarisLadybirdView* handle, int32_t step) {
    if (!handle || !on_owner_thread(handle->bridge))
        return fail("session history requires a live view on the initialization thread");
    handle->view->traverse_the_history_to_step(step);
    return succeed();
}

extern "C" int32_t elaris_ladybird_reload(ElarisLadybirdView* handle) {
    if (!handle)
        return fail("view is required");
    if (!on_owner_thread(handle->bridge))
        return fail("navigation must run on the initialization thread");
    handle->view->reload();
    return succeed();
}

extern "C" int32_t elaris_ladybird_view_source(ElarisLadybirdView* handle) {
    if (!handle)
        return fail("view is required");
    if (!on_owner_thread(handle->bridge))
        return fail("view source must run on the initialization thread");
    if (!handle->view->can_view_source())
        return succeed();
    handle->source_requested = true;
    handle->view->get_source();
    return succeed();
}

extern "C" int32_t elaris_ladybird_reload_bypassing_cache(ElarisLadybirdView* handle) {
    if (!handle)
        return fail("view is required");
    if (!on_owner_thread(handle->bridge))
        return fail("navigation must run on the initialization thread");
    handle->view->reload(WebView::BypassCache::Yes);
    return succeed();
}

extern "C" int32_t elaris_ladybird_set_zoom(ElarisLadybirdView* handle, double zoom) {
    if (!handle)
        return fail("view is required");
    if (!on_owner_thread(handle->bridge))
        return fail("zoom must run on the initialization thread");
    if (!std::isfinite(zoom) || zoom <= 0)
        return fail("zoom must be finite and positive");
    handle->view->set_zoom(zoom);
    handle->page_zoom = handle->view->zoom_level();
    return succeed();
}

extern "C" int32_t elaris_ladybird_stop_loading(ElarisLadybirdView* handle) {
    if (!handle)
        return fail("view is required");
    if (!on_owner_thread(handle->bridge))
        return fail("navigation must run on the initialization thread");
    handle->view->stop_loading();
    cancel_authentication(*handle);
    return succeed();
}

extern "C" int32_t elaris_ladybird_traverse_history(ElarisLadybirdView* handle, int32_t delta) {
    if (!handle)
        return fail("view is required");
    if (!on_owner_thread(handle->bridge))
        return fail("navigation must run on the initialization thread");
    handle->view->traverse_the_history_by_delta(delta);
    return succeed();
}
