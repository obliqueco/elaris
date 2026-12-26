// SPDX-License-Identifier: GPL-3.0-only

//! Coordinates a live tab handoff across independently polled Rune windows. A handoff carries
//! one tab, or every tab of a split, which arrives as the same split.

use std::cell::RefCell;

use elaris_ui::Tx;

use super::{AppState, WINDOW_REGISTRY};
use crate::browser::Browser;
use crate::tab::{TabId, TabSection};
use elaris_session::Session;

mod transit;
use transit::InTransit;

thread_local! {
    static TRANSFER: RefCell<Option<Transfer>> = const { RefCell::new(None) };
}

struct Transfer {
    source: u64,
    destination: u64,
    /// One tab, or a whole split's tabs in pane order.
    tabs: Vec<TabId>,
    section: TabSection,
    index: usize,
    window_index: bool,
    /// The exact root entry slot the drop named, which an index cannot tell apart beside an
    /// empty folder. None places by `index` alone.
    slot: Option<usize>,
    phase: Phase,
}

enum Phase {
    Requested {
        runtime: Box<Browser>,
        internal: bool,
        /// The profiles the moving tabs live in, which the destination must browse with too.
        profiles: Vec<elaris_core::context::ProfileId>,
    },
    Prepared,
    InTransit(Box<InTransit>),
    Cancelled(Box<InTransit>),
    /// The source's session as saved, and the session revision it holds.
    Committed(Box<Session>, u64),
}

impl Transfer {
    fn involves(&self, id: u64) -> bool {
        self.source == id || self.destination == id
    }
}

/// Whether a move from or to window `id` is pending. Such a window keeps every profile it
/// holds, so moved tabs find their storage on arrival or on rollback.
pub(super) fn involves(id: u64) -> bool {
    TRANSFER.with_borrow(|pending| {
        pending
            .as_ref()
            .is_some_and(|transfer| transfer.involves(id))
    })
}

/// Whether a move from or to window `id` may still succeed or fail.
pub(super) fn undecided(id: u64) -> bool {
    TRANSFER.with_borrow(|pending| {
        pending.as_ref().is_some_and(|transfer| {
            transfer.involves(id) && !matches!(transfer.phase, Phase::Committed(..))
        })
    })
}

/// Whether `tab` landed in another window, and its window `source` has yet to take note.
pub(super) fn committed(source: u64, tab: TabId) -> bool {
    TRANSFER.with_borrow(|pending| {
        pending.as_ref().is_some_and(|transfer| {
            transfer.source == source
                && transfer.tabs.contains(&tab)
                && matches!(transfer.phase, Phase::Committed(..))
        })
    })
}

/// Says why an edit waits for a moving tab, which no window's session holds until it lands.
pub(super) const WAIT: &str = "A tab is moving between windows. Try again when it lands.";

pub(super) fn in_progress() -> bool {
    TRANSFER.with_borrow(Option::is_some)
}

/// The tabs a drag of `tab` carries to another window: its whole split when the drag holds the
/// split's row, else `tab` alone.
pub(super) fn moving_tabs(browser: &Browser, tab: TabId, grouped: bool) -> Vec<TabId> {
    if grouped {
        browser.split_members(tab)
    } else {
        vec![tab]
    }
}

/// The pane slots a released `card` stands for, open picker slots included: its split's panes
/// while the split holds exactly the card's tabs, else the card's lone tab.
pub(super) fn card_slots(browser: &Browser, card: &[TabId]) -> Vec<Option<TabId>> {
    if card.len() <= 1 {
        return card.iter().copied().map(Some).collect();
    }
    browser
        .splits()
        .find(|split| split.tabs().eq(card.iter().copied()))
        .map_or_else(Vec::new, |split| split.panes().to_vec())
}

