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
