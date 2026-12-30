// SPDX-License-Identifier: GPL-3.0-only

#pragma once

#include <AK/TemporaryChange.h>

#include <LibWebCommon/HTML/CrossProcessId.h>
#include <LibWebView/MediaSessionCoordinator.h>

#include "media_controls.h"

namespace Elaris {

class MediaKeys {
    using Action = Web::Bindings::MediaSessionAction;

  public:
    // Frames can share a top-level document and independently reach the same activation counter.
    struct PlaybackSource {
        u64 activation_counter;
        Optional<Web::HTML::CrossProcessId> document;
        Optional<Web::PageId> page;

        bool operator==(PlaybackSource const&) const = default;

        Optional<MonotonicTime> resume_deadline(WebView::MediaSessionCoordinator& sessions, u64 view_id, Action command,
                                                Optional<WebView::NowPlayingState> const& paused) const {
            if (command != Action::Play || !document.has_value() || !page.has_value() || !paused.has_value() ||
                paused->playback_state != Web::Bindings::MediaSessionPlaybackState::Paused ||
                sessions.state_for_view(view_id) != paused)
                return {};
            // A live stream has no position.
            if (paused->position.has_value() &&
                (paused->position->position <= 0 || paused->position->position >= paused->position->duration))
                return {};
            auto target = source_for_action(sessions, view_id, command);
            if (!target.has_value() || target->page_id != *page)
                return {};
            // A site's Play handler may ignore the request.
            return MonotonicTime::now() + AK::Duration::from_seconds(2);
        }

        // Ladybird increments the counter when the paused element becomes audible again.
        bool continues(PlaybackSource const& next, WebView::NowPlayingState const& previous,
                       WebView::NowPlayingState const& state, Optional<MonotonicTime> resume_until,
                       MonotonicTime now) const {
            if (*this == next)
                return true;
            if (!resume_until.has_value() || now > *resume_until || document != next.document || page != next.page ||
                next.activation_counter != activation_counter + 1 ||
                state.playback_state != Web::Bindings::MediaSessionPlaybackState::Playing ||
                previous.position.has_value() != state.position.has_value())
                return false;
            if (state.position.has_value())
                return state.position->duration == previous.position->duration &&
                       state.position->position >= previous.position->position;

            // A second, finite sound adds seek actions even when Ladybird reports no position for the pair.
            for (auto action : {Action::Seekto, Action::Seekbackward, Action::Seekforward}) {
                if (previous.supported_actions.contains_slow(action) != state.supported_actions.contains_slow(action))
                    return false;
            }
            return true;
        }
    };

    static PlaybackSource playback_source(WebView::MediaSessionCoordinator& sessions, u64 view_id,
                                          WebView::NowPlayingState const& state,
                                          Optional<Web::HTML::CrossProcessId> document) {
        PlaybackSource result{state.activation_counter, document, {}};
        if (!state.supported_actions.is_empty())
            result.page =
                source_for_action(sessions, view_id, state.supported_actions.first()).map([](auto const& source) {
                    return source.page_id;
                });
        return result;
    }

    struct Target {
        u64 view_id;
        u64 activation;
        String title;
        bool playing;

        // A MediaMetadata DOMString can contain unpaired UTF-16 surrogates encoded as WTF-8.
        String display_title() const {
            return String::from_wtf8_with_replacement_character(title.bytes_as_string_view());
        }
    };

    // A history traversal can commit without replacing the active document.
    void forget(u64 view_id, Optional<Web::HTML::CrossProcessId> active_document = {}) {
        if (m_paused.has_value() && m_paused->source.view_id == view_id && active_document != m_paused->document)
            m_paused.clear();
    }

    // Ladybird's global session can be a manually paused tab. Only resume the activation we paused;
    // otherwise take the first playing view in tab creation order, independent of keyboard focus.
    void consider(WebView::MediaSessionCoordinator& sessions, Optional<Target>& target, u64 view_id,
                  Optional<WebView::NowPlayingState> const& state) {
        using Playback = Web::Bindings::MediaSessionPlaybackState;
        if (!state.has_value() || state->playback_state == Playback::None) {
            forget(view_id);
            return;
        }
        bool playing = state->playback_state == Playback::Playing;
        if (m_paused.has_value() && m_paused->source.view_id == view_id) {
            if (m_paused->activation != state->activation_counter || (playing && m_paused->confirmed) ||
                (!playing && source_for_action(sessions, view_id, Action::Play) != m_paused->source))
                m_paused.clear();
            else if (!playing) {
                m_paused->confirmed = true;
                target = Target{view_id, state->activation_counter, state->title, false};
                return;
            }
        }
        if (playing && !target.has_value())
            target = Target{view_id, state->activation_counter, state->title, true};
    }

    void handle(WebView::MediaSessionCoordinator& sessions, Target const& target, Web::HTML::CrossProcessId document,
                MediaCommand command) {
        if ((target.playing && command == MediaCommand::Play) || (!target.playing && command == MediaCommand::Pause))
            return;
        auto action = target.playing ? Action::Pause : Action::Play;
        auto source = source_for_action(sessions, target.view_id, action);
        if (action == Action::Pause) {
            if (!source.has_value())
                return;
            m_paused = Pause{*source, document, target.activation};
        } else {
            if (!m_paused.has_value())
                return;
            auto paused = m_paused.release_value();
            if (source != paused.source || document != paused.document || target.activation != paused.activation)
                return;
        }
        sessions.on_action(*source, action, {}, {}, {});
    }

    bool update_now_playing(Optional<Target> const& target) {
        Optional<NowPlaying> next;
        if (target.has_value())
            next = NowPlaying{target->title, target->playing};
        if (next == m_now_playing)
            return false;
        m_now_playing = AK::move(next);
        return true;
    }

  private:
    // The coordinator only exposes the selected page through this synchronous callback. Restore the
    // application's handler before dispatch: calling it grants the page user activation.
    static Optional<WebView::MediaSessionSource> source_for_action(WebView::MediaSessionCoordinator& sessions,
                                                                   u64 view_id, Action action) {
        if (!sessions.on_action)
            return {};
        Optional<WebView::MediaSessionSource> source;
        AK::TemporaryChange<decltype(sessions.on_action)> capture(
            sessions.on_action, [&](auto selected, auto, auto, auto, auto) { source = selected; });
        sessions.handle_action_for_view(view_id, action);
        return source;
    }

    // Playback can still report Playing while the pause is in flight.
    struct Pause {
        WebView::MediaSessionSource source;
        Web::HTML::CrossProcessId document;
        u64 activation;
        bool confirmed{};
    };
    Optional<Pause> m_paused;

    struct NowPlaying {
        String title;
        bool playing;
        bool operator==(NowPlaying const&) const = default;
    };
    Optional<NowPlaying> m_now_playing;
};

} // namespace Elaris
