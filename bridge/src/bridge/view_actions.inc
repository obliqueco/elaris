extern "C" int32_t elaris_ladybird_set_display_refresh_rate(ElarisLadybirdView* view, double refresh_rate) {
    return elaris_ladybird_set_display_metadata(view, 0, refresh_rate);
}

extern "C" int32_t elaris_ladybird_set_display_metadata(ElarisLadybirdView* view, uint32_t display_id,
                                                        double refresh_rate) {
    if (!view || !(refresh_rate > 0.0) || !std::isfinite(refresh_rate))
        return fail("a view and positive finite display refresh rate are required");
    if (!on_owner_thread(view->bridge))
        return fail("display refresh rate must be set on the initialization thread");
    Optional<u64> hardware_display;
    if (display_id != 0)
        hardware_display = display_id;
    // No HDR headroom is advertised for SDR; zero is an invalid HDR value.
    view->view->set_display_metadata(hardware_display, refresh_rate, {});
    return succeed();
}

extern "C" void elaris_ladybird_did_refresh_display(ElarisLadybirdView* view, uint32_t display_id, int64_t time_ns,
                                                    uint32_t interval_ns) {
    if (!view || !on_owner_thread(view->bridge) || !display_id || time_ns <= 0 || !interval_ns)
        return;
    if (view->view->display_id().value_or(0) != display_id)
        return;
    WebView::Application::the().notify_compositor_display_refreshed(
        display_id, MonotonicTime{} + AK::Duration::from_nanoseconds(time_ns),
        AK::Duration::from_nanoseconds(interval_ns));
}

extern "C" int32_t elaris_ladybird_load(ElarisLadybirdView* handle, char const* url) {
    if (!handle || !url)
        return fail("view and URL are required");
    if (!on_owner_thread(handle->bridge))
        return fail("navigation must run on the initialization thread");
    auto parsed = URL::Parser::basic_parse(AK::StringView(url, std::char_traits<char>::length(url)));
    if (!parsed.has_value())
        return fail("invalid URL");
    if (handle->pending_restore_steps) {
        handle->source_after_restore = false;
        handle->load_after_restore = parsed.release_value();
    } else {
        handle->view->load_from_browser_ui(parsed.release_value());
    }
    return succeed();
}

extern "C" char* elaris_ladybird_display_address(char const* input, int32_t compact) {
    if (!input)
        return nullptr;
    auto url = URL::Parser::basic_parse(StringView{input, strlen(input)});
    if (!url.has_value() || !url->scheme().is_one_of("http"sv, "https"sv) || !url->host().has_value())
        return nullptr;
    if (compact) {
        auto origin = URL::Parser::basic_parse(url->origin().serialize());
        if (!origin.has_value())
            return nullptr;
        return strdup(WebView::url_for_display(*origin).to_byte_string().characters());
    }
    return strdup(WebView::url_for_editing(*url).to_byte_string().characters());
}

extern "C" void elaris_ladybird_check_search_host(ElarisLadybirdView* handle, char const* input, uint64_t request_id) {
    if (!handle || !input || !on_owner_thread(handle->bridge) || handle->view->session().retired())
        return;
    auto generation = std::weak_ptr(handle->snapshot_generation);
    auto navigation = *handle->snapshot_generation;
    WebView::check_single_word_search(StringView{input, strlen(input)}, handle->view->session(),
                                      [handle, generation, navigation, request_id](URL::URL url) {
                                          auto current = generation.lock();
                                          if (current && *current == navigation)
                                              emit(handle, ELARIS_LADYBIRD_SEARCH_HOST, to_utf8(url), 0, request_id);
                                      });
}

extern "C" int32_t elaris_ladybird_discard_prepared(ElarisLadybirdView* handle, uint64_t request) {
    if (!handle || !on_owner_thread(handle->bridge))
        return fail("invalid input view");
    handle->pending_tabs.erase(request);
    return succeed();
}

extern "C" int32_t elaris_ladybird_load_prepared(ElarisLadybirdView* target, uint64_t source, uint64_t request) {
    if (!target || !on_owner_thread(target->bridge))
        return fail("invalid input view");
    for (auto* handle : target->bridge->views) {
        if (handle->id != source)
            continue;
        if (handle->view->session().id() != target->view->session().id())
            return fail("prepared navigation cannot cross browsing sessions");
        auto item = handle->pending_tabs.extract(request);
        if (!item.empty()) {
            target->view->load(AK::move(item.mapped()));
            return succeed();
        }
        break;
    }
    return fail("the prepared link is no longer available");
}

extern "C" int32_t elaris_ladybird_open_context_target(ElarisLadybirdView* handle, uint64_t request, int32_t new_tab) {
    if (!handle || !on_owner_thread(handle->bridge))
        return fail("invalid input view");
    if (handle->menu_request == request && handle->menu_target.has_value()) {
        auto navigation = handle->menu_target.release_value();
        if (new_tab)
            handle->view->open_navigation_in_new_tab(AK::move(navigation), Web::HTML::ActivateTab::No);
        else
            handle->view->load(AK::move(navigation));
    }
    return succeed();
}

