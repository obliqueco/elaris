// SPDX-License-Identifier: GPL-3.0-only

//! Memory Saver: which background tabs to put to sleep, and when.
//!
//! Two things put a tab to sleep. Time: a tab left unseen for its mode's idle limit sleeps. Memory
//! pressure: while the system runs short, the limit drops, and the tab that frees the most sleeps,
//! one per check, so each check can measure what the last one freed. A tab doing something that sleep
//! would break, such as playing audio or using the microphone, is never chosen.

use std::time::Duration;

mod awake;
mod pressure;

pub use awake::{AwakeReason, keeps_awake, site_of};
pub use pressure::Pressure;

/// How eagerly Memory Saver puts background tabs to sleep.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MemorySaver {
    Off,
    #[default]
    Balanced,
    Maximum,
}

/// How long a tab may go unseen before it sleeps, per mode and pressure.
struct Limits {
    normal: Duration,
    elevated: Duration,
    critical: Duration,
}

const BALANCED: Limits = Limits {
    normal: Duration::from_secs(30 * 60),
    elevated: Duration::from_secs(5 * 60),
    critical: Duration::from_secs(60),
};

const MAXIMUM: Limits = Limits {
    normal: Duration::from_secs(10 * 60),
    elevated: Duration::from_secs(60),
    critical: Duration::from_secs(30),
};

/// How often to check, by pressure: rarely while memory is plentiful, often while it is short.
const CHECK_NORMAL: Duration = Duration::from_secs(30);
const CHECK_UNDER_PRESSURE: Duration = Duration::from_secs(5);

impl MemorySaver {
    pub const ALL: [Self; 3] = [Self::Off, Self::Balanced, Self::Maximum];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Balanced => "Balanced",
            Self::Maximum => "Maximum",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Off => "Background tabs don't hibernate automatically.",
            Self::Balanced => {
                "Tabs hibernate after 30 minutes of inactivity, or sooner if memory is low. \
                 Favourites stay awake unless memory is critically low."
            }
            Self::Maximum => {
                "Tabs, including Favourites, hibernate after 10 minutes of inactivity, or much sooner \
                 if memory is low."
            }
        }
    }

    pub fn config_key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Balanced => "balanced",
            Self::Maximum => "maximum",
        }
    }

    pub fn from_config_key(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.config_key().eq_ignore_ascii_case(value))
    }

    fn limits(self) -> Option<&'static Limits> {
        match self {
            Self::Off => None,
            Self::Balanced => Some(&BALANCED),
            Self::Maximum => Some(&MAXIMUM),
        }
    }

    /// How long a tab may go unseen under `pressure` before it sleeps.
    pub fn idle_limit(self, pressure: Pressure) -> Option<Duration> {
        self.limits().map(|limits| match pressure {
            Pressure::Normal => limits.normal,
            Pressure::Elevated => limits.elevated,
            Pressure::Critical => limits.critical,
        })
    }

    /// Whether a tab could sleep once idle long enough under this pressure.
    pub fn can_sleep<Id>(self, pressure: Pressure, candidate: &Candidate<Id>) -> bool {
        self != Self::Off
            && !candidate.busy
            && (!candidate.favourite || self == Self::Maximum || pressure == Pressure::Critical)
    }

    /// How long to wait before the next check, the same for every mode, or `None` while Memory
    /// Saver is off.
    pub fn check_interval(self, pressure: Pressure) -> Option<Duration> {
        self.limits().map(|_| match pressure {
            Pressure::Normal => CHECK_NORMAL,
            _ => CHECK_UNDER_PRESSURE,
        })
    }
}

/// The tabs to put to sleep now, each by the mode it comes with. Every tab past its mode's normal
/// idle limit sleeps. Under pressure so does one more, whatever its mode: of those past their
/// lowered limit, the one that frees the most, by [`Candidate::score`].
pub fn choose<Id: Copy>(
    pressure: Pressure,
    candidates: &[(MemorySaver, Candidate<Id>)],
) -> Vec<Id> {
    let eligible = || {
        candidates.iter().filter_map(|(mode, candidate)| {
            let normal = mode.idle_limit(Pressure::Normal)?;
            let lowered = mode.idle_limit(pressure)?;
            mode.can_sleep(pressure, candidate)
                .then_some((candidate, normal, lowered))
        })
    };
    let mut chosen: Vec<Id> = eligible()
        .filter(|(candidate, normal, _)| candidate.idle >= *normal)
        .map(|(candidate, ..)| candidate.id)
        .collect();
    if pressure != Pressure::Normal {
        let heaviest = eligible()
            .filter(|(candidate, normal, lowered)| {
                candidate.idle >= *lowered && candidate.idle < *normal
            })
            .max_by_key(|(candidate, ..)| candidate.score());
        chosen.extend(heaviest.map(|(candidate, ..)| candidate.id));
    }
    chosen
}

/// A background tab that could sleep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candidate<Id> {
    pub id: Id,
    /// How long since the tab was last shown.
    pub idle: Duration,
    pub favourite: bool,
    /// Doing something that sleep would break, such as playing audio or using the microphone.
    pub busy: bool,
    /// The memory the tab's page holds, in bytes, when the engine has said.
    pub memory: Option<u64>,
}

