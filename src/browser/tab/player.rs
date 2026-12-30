// SPDX-License-Identifier: GPL-3.0-only

//! Which media sessions are worth a player in the sidebar, and which are only a notification sound.

use std::time::{Duration, Instant};

use super::Tab;
use elaris::engine_api::Playback;

/// The shortest unlabelled sound that gets a player. Chrome and Firefox leave out sounds under 5
/// and 3 seconds, and Ladybird those under 5, but ringtones run a little longer: Discord's is 5.3.
const SHORTEST: Duration = Duration::from_secs(10);

/// Whether a tab's media session has shown itself to be more than a passing sound, or the user has
/// had it on screen.
#[derive(Default)]
pub(super) struct Standing {
    listed: bool,
    /// The media playing now, or paused partway, played while its tab was on screen.
    seen: bool,
    /// The session has had a sound too short to list.
    short: bool,
    /// When uninterrupted playback of unknown length qualifies.
    list_at: Option<Instant>,
}

impl Standing {
    fn note(&mut self, previous: Option<&Playback>, playback: &Playback, now: Instant) {
        // The title says nothing: Ladybird fills in the page's own when the media has none.
        let labelled = !playback.artist.is_empty() || playback.previous || playback.next;
        let known = labelled || playback.duration.is_some();
        if known {
            self.listed = labelled
                || playback
                    .duration
                    .is_some_and(|seconds| seconds >= SHORTEST.as_secs_f64());
            self.short |= !self.listed;
        } else if self.list_at.is_some_and(|due| now >= due) {
            // A pause can reach the tab before the poll that would have listed it.
            self.listed = true;
        }
        // Ladybird reports no length for a sound the page dropped, a paused live stream, or two
        // sounds at once. After a short sound, take it for another of those.
        let dropped = !known && self.short && !playback.playing;
        self.seen &= previous.is_some_and(|previous| same_media(previous, playback))
            && !ended(playback)
            && !dropped;
        // A live stream never has a length. A sound lacks one while it downloads and once the page
        // drops it, when Ladybird keeps the session, so only playing on tells them apart.
        self.list_at = (!known && !self.listed && playback.playing)
            .then(|| self.list_at.unwrap_or(now + SHORTEST));
    }
}

/// Whether two reports in a row are about the same media. A length may change while it downloads.
fn same_media(previous: &Playback, next: &Playback) -> bool {
    if !previous.playing && next.playing {
        previous.duration == next.duration
    } else {
        previous.duration.is_none() || next.duration.is_some()
    }
}

fn ended(playback: &Playback) -> bool {
    let at_end = |(elapsed, duration)| elapsed >= duration;
    !playback.playing && playback.elapsed.zip(playback.duration).is_some_and(at_end)
}

impl Tab {
    pub(crate) fn set_playback(&mut self, playback: Option<Playback>) {
        self.set_playback_at(playback, Instant::now());
    }

    fn set_playback_at(&mut self, playback: Option<Playback>, now: Instant) {
        if self.playback.as_ref().map(|p| p.activation) != playback.as_ref().map(|p| p.activation) {
            self.player = Standing::default();
        }
        match &playback {
            Some(next) => self.player.note(self.playback.as_ref(), next, now),
            None => self.artwork = None,
        }
        self.playback = playback;
    }

    /// The tab's media session, if it belongs in the sidebar's players.
    pub(crate) fn player(&self) -> Option<&Playback> {
        (self.playback.as_ref()).filter(|_| self.player.listed || self.player.seen)
    }

    /// Notes that the tab is on screen, so what it plays now keeps a player once it isn't.
    pub(crate) fn see_player(&mut self) {
        self.player.seen |= self.playback.as_ref().is_some_and(|media| media.playing);
    }

    pub(in crate::browser) fn player_deadline(&self) -> Option<Instant> {
        self.player.list_at
    }

    /// Lists media of unknown length once it has played long enough. Returns how long that still
    /// takes, zero when it happens now, or `None` when nothing is waiting.
    pub(crate) fn settle_player(&mut self, now: Instant) -> Option<Duration> {
        let left = self.player.list_at?.saturating_duration_since(now);
        if left.is_zero() {
            self.player.listed = true;
            self.player.list_at = None;
        }
        Some(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tab::TabId;

    fn stream(activation: u64, playing: bool) -> Playback {
        Playback {
            activation,
            playing,
            ..Default::default()
        }
    }

    #[test]
    fn a_replacement_inherits_neither_a_player_nor_time_played() {
        let mut tab = Tab::new(TabId::from_raw(1), "https://radio.test/".into());
        let start = Instant::now();
        let track = Playback {
            duration: Some(120.0),
            ..stream(1, true)
        };
        tab.set_playback_at(Some(track), start);
        assert!(tab.player().is_some());
        tab.set_playback_at(Some(stream(2, true)), start);
        assert!(tab.player().is_none());
        tab.see_player();
        assert!(tab.player().is_some());

        let replacement = start + Duration::from_secs(9);
        tab.set_playback_at(Some(stream(3, true)), replacement);
        assert_eq!(
            tab.settle_player(start + SHORTEST),
            Some(Duration::from_secs(9))
        );
        assert!(tab.player().is_none());
        tab.set_playback_at(Some(stream(3, false)), replacement + SHORTEST);
        assert!(tab.player().is_some());
    }

    #[test]
    fn a_pause_before_the_next_poll_counts_only_completed_playback() {
        let start = Instant::now();
        for (seconds, listed) in [(9, false), (10, true), (11, true)] {
            let mut tab = Tab::new(TabId::from_raw(1), "https://radio.test/".into());
            tab.set_playback_at(Some(stream(1, true)), start);
            let pause = start + Duration::from_secs(seconds);
            tab.set_playback_at(Some(stream(1, false)), pause);
            assert_eq!(tab.player().is_some(), listed);
            assert_eq!(tab.settle_player(start + SHORTEST * 2), None);
        }
    }
}