/// The tabs to move for a drag released as `slots`: [`moving_tabs`], in pane order, while the
/// split still has exactly those slots. None once the split changed after release, such as a
/// config reload lowering the pane limit, so the whole move cancels instead of leaving a pane
/// behind or closing an open picker.
pub(super) fn released_tabs(
    browser: &Browser,
    tab: TabId,
    slots: &[Option<TabId>],
) -> Option<Vec<TabId>> {
    let card: Vec<TabId> = slots.iter().flatten().copied().collect();
    let unchanged = card.len() <= 1
        || browser
            .splits()
            .any(|split| split.contains(tab) && split.panes() == slots);
    (unchanged && browser.carries(tab, &card)).then(|| moving_tabs(browser, tab, card.len() > 1))
}

/// Whether every one of `tabs` is an internal page, or `None` when one of them is missing.
fn all_internal(browser: &Browser, tabs: &[TabId]) -> Option<bool> {
    tabs.iter()
        .map(|tab| browser.tab(*tab).map(crate::tab::Tab::is_internal))
        .try_fold(true, |all, internal| Some(internal? && all))
}

impl AppState {
    /// Requests a transfer while the source still owns the tabs. Only one handoff is in flight.
    /// The tabs land at `index` in `section`, or at root entry `slot` when it is known.
    pub(crate) fn request_tab_transfer(
        &self,
        tabs: Vec<TabId>,
        destination: u64,
        section: TabSection,
        index: usize,
        slot: Option<usize>,
    ) -> bool {
        self.queue_tab_transfer(tabs, destination, section, index, slot, false)
    }

    pub(super) fn request_extension_transfer(
        &self,
        tab: TabId,
        destination: u64,
        index: usize,
    ) -> bool {
        let Some(section) = self.browser.tab(tab).map(crate::tab::Tab::section) else {
            return false;
        };
        self.queue_tab_transfer(vec![tab], destination, section, index, None, true)
    }

    fn queue_tab_transfer(
        &self,
        tabs: Vec<TabId>,
        destination: u64,
        section: TabSection,
        index: usize,
        slot: Option<usize>,
        window_index: bool,
    ) -> bool {
        let Some(internal) = all_internal(&self.browser, &tabs) else {
            return false;
        };
        if tabs.is_empty() || self.window_id == destination || !self.workers_started {
            return false;
        }
        let registered = WINDOW_REGISTRY.get().is_some_and(|registry| {
            let registry = registry
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            [self.window_id, destination].into_iter().all(|id| {
                registry
                    .get(&id)
                    .is_some_and(elaris_ui::WindowHandle::is_ready)
            })
        });
        if !registered {
            return false;
        }
        let mut profiles: Vec<_> = tabs
            .iter()
            .filter_map(|tab| self.browser.tab(*tab).map(crate::tab::Tab::profile))
            .collect();
        profiles.sort_by_key(|profile| profile.raw());
        profiles.dedup();
        let accepted = TRANSFER.with_borrow_mut(|pending| {
            if pending.is_some() {
                return false;
            }
            *pending = Some(Transfer {
                source: self.window_id,
                destination,
                tabs,
                section,
                index,
                window_index,
                slot,
                phase: Phase::Requested {
                    runtime: Box::new(self.browser.transfer_buffer()),
                    internal,
                    profiles,
                },
            });
            true
        });
        if accepted {
            crate::engine::wake_all_windows();
        }
        accepted
    }

    pub(super) fn tab_transfer_blocks_session(&self) -> bool {
        TRANSFER.with_borrow(|pending| {
            pending.as_ref().is_some_and(|transfer| {
                transfer.involves(self.window_id)
                    && matches!(transfer.phase, Phase::InTransit(_) | Phase::Cancelled(_))
            })
        })
    }