extern "C" int32_t elaris_ladybird_prepare_context_target(ElarisLadybirdView* handle, uint64_t request) {
    if (!handle || !on_owner_thread(handle->bridge))
        return fail("invalid input view");
    if (handle->menu_request != request || !handle->menu_target.has_value())
        return fail("the context menu's link is no longer available");
    handle->pending_tabs.insert_or_assign(request, handle->menu_target.release_value());
    return succeed();
}

extern "C" int32_t elaris_ladybird_peek_context_target(ElarisLadybirdView* handle, uint64_t request) {
    if (!handle || !on_owner_thread(handle->bridge))
        return fail("invalid input view");
    if (handle->menu_request == request && handle->menu_target.has_value())
        handle->view->open_navigation_in_new_tab(handle->menu_target.release_value(), Elaris::peek_disposition);
    return succeed();
}

extern "C" int32_t elaris_ladybird_copy_context_image(ElarisLadybirdView* handle, uint64_t request) {
    if (!handle || !on_owner_thread(handle->bridge))
        return fail("invalid input view");
    if (handle->menu_request != request || !handle->menu_image_copyable)
        return fail("the context menu's image is no longer available");
    handle->view->copy_context_menu_image();
    return succeed();
}

extern "C" int32_t elaris_ladybird_click_extension_menu_item(ElarisLadybirdView* handle, uint64_t item_id,
                                                             uint32_t modifiers) {
    if (!handle || !on_owner_thread(handle->bridge) || !extension_session(*handle))
        return fail("invalid input view");
    WebView::ExtensionMenus::click(*handle->view, item_id, modifiers);
    return succeed();
}

extern "C" int32_t elaris_ladybird_playback(ElarisLadybirdView* handle, int32_t action, double seconds) {
    if (!handle || !on_owner_thread(handle->bridge))
        return fail("invalid input view");
    using Action = Web::Bindings::MediaSessionAction;
    Action command;
    Optional<double> seek;
    switch (action) {
    case ELARIS_PLAYBACK_PLAY:
        command = Action::Play;
        break;
    case ELARIS_PLAYBACK_PAUSE:
        command = Action::Pause;
        break;
    case ELARIS_PLAYBACK_PREVIOUS:
        command = Action::Previoustrack;
        break;
    case ELARIS_PLAYBACK_NEXT:
        command = Action::Nexttrack;
        break;
    case ELARIS_PLAYBACK_SEEK:
        if (!std::isfinite(seconds) || seconds < 0)
            return fail("invalid playback position");
        command = Action::Seekto;
        seek = seconds;
        break;
    default:
        return fail("unknown playback action");
    }
    auto& sessions = s_application->media_session_coordinator();
    auto view_id = handle->view->view_id();
    handle->resume_until = handle->playback_source.resume_deadline(sessions, view_id, command, handle->playback);
    sessions.handle_action_for_view(view_id, command, {}, seek);
    return succeed();
}

extern "C" int32_t elaris_ladybird_media_action(ElarisLadybirdView* handle, int32_t action) {
    if (!handle || !on_owner_thread(handle->bridge))
        return fail("invalid input view");
    switch (action) {
    case ELARIS_LADYBIRD_MEDIA_TOGGLE_PLAY:
        handle->view->do_context_menu_media_action(WebView::ContextMenuMediaAction::TogglePlay);
        break;
    case ELARIS_LADYBIRD_MEDIA_TOGGLE_MUTE:
        handle->view->do_context_menu_media_action(WebView::ContextMenuMediaAction::ToggleMute);
        break;
    case ELARIS_LADYBIRD_MEDIA_TOGGLE_PICTURE_IN_PICTURE:
        handle->view->do_context_menu_media_action(WebView::ContextMenuMediaAction::TogglePictureInPicture);
        break;
    default:
        return fail("unknown media action");
    }
    return succeed();
}

extern "C" int32_t elaris_ladybird_set_muted(ElarisLadybirdView* handle, int32_t muted) {
    if (!handle || !on_owner_thread(handle->bridge))
        return fail("invalid input view");
    handle->view->set_page_mute_state(muted ? Web::HTML::MuteState::Muted : Web::HTML::MuteState::Unmuted);
    return succeed();
}

extern "C" int32_t elaris_ladybird_find(ElarisLadybirdView* handle, char const* query, uint64_t request_id) {
    if (!handle || !query)
        return fail("view and find query are required");
    if (!on_owner_thread(handle->bridge))
        return fail("find requests must run on the initialization thread");
    handle->pending_find_requests.push_back(request_id);
    auto utf8_query = AK::StringView(query, std::char_traits<char>::length(query));
    handle->view->find_in_page(Utf16String::from_utf8(utf8_query), CaseSensitivity::CaseInsensitive);
    return succeed();
}

extern "C" int32_t elaris_ladybird_find_next(ElarisLadybirdView* handle, uint64_t request_id) {
    if (!handle)
        return fail("view is required");
    if (!on_owner_thread(handle->bridge))
        return fail("find navigation must run on the initialization thread");
    handle->pending_find_requests.push_back(request_id);
    handle->view->find_in_page_next_match();
    return succeed();
}

