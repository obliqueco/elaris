class PlaybackObserver final : public WebView::MediaSessionPlatformBackend {
  public:
    explicit PlaybackObserver(ElarisLadybird& bridge) : m_bridge(bridge) {}

    void update(Optional<WebView::NowPlayingState> const&) override {
        m_bridge.playback_dirty = true;
    }

  private:
    ElarisLadybird& m_bridge;
};

static void sync_playback(ElarisLadybird& bridge) {
    if (!std::exchange(bridge.playback_dirty, false) && (!bridge.playback_timer || bridge.playback_timer->is_active()))
        return;
    auto& sessions = s_application->media_session_coordinator();
    auto now = MonotonicTime::now();
    size_t sources = 0;
    bool advancing = false;
#if defined(AK_OS_MACOS)
    Optional<Elaris::MediaKeys::Target> target;
#endif
    for (auto* handle : bridge.views) {
        auto view_id = handle->view->view_id();
        auto state = sessions.state_for_view(view_id);
#if defined(AK_OS_MACOS)
        bridge.media_keys.consider(sessions, target, view_id, state);
#endif
        auto& previous = handle->playback;
        if (!state.has_value()) {
            handle->resume_until.clear();
            if (previous.has_value()) {
                previous.clear();
                emit(handle, ELARIS_LADYBIRD_PLAYBACK);
            }
            continue;
        }
        auto info = WebView::now_playing_info_for(state, now);
        ++sources;
        bool playing = info.playback_status == WebView::NowPlayingPlaybackStatus::Playing;
        advancing |= playing && info.commands.change_playback_position;
        double second = std::floor(info.elapsed_time.value_or(0.0));
        Optional<Web::HTML::CrossProcessId> document;
        if (handle->view->has_traversable()) {
            auto const& entry = handle->view->traversable().active_session_history_entry();
            if (entry && entry->document_state->document)
                document = entry->document_state->document->id();
        }
        auto source = Elaris::MediaKeys::playback_source(sessions, view_id, *state, document);
        if (!previous.has_value() ||
            !handle->playback_source.continues(source, *previous, *state, handle->resume_until, now))
            ++handle->playback_activation;
        else if (*previous == *state && second == handle->playback_second)
            continue;
        handle->resume_until.clear();
        handle->playback_source = source;
        JsonObject data;
        data.set("activation"sv, handle->playback_activation);
        data.set("title"sv, info.title);
        data.set("artist"sv, info.artist);
        data.set("playing"sv, playing);
        data.set("previous"sv, info.commands.previous_track);
        data.set("next"sv, info.commands.next_track);
        if (info.commands.change_playback_position && info.elapsed_time.has_value() && *info.duration > 0) {
            data.set("duration"sv, *info.duration);
            data.set("elapsed"sv, *info.elapsed_time);
        }
        auto json = data.serialized().to_byte_string();
        emit(handle, ELARIS_LADYBIRD_PLAYBACK, {json.characters(), json.length()});
        if (previous.has_value() ? !WebView::same_artwork(state->artwork, previous->artwork) : !!state->artwork)
            emit_bitmap(handle, ELARIS_LADYBIRD_ARTWORK, state->artwork.ptr());
        previous = AK::move(state);
        handle->playback_second = second;
    }
#if defined(AK_OS_MACOS)
    update_now_playing(bridge, target);
#endif
    if (sources < 2 && !advancing) {
        bridge.playback_timer = nullptr;
        return;
    }
    if (!bridge.playback_timer)
        bridge.playback_timer = Core::Timer::create_single_shot(AK::Duration::from_seconds(1), [] {});
    bridge.playback_timer->restart();
}