    pub(crate) fn cancel_tab_transfer(&mut self) -> bool {
        let changed = TRANSFER.with_borrow_mut(|pending| {
            let Some(mut transfer) = pending.take() else {
                return false;
            };
            if !transfer.involves(self.window_id) {
                *pending = Some(transfer);
                return false;
            }
            if matches!(transfer.phase, Phase::Committed(..)) {
                *pending = Some(transfer);
                return false;
            }
            if let Phase::InTransit(mut moved) | Phase::Cancelled(mut moved) = transfer.phase {
                if self.window_id == transfer.source {
                    moved.restore(self);
                } else {
                    transfer.phase = Phase::Cancelled(moved);
                    *pending = Some(transfer);
                }
            }
            true
        });
        if changed {
            super::cross_window_drag::clear(self.window_id);
            crate::engine::wake_all_windows();
        }
        changed
    }

    pub(super) fn closing_tab_transfer(&mut self) {
        self.cancel_tab_transfer();
        TRANSFER.with_borrow_mut(|pending| {
            if pending.as_ref().is_some_and(|transfer| {
                transfer.source == self.window_id && matches!(transfer.phase, Phase::Committed(..))
            }) {
                pending.take();
                self.merged_away =
                    self.browser.tabs().is_empty() && self.browser.folders().is_empty();
            }
        });
    }

    pub(super) fn advance_tab_transfer(&mut self, tx: &mut Tx) -> bool {
        // A move cancelled or failed in the source never tells this window, so it lets go of
        // the profiles it opened for it once the move is gone.
        if self.holds_transfer_profiles && !involves(self.window_id) {
            self.holds_transfer_profiles = false;
            self.retire_unused_profiles();
        }
        let preparing_source = TRANSFER.with_borrow(|pending| {
            pending.as_ref().is_some_and(|transfer| {
                transfer.source == self.window_id && matches!(transfer.phase, Phase::Prepared)
            })
        });
        if preparing_source {
            self.persist_session_if_changed();
        }
        // Retiring reads the pending move, so it waits until this borrow ends.
        let mut retire = false;
        let progressed = TRANSFER.with_borrow_mut(|pending| {
            let Some(mut transfer) = pending.take() else {
                return false;
            };
            let id = self.window_id;
            transfer.phase = match transfer.phase {
                Phase::Requested {
                    runtime,
                    internal,
                    profiles,
                } if id == transfer.destination => {
                    // A favourite shows only with spaces of its own profile.
                    let favourite_elsewhere = transfer.section == TabSection::Favourite
                        && profiles
                            .iter()
                            .any(|profile| *profile != self.browser.active_profile());
                    if transfer.window_index {
                        // Extensions address only windows that use the Default profile, which
                        // this one may have stopped using since they asked.
                        if self
                            .browser
                            .profile_by_raw(elaris_core::context::ProfileId::DEFAULT.raw())
                            .is_none()
                        {
                            super::cross_window_drag::clear(id);
                            retire = true;
                            return true;
                        }
                        let start = transfer
                            .section
                            .range(self.browser.shown_tabs(), crate::tab::Tab::section)
                            .start;
                        let Some(index) = transfer.index.checked_sub(start) else {
                            super::cross_window_drag::clear(id);
                            retire = true;
                            return true;
                        };
                        transfer.index = index;
                    }
                    if !self.workers_started
                        || favourite_elsewhere
                        || profiles
                            .iter()
                            .any(|profile| self.represent_profile(profile.raw()).is_none())
                        || transfer.tabs.iter().any(|tab| {
                            self.browser
                                .prepare_transfer(
                                    *tab,
                                    transfer.section,
                                    transfer.index,
                                    &runtime,
                                    internal,
                                )
                                .is_err()
                        })
                    {
                        super::cross_window_drag::clear(id);
                        retire = true;
                        return true;
                    }
                    self.holds_transfer_profiles = true;
                    Phase::Prepared
                }
                Phase::Prepared if id == transfer.source => {
                    let Some(moved) = InTransit::extract(self, &transfer.tabs) else {
                        super::cross_window_drag::clear(id);
                        return true;
                    };
                    Phase::InTransit(Box::new(moved))
                }
                Phase::InTransit(mut moved) if id == transfer.destination => {
                    match moved.commit(
                        self,
                        transfer.source,
                        &transfer.tabs,
                        transfer.section,
                        transfer.index,
                        transfer.slot,
                    ) {
                        Ok(()) => {
                            super::detach::committed(self, &transfer.tabs);
                            super::cross_window_drag::finish(self, &transfer.tabs, true, tx);
                            if let Some(window) = WINDOW_REGISTRY.get().and_then(|registry| {
                                registry
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                                    .get(&id)
                                    .cloned()
                            }) {
                                window.focus();
                            }
                            tx.focus_when_shown(
                                crate::ui::viewport::focus_key(&self.browser),
                                false,
                            );
                            Phase::Committed(Box::new(moved.source_session), moved.source_revision)
                        }
                        Err(error) => {
                            super::cross_window_drag::finish(self, &transfer.tabs, false, tx);
                            retire = true;
                            elaris_core::log::warn!("browser", "tab transfer failed: {error}");
                            Phase::Cancelled(moved)
                        }
                    }
                }
                Phase::Committed(session, revision) if id == transfer.source => {
                    self.last_saved_session = Some(*session);
                    self.saved_session_revision = revision;
                    self.extension_move_landed(&transfer.tabs);
                    retire = true;
                    self.tab_drag.cancel();
                    // A window keeps its spaces open when the user set them up, and its live
                    // tabs even when the saved session leaves them out.
                    if self.browser.tabs().is_empty()
                        && self.session_snapshot().is_empty()
                        && WINDOW_REGISTRY.get().is_some_and(|registry| {
                            registry
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .get(&transfer.destination)
                                .is_some_and(elaris_ui::WindowHandle::is_ready)
                        })
                    {
                        self.merged_away = true;
                        tx.close_window();
                    }

                    return true;
                }
                Phase::InTransit(mut moved) if id == transfer.source => {
                    moved.refresh_source(self);
                    transfer.phase = Phase::InTransit(moved);
                    *pending = Some(transfer);
                    return false;
                }
                Phase::Cancelled(mut moved) if id == transfer.source => {
                    moved.restore(self);
                    return true;
                }
                phase => {
                    transfer.phase = phase;
                    *pending = Some(transfer);
                    return false;
                }
            };
            *pending = Some(transfer);
            true
        });
        if retire {
            self.retire_unused_profiles();
        }
        if progressed {
            crate::engine::wake_all_windows();
        }
        progressed
    }