extern "C" int32_t elaris_ladybird_find_previous(ElarisLadybirdView* handle, uint64_t request_id) {
    if (!handle)
        return fail("view is required");
    if (!on_owner_thread(handle->bridge))
        return fail("find navigation must run on the initialization thread");
    handle->pending_find_requests.push_back(request_id);
    handle->view->find_in_page_previous_match();
    return succeed();
}

extern "C" int32_t elaris_ladybird_reply_to_authentication(ElarisLadybirdView* handle, uint64_t request_id,
                                                           uint8_t const* username, size_t username_size,
                                                           uint8_t const* password, size_t password_size) {
    if (!handle || !on_owner_thread(handle->bridge) || (!username && username_size) || (!password && password_size))
        return fail("invalid authentication response");
    if (!request_id || request_id != handle->authentication_token)
        return succeed();
    if (!username || handle->view->session().retired()) {
        finish_authentication(*handle);
        return succeed();
    }
    auto user = AK::StringView{username, username_size};
    auto secret = password_size ? AK::StringView{password, password_size} : AK::StringView{};
    if (!Utf8View(user).validate() || !Utf8View(secret).validate()) {
        finish_authentication(*handle);
        return fail("invalid UTF-8 authentication response");
    }
    finish_authentication(*handle,
                          WebView::AuthenticationStore::Credentials{AK::ByteString{user}, AK::ByteString{secret}});
    return succeed();
}

extern "C" int32_t elaris_ladybird_reply_to_dialog(ElarisLadybirdView* handle, uint64_t request_id, int32_t accepted,
                                                   uint8_t const* response, size_t response_size) {
    if (!handle || !on_owner_thread(handle->bridge) || (response_size && !response))
        return fail("invalid page dialog response");
    if (!request_id || handle->dialog.id != request_id)
        return succeed();
    auto bytes = response_size ? AK::StringView{response, response_size} : AK::StringView{};
    if (!Utf8View(bytes).validate())
        return fail("invalid UTF-8 page dialog response");
    auto text = Utf16String::from_utf8(bytes);
    finish_page_dialog(*handle, accepted != 0, AK::move(text));
    return succeed();
}

extern "C" int32_t elaris_ladybird_reply_to_picker(ElarisLadybirdView* handle, uint64_t request_id,
                                                   uint8_t const* response, size_t response_size) {
    if (!handle || !on_owner_thread(handle->bridge) || (!response && response_size))
        return fail("invalid form picker response");
    if (!request_id || handle->picker_id != request_id)
        return succeed();
    if (!response || handle->picker_document != handle->view->traversable().active_document().id()) {
        cancel_form_picker(*handle, true);
        return succeed();
    }
    auto value = AK::StringView{response, response_size};
    switch (handle->picker) {
    case FormPicker::None:
        return succeed();
    case FormPicker::File: {
        Vector<Web::HTML::SelectedFile> files;
        auto paths = value.split_view('\0');
        if (paths.size() > 1 && !handle->picker_allows_multiple)
            return fail("file picker accepts only one file");
        for (auto path : paths) {
            auto filename = AK::LexicalPath::basename(path);
            if (!Utf8View(filename).validate())
                continue;
            auto file = WebView::create_selected_file(AK::ByteString{path});
            if (!file.is_error())
                files.append(file.release_value());
        }
        handle->view->file_picker_closed(handle->engine_picker_id, AK::move(files));
        break;
    }
    case FormPicker::Color:
        handle->view->color_picker_update(handle->engine_picker_id, Gfx::Color::from_string(value),
                                          Web::HTML::ColorPickerUpdateState::Closed);
        break;
    case FormPicker::Date:
        if (!Utf8View(value).validate())
            return fail("invalid date picker text");
        handle->view->date_picker_closed(handle->engine_picker_id, Utf16String::from_utf8(value));
        break;
    case FormPicker::Select:
    case FormPicker::Datalist: {
        auto option = value.to_number<uint32_t>();
        if (option.has_value() && std::find(handle->picker_options.begin(), handle->picker_options.end(), *option) ==
                                      handle->picker_options.end())
            return fail("invalid select option");
        handle->view->select_dropdown_closed(handle->engine_picker_id, option);
        break;
    }
    }
    cancel_form_picker(*handle, false);
    return succeed();
}

extern "C" int32_t elaris_ladybird_preflight_close(ElarisLadybirdView* handle) {
    if (!handle || !on_owner_thread(handle->bridge))
        return fail("close preflight requires the view owner thread");
    auto report = [handle](bool approved) { emit(handle, ELARIS_LADYBIRD_CLOSE_DECISION, {}, approved); };
    cancel_authentication(*handle);
    if (handle->view->needs_beforeunload_check()) {
        finish_page_dialog(*handle, false);
        handle->view->request_close_preflight(AK::move(report));
    } else {
        report(true);
    }
    return succeed();
}

extern "C" int32_t elaris_ladybird_find_end(ElarisLadybirdView* handle) {
    if (!handle)
        return fail("view is required");
    if (!on_owner_thread(handle->bridge))
        return fail("find dismissal must run on the initialization thread");
    handle->view->find_in_page_end();
    return succeed();
}
