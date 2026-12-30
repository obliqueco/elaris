// SPDX-License-Identifier: GPL-3.0-only

use crate::browser::Polled;
use crate::tab::{Tab, TabId};
use elaris_session::spaces::{SpaceTheme, ThemeMode, ThemePoint};
use elaris_ui::Tx;

const PAINT_GRACE_SECONDS: f64 = 1.5;
const LOADING_LIMIT_SECONDS: f64 = 4.0;
const UPDATE_INTERVAL_SECONDS: f64 = 0.1;
const WAKE_RESOLUTION_SECONDS: f64 = 1e-9;

impl super::AppState {
    pub(super) fn poll_webpage_theme(&mut self, polled: &Polled, clock: f64, tx: &mut Tx) -> bool {
        if !self.settings.webpage_themes {
            if self.webpage_theme.tab.is_some() || self.webpage_tint.active() {
                self.webpage_theme = WebpageTheme::default();
                self.webpage_tint = Default::default();
            }
            return false;
        }
        let mut changed = self.webpage_tint.poll(clock, tx);
        for (id, ..) in &polled.committed {
            if let Some(tab) = self.browser.tab_mut(*id) {
                tab.colors.provisional_until = Some(
                    clock
                        + if tab.loading {
                            LOADING_LIMIT_SECONDS
                        } else {
                            PAINT_GRACE_SECONDS
                        },
                );
            }
            if self.webpage_theme.tab == Some(*id) {
                self.webpage_theme.next_update = clock;
            }
        }
        self.webpage_theme.clock = clock;
        if let Some(tab) = self.browser.active_tab_mut().filter(|tab| eligible(tab)) {
            changed |= self.webpage_theme.poll(tab, tx);
        } else {
            self.webpage_theme.tab = None;
        }
        changed
    }
}

fn eligible(tab: &Tab) -> bool {
    !tab.is_internal() && tab.error.is_none() && tab.crash.is_none() && !tab.load_failed
}

#[derive(Default)]
pub(super) struct WebpageTheme {
    tab: Option<TabId>,
    color: Option<[u8; 3]>,
    mix: Option<SpaceTheme>,
    clock: f64,
    next_update: f64,
    wake: Option<f64>,
}

impl WebpageTheme {
    pub(super) fn for_tab(&self, tab: &Tab) -> Option<SpaceTheme> {
        if !eligible(tab) {
            return None;
        }
        if self.tab == Some(tab.id()) {
            return self.mix;
        }
        if self.hold_until(tab).is_some() {
            tab.colors.settled
        } else {
            tab.webpage_color()
        }
        .map(webpage_theme)
    }

    fn hold_until(&self, tab: &Tab) -> Option<f64> {
        let color = tab.webpage_color();
        if color == tab.colors.settled || color.is_some_and(|rgb| !near_white(rgb)) {
            return None;
        }
        let limit = self.clock + LOADING_LIMIT_SECONDS;
        let due = tab
            .colors
            .provisional_until
            .or(tab.loading.then_some(limit))?;
        (due <= limit && due - self.clock > WAKE_RESOLUTION_SECONDS).then_some(due)
    }

    fn poll(&mut self, tab: &mut Tab, tx: &mut Tx) -> bool {
        if tab.loading {
            tab.colors
                .provisional_until
                .get_or_insert(self.clock + LOADING_LIMIT_SECONDS);
        } else if let Some(until) = &mut tab.colors.provisional_until {
            *until = until.min(self.clock + PAINT_GRACE_SECONDS);
        }
        if self.tab != Some(tab.id()) {
            self.tab = Some(tab.id());
            self.next_update = self.clock;
        }
        if let Some(due) = self.hold_until(tab) {
            self.wake_at(due, tx);
        } else if self.next_update - self.clock > WAKE_RESOLUTION_SECONDS
            && tab.webpage_color() != self.color
        {
            self.wake_at(self.next_update, tx);
            return false;
        } else {
            tab.colors.settled = tab.webpage_color();
        }
        let color = tab.colors.settled;
        if self.color == color {
            return false;
        }
        self.next_update = self.clock + UPDATE_INTERVAL_SECONDS;
        self.color = color;
        let mix = color.map(webpage_theme);
        std::mem::replace(&mut self.mix, mix) != mix
    }

    fn wake_at(&mut self, due: f64, tx: &mut Tx) {
        if self.wake != Some(due) {
            self.wake = Some(due);
            tx.wake_at(due);
        }
    }
}

fn near_white(rgb: [u8; 3]) -> bool {
    rgb.into_iter().all(|component| component >= 240)
}

fn webpage_theme(rgb: [u8; 3]) -> SpaceTheme {
    let color = elaris_ui_kit::Hsv::from_srgb8(rgb);
    let point = ThemePoint {
        hue: color.h.round() as u16 % 360,
        saturation: (color.s * 100.0).round() as u8,
    };
    let luminance = color.to_color().luminance();
    SpaceTheme {
        colors: [point; 3],
        count: 1,
        mode: if luminance < 0.18 {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        intensity: 100,
        noise: 0,
        noise_only: false,
        glass: true,
    }
}