impl<Id> Candidate<Id> {
    /// How worthwhile sleeping the tab is: the memory it frees, weighed by how long it has gone
    /// unseen, since a tab used a little while ago is likely to be used again soon. A tab whose
    /// memory is unknown counts as holding [`ASSUMED_TAB_MEMORY`].
    pub fn score(&self) -> u128 {
        let megabytes = self.memory.unwrap_or(ASSUMED_TAB_MEMORY) / MEGABYTE;
        u128::from(megabytes.max(1)) * (self.idle.as_secs().max(1) as f64).sqrt() as u128
    }
}

const MEGABYTE: u64 = 1024 * 1024;
/// What a page whose memory is unknown is taken to hold: a typical small page.
pub const ASSUMED_TAB_MEMORY: u64 = 100 * MEGABYTE;

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);

    impl MemorySaver {
        /// Chooses among `tabs` that all follow this mode.
        fn choose(self, pressure: Pressure, tabs: &[Candidate<u32>]) -> Vec<u32> {
            let tabs: Vec<_> = tabs.iter().map(|tab| (self, *tab)).collect();
            choose(pressure, &tabs)
        }
    }

    fn tab(id: u32, minutes: u64) -> Candidate<u32> {
        Candidate {
            id,
            idle: MINUTE * minutes as u32,
            favourite: false,
            busy: false,
            memory: None,
        }
    }

    #[test]
    fn off_never_sleeps_a_tab() {
        let tabs = [tab(1, 600)];
        assert!(
            MemorySaver::Off
                .choose(Pressure::Critical, &tabs)
                .is_empty()
        );
        assert_eq!(MemorySaver::Off.check_interval(Pressure::Normal), None);
    }

    #[test]
    fn tabs_past_the_idle_limit_sleep() {
        let tabs = [tab(1, 5), tab(2, 20), tab(3, 90)];
        assert_eq!(MemorySaver::Balanced.choose(Pressure::Normal, &tabs), [3]);
        assert_eq!(MemorySaver::Maximum.choose(Pressure::Normal, &tabs), [2, 3]);
    }

    #[test]
    fn pressure_sleeps_the_longest_unseen_tab_one_at_a_time() {
        let tabs = [tab(1, 6), tab(2, 20), tab(3, 0)];
        assert_eq!(MemorySaver::Balanced.choose(Pressure::Elevated, &tabs), [2]);
        assert_eq!(
            MemorySaver::Balanced.choose(Pressure::Normal, &tabs),
            [0; 0]
        );
    }

    #[test]
    fn pressure_prefers_the_tab_that_frees_the_most() {
        let mut heavy = tab(1, 6);
        heavy.memory = Some(2048 * MEGABYTE);
        let mut light = tab(2, 25);
        light.memory = Some(40 * MEGABYTE);
        assert_eq!(
            MemorySaver::Balanced.choose(Pressure::Elevated, &[heavy, light]),
            [1]
        );
        // With similar memory, the longer-unseen tab goes first.
        heavy.memory = light.memory;
        assert_eq!(
            MemorySaver::Balanced.choose(Pressure::Elevated, &[heavy, light]),
            [2]
        );
    }

    #[test]
    fn each_tab_follows_its_own_mode_and_pressure_sleeps_one_in_all() {
        use MemorySaver::{Balanced, Maximum, Off};
        let mut heavy = tab(3, 6);
        heavy.memory = Some(2048 * MEGABYTE);
        let tabs = [
            (Off, tab(1, 600)),
            (Balanced, tab(2, 20)),
            (Balanced, heavy),
            (Maximum, tab(4, 20)),
            (Maximum, tab(5, 6)),
        ];
        assert_eq!(choose(Pressure::Normal, &tabs), [4]);
        assert_eq!(choose(Pressure::Elevated, &tabs), [4, 3]);
        // A tab past only the other mode's lowered limit waits.
        let tabs = [(Balanced, tab(1, 2)), (Maximum, tab(2, 2))];
        assert_eq!(choose(Pressure::Elevated, &tabs), [2]);
        assert_eq!(choose(Pressure::Elevated, &tabs[..1]), [0; 0]);
    }

    #[test]
    fn busy_tabs_never_sleep() {
        let mut playing = tab(1, 600);
        playing.busy = true;
        assert!(
            MemorySaver::Maximum
                .choose(Pressure::Critical, &[playing])
                .is_empty()
        );
    }

    #[test]
    fn balanced_spares_favourites_until_memory_is_critical() {
        let mut favourite = tab(1, 600);
        favourite.favourite = true;
        assert!(
            MemorySaver::Balanced
                .choose(Pressure::Elevated, &[favourite])
                .is_empty()
        );
        assert_eq!(
            MemorySaver::Balanced.choose(Pressure::Critical, &[favourite]),
            [1]
        );
        assert_eq!(
            MemorySaver::Maximum.choose(Pressure::Normal, &[favourite]),
            [1]
        );
    }

    #[test]
    fn modes_round_trip_through_their_config_keys() {
        for mode in MemorySaver::ALL {
            assert_eq!(MemorySaver::from_config_key(mode.config_key()), Some(mode));
        }
        assert_eq!(MemorySaver::from_config_key("eco"), None);
    }
}