    pub(super) fn persist_transfer(
        &mut self,
        source: u64,
        source_session: &Session,
        source_taken: std::time::Instant,
    ) -> Result<(), String> {
        // Both windows belong to the same browsing mode. Private handoffs are memory-only, and
        // mini windows are never saved.
        let from_mini = super::is_mini_window(source);
        if self.browser.private || (from_mini && self.is_mini()) {
            return Ok(());
        }
        let Some(storage) = self.session_storage() else {
            return Ok(());
        };
        let shared = self.session_shared();
        let mut registry = shared.sessions();
        let destination_session = self.session_snapshot();
        // Under the session lock, so a clear cannot land between this check and the save: the
        // source's pages of a profile cleared since its snapshot all predate that clear.
        let mut source_session = source_session.clone();
        {
            let cleared = shared
                .history_cleared
                .read()
                .expect("history cutoff lock poisoned");
            source_session.clear_history(|_, owner| {
                cleared.get(&owner).is_some_and(|time| *time > source_taken)
            });
        }
        let updated = registry.transferred(
            source,
            (!from_mini).then_some(&source_session),
            self.window_id,
            (!self.is_mini()).then_some(&destination_session),
        );
        // A write that fails later than this could no longer undo the move.
        storage.commit_merged_session(&updated)?;
        *registry = updated;
        self.last_saved_session = Some(destination_session);
        self.saved_session_revision = self.browser.session_revision();
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests;
