// SPDX-License-Identifier: GPL-3.0-only

#include "../src/media_keys.h"

#include <LibWebCommon/HTML/CrossProcessId.h>

#include <cstdio>

int main() {
    using Action = Web::Bindings::MediaSessionAction;
    using Playback = Web::Bindings::MediaSessionPlaybackState;
    using Elaris::MediaCommand;
    WebView::MediaSessionCoordinator sessions;
    Elaris::MediaKeys keys;
    constexpr WebView::MediaSessionSource a{1, Web::PageId{1}};
    constexpr WebView::MediaSessionSource b{2, Web::PageId{2}};
    constexpr Web::HTML::CrossProcessId document{1, 1};
    auto report = [&](auto source, Playback playback, u64 activation = 1) {
        WebView::NowPlayingState state;
        state.activation_counter = activation;
        state.playback_state = playback;
        state.supported_actions = {Action::Play, Action::Pause};
        sessions.update(source, state, {});
    };
    auto target = [&] {
        Optional<Elaris::MediaKeys::Target> selected;
        for (auto id : {a.view_id, b.view_id})
            keys.consider(sessions, selected, id, sessions.state_for_view(id));
        return selected;
    };
    auto press = [&](MediaCommand command) {
        if (auto selected = target(); selected.has_value())
            keys.handle(sessions, *selected, document, command);
    };
    unsigned actions = 0;
    auto expected = Action::Pause;
    sessions.on_action = [&](auto source, auto action, auto, auto, auto) {
        VERIFY(source == a);
        VERIFY(action == expected);
        ++actions;
    };

    report(a, Playback::Playing);
    report(b, Playback::Playing);
    report(b, Playback::Paused);
    VERIFY(sessions.now_playing_state()->playback_state == Playback::Paused);
    VERIFY(keys.update_now_playing(target()));
    press(MediaCommand::Play);
    VERIFY(actions == 0);
    press(MediaCommand::Toggle);
    VERIFY(actions == 1);
    VERIFY(target()->playing);
    report(a, Playback::Paused);
    VERIFY(keys.update_now_playing(target()));
    VERIFY(!keys.update_now_playing(target()));
    press(MediaCommand::Pause);
    VERIFY(actions == 1);
    expected = Action::Play;
    press(MediaCommand::Toggle);
    VERIFY(actions == 2);
    VERIFY(!target().has_value());

    report(a, Playback::Playing, 2);
    expected = Action::Pause;
    press(MediaCommand::Pause);
    report(a, Playback::Paused, 2);
    keys.forget(b.view_id);
    VERIFY(target().has_value());
    keys.forget(a.view_id);
    VERIFY(!target().has_value());

    report(a, Playback::Playing, 3);
    press(MediaCommand::Pause);
    report(a, Playback::Paused, 4);
    press(MediaCommand::Play);
    VERIFY(actions == 4);

    report(a, Playback::Playing, 5);
    press(MediaCommand::Toggle);
    report(a, Playback::Paused, 5);
    report(b, Playback::Playing, 2);
    VERIFY(!target()->playing);
    expected = Action::Play;
    press(MediaCommand::Play);
    VERIFY(actions == 6);
    VERIFY(target()->view_id == b.view_id);
    VERIFY(keys.update_now_playing(target()));

    auto state = sessions.state_for_view(b.view_id).release_value();
    state.position = Web::MediaSession::MediaSessionPositionState{60, 1, 3, MonotonicTime::now()};
    sessions.update(b, state, {});
    VERIFY(!keys.update_now_playing(target()));
    auto bitmap = Gfx::Bitmap::create(Gfx::BitmapFormat::BGRA8888, {2, 2});
    VERIFY(!bitmap.is_error());
    state.artwork = bitmap.release_value();
    sessions.update(b, state, {});
    VERIFY(!keys.update_now_playing(target()));
    state.title = String::from_utf8_without_validation("a\xed\xa0\x80\0b"sv.bytes());
    sessions.update(b, state, {});
    VERIFY(keys.update_now_playing(target()));
    VERIFY(target()->display_title() == "a\xef\xbf\xbd\0b"sv);
    sessions.remove_view(b.view_id);
    VERIFY(keys.update_now_playing(target()));
    VERIFY(!keys.update_now_playing(target()));

    // Two pages in the same view can independently reach the same activation counter.
    constexpr WebView::MediaSessionSource other{a.view_id, Web::PageId{3}};
    report(other, Playback::Paused, 6);
    report(a, Playback::Playing, 6);
    expected = Action::Pause;
    press(MediaCommand::Pause);
    report(a, Playback::Paused, 6);
    VERIFY(actions == 7);
    auto paused = target();
    VERIFY(paused.has_value() && !paused->playing);
    auto playback_source = [&] {
        return Elaris::MediaKeys::playback_source(sessions, a.view_id, *sessions.state_for_view(a.view_id), document);
    };
    auto before = playback_source();
    VERIFY(before.page == a.page_id);
    sessions.remove(a);
    auto after = playback_source();
    VERIFY(after.activation_counter == before.activation_counter && after.document == before.document);
    VERIFY(after.page == other.page_id && after != before);
    VERIFY(actions == 7);
    expected = Action::Play;
    keys.handle(sessions, *paused, document, MediaCommand::Play);
    VERIFY(actions == 7);
    VERIFY(!target().has_value());

    report(a, Playback::Playing, 6);
    expected = Action::Pause;
    press(MediaCommand::Pause);
    report(a, Playback::Paused, 6);
    sessions.remove(a);
    VERIFY(!target().has_value());
    press(MediaCommand::Toggle);
    VERIFY(actions == 8);

    report(a, Playback::Playing, 7);
    auto unsupported = sessions.state_for_view(a.view_id).release_value();
    unsupported.supported_actions = {Action::Play};
    sessions.update(a, unsupported, {});
    press(MediaCommand::Pause);
    report(a, Playback::Paused, 7);
    VERIFY(!target().has_value());
    VERIFY(actions == 8);
    expected = Action::Play;
    sessions.handle_action_for_view(a.view_id, Action::Play);
    VERIFY(actions == 9);

    report(a, Playback::Playing, 8);
    expected = Action::Pause;
    press(MediaCommand::Pause);
    report(a, Playback::Paused, 8);
    keys.forget(a.view_id, document);
    expected = Action::Play;
    press(MediaCommand::Play);
    VERIFY(actions == 11);

    report(a, Playback::Playing, 9);
    expected = Action::Pause;
    press(MediaCommand::Pause);
    report(a, Playback::Paused, 9);
    keys.forget(a.view_id, Web::HTML::CrossProcessId{2, 1});
    VERIFY(!target().has_value());

    // A sidebar Play resumes the visible clip even though Ladybird reports a new activation.
    auto clip = sessions.state_for_view(a.view_id).release_value();
    clip.supported_actions.append(Action::Seekto);
    clip.position = Web::MediaSession::MediaSessionPositionState{5.4, 1, 5.4, MonotonicTime::now()};
    sessions.update(a, clip, {});
    VERIFY(!playback_source().resume_deadline(sessions, a.view_id, Action::Play, clip).has_value());
    clip.position->position = 3;
    sessions.update(a, clip, {});
    auto stopped = playback_source();
    auto snapshot = sessions.state_for_view(a.view_id);
    VERIFY(!stopped.resume_deadline(sessions, a.view_id, Action::Pause, snapshot).has_value());
    auto until = stopped.resume_deadline(sessions, a.view_id, Action::Play, snapshot);
    VERIFY(until.has_value());
    expected = Action::Play;
    sessions.handle_action_for_view(a.view_id, Action::Play);
    VERIFY(actions == 13);
    ++clip.activation_counter;
    clip.playback_state = Playback::Playing;
    sessions.update(a, clip, {});
    auto resumed = playback_source();
    auto now = *until - AK::Duration::from_seconds(1);
    VERIFY(stopped.continues(resumed, *snapshot, clip, until, now));
    VERIFY(!stopped.continues(resumed, *snapshot, clip, {}, now));
    VERIFY(!stopped.continues(resumed, *snapshot, clip, until, *until + AK::Duration::from_seconds(1)));
    auto replacement = resumed;
    replacement.page = other.page_id;
    VERIFY(!stopped.continues(replacement, *snapshot, clip, until, now));
    replacement = resumed;
    replacement.document = Web::HTML::CrossProcessId{2, 1};
    VERIFY(!stopped.continues(replacement, *snapshot, clip, until, now));
    clip.position->position = 0;
    VERIFY(!stopped.continues(resumed, *snapshot, clip, until, now));
    clip.position.clear();
    VERIFY(!stopped.continues(resumed, *snapshot, clip, until, now));

    // A live stream has no position, and resumes the same way.
    clip.supported_actions = {Action::Play, Action::Pause, Action::Stop};
    clip.playback_state = Playback::Paused;
    sessions.update(a, clip, {});
    stopped = playback_source();
    snapshot = sessions.state_for_view(a.view_id);
    until = stopped.resume_deadline(sessions, a.view_id, Action::Play, snapshot);
    VERIFY(until.has_value());
    ++clip.activation_counter;
    clip.playback_state = Playback::Playing;
    sessions.update(a, clip, {});
    resumed = playback_source();
    now = *until - AK::Duration::from_seconds(1);
    VERIFY(stopped.continues(resumed, *snapshot, clip, until, now));
    VERIFY(!stopped.continues(resumed, *snapshot, clip, {}, now));

    // If Play was ignored, a 5.3-second ringtone can start alongside the paused stream.
    clip.supported_actions.append(Action::Seekto);
    clip.supported_actions.append(Action::Seekbackward);
    clip.supported_actions.append(Action::Seekforward);
    VERIFY(!stopped.continues(resumed, *snapshot, clip, until, now));

    std::puts("Media keys: kept the pause across same-document history and cleared it on replacement");
    std::puts("Media keys: rejected a different page with the same view and activation counter");
    std::puts("Media keys: paused and resumed A, ignored manual pauses and replacement sessions");
    std::puts("Now Playing: normalized a lone surrogate, preserved embedded NUL and skipped identical updates");
}
