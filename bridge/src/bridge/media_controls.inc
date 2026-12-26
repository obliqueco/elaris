static void forget_media_session([[maybe_unused]] ElarisLadybirdView& handle,
                                 [[maybe_unused]] Optional<Web::HTML::CrossProcessId> active_document = {}) {
#if defined(AK_OS_MACOS)
    handle.bridge->media_keys.forget(handle.view->view_id(), active_document);
    if (handle.playback.has_value())
        handle.bridge->playback_dirty = true;
#endif
}

#if defined(AK_OS_MACOS)
// A command can arrive between playback syncs. Read the live sessions before dispatching it.
static void media_command(ElarisLadybird& bridge, Elaris::MediaCommand command) {
    auto& sessions = s_application->media_session_coordinator();
    Optional<Elaris::MediaKeys::Target> target;
    for (auto* handle : bridge.views) {
        auto id = handle->view->view_id();
        bridge.media_keys.consider(sessions, target, id, sessions.state_for_view(id));
    }
    if (!target.has_value())
        return;
    auto view = WebView::ViewImplementation::find_view_by_id(target->view_id);
    if (view.has_value() && view->has_traversable())
        bridge.media_keys.handle(sessions, *target, view->traversable().active_document().id(), command);
}

static void update_now_playing(ElarisLadybird& bridge, Optional<Elaris::MediaKeys::Target> const& target) {
    if (!bridge.media_controls || !bridge.media_keys.update_now_playing(target))
        return;
    if (!target.has_value()) {
        bridge.media_controls->clear_now_playing();
        return;
    }
    bridge.media_controls->set_now_playing(target->display_title(), target->playing);
}
#endif
