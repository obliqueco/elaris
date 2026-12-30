// SPDX-License-Identifier: GPL-3.0-only

//! Downloads: a sidebar trigger, a window-wide panel that shares the omnibox's glass surface and
//! lists running transfers above the saved history, and a slim progress strip that stands in for
//! the panel in the sidebar while files arrive.

use std::time::{Duration, SystemTime};

use elaris_ui::tok::{space, type_};
use elaris_ui::{El, LoopSpec, Transition, col, el, row, text};

use crate::app::AppState;
use crate::ui::components::animated_icon;
use crate::ui::components::controls;
use crate::ui::components::hover_highlight;
use crate::ui::theme::{self, Theme};
use elaris_core::downloads::{Download, DownloadId, Status};

mod actions;
pub(super) mod list;
mod panel;

pub(crate) use panel::{reconcile, toggle, view};

pub(super) fn empty_detail(private: bool) -> &'static str {
    if private {
        "Closing the last private window that shares this list clears it. Downloaded files stay on your device."
    } else {
        "Files you download appear here."
    }
}

/// Whether the toolbar shows its Downloads button, which the idle setting can hide.
pub(crate) fn trigger_visible(state: &AppState) -> bool {
    !state.settings.hide_idle_downloads_button || state.browser.has_session_downloads()
}

/// The Downloads button, with a count of running transfers.
pub(crate) fn trigger(state: &AppState, theme: &Theme) -> El {
    let active = state.browser.active_download_count();
    let reduced = state.reduced_motion();
    let frame =
        controls::icon_button_frame("downloads-button", "Downloads", theme::ICON_BUTTON, theme);
    let mut button = hover_highlight::attach(frame)
        .child(animated_icon::glyph(
            state,
            &animated_icon::DOWNLOAD,
            "downloads-button",
            "downloads-glyph",
            theme::ICON,
            theme.icon,
            reduced,
        ))
        .on_hover_change({
            let icon = animated_icon::hover_change("downloads-button", &animated_icon::DOWNLOAD);
            move |state: &mut AppState, inside, tx| {
                icon(state, inside, tx);
                let shelf = &mut state.downloads_shelf;
                if shelf.button_hovered != inside {
                    shelf.button_hovered = inside;
                    // A moment to cross the gap to the shelf before it hides.
                    shelf.grace_until = (!inside).then(|| tx.clock() + theme::DOWNLOAD_SHELF_GRACE);
                    if !inside {
                        tx.wake_after(Duration::from_secs_f64(theme::DOWNLOAD_SHELF_GRACE));
                    }
                    tx.animated();
                }
            }
        })
        .on_drag(animated_icon::press_change("downloads-button"))
        .on_press_tx(|state: &mut AppState, tx| toggle(state, tx));
    if active > 0 {
        let count = if active > 9 {
            "9+".to_owned()
        } else {
            active.to_string()
        };
        let badge_width = if active > 9 { 18.0 } else { 14.0 };
        button = button.child(
            col()
                .key("downloads-active-count")
                .absolute(theme::ICON_BUTTON - badge_width + 2.0, -2.0)
                .size(badge_width, 14.0)
                .center()
                .radius(7.0)
                .fill(theme.icon)
                .child(text(count).font(type_::LABEL).color(theme.page)),
        );
    }
    button
}

/// What keeps the sidebar's recent-downloads shelf on screen.
#[derive(Debug, Default)]
pub(crate) struct Shelf {
    pub(crate) button_hovered: bool,
    hovered: bool,
    /// When the shelf hides after the pointer left the Downloads button without reaching it.
    grace_until: Option<f64>,
    /// The shelf item under the pointer, which shows its controls.
    hovered_item: Option<DownloadId>,
    /// When the shelf hides after the last transfer finished, on the frame clock.
    linger_until: Option<f64>,
    /// The panel's hovered button. Liquid Glass draws the panel from an inert copy that shows no
    /// pointer state, so hover is painted from here instead.
    hovered_button: Option<String>,
    /// The panel row the keyboard or pointer last picked, as the omnibox selects a result.
    selected: Option<(DownloadId, usize)>,
}

#[cfg(test)]
impl Shelf {
    pub(crate) fn selected_index(&self) -> Option<usize> {
        self.selected.map(|(_, index)| index)
    }
}

/// Holds the shelf while transfers run and for a while after the last one ends.
pub(crate) fn settle_shelf(state: &mut AppState, clock: f64, tx: &mut elaris_ui::Tx) -> bool {
    let shelf = &mut state.downloads_shelf;
    let graced = match shelf.grace_until {
        Some(until) if shelf.hovered || clock >= until => {
            shelf.grace_until = None;
            tx.animated();
            true
        }
        _ => false,
    };
    if state.browser.has_unfinished_downloads() {
        if shelf.linger_until.is_none() {
            tx.animated();
        }
        shelf.linger_until = Some(clock + theme::DOWNLOAD_SHELF_LINGER);
        tx.wake_after(Duration::from_secs_f64(theme::DOWNLOAD_SHELF_LINGER));
        return graced;
    }
    match shelf.linger_until {
        Some(until) if clock >= until => {
            shelf.linger_until = None;
            tx.animated();
            true
        }
        _ => graced,
    }
}

/// The sidebar's shelf above its bottom controls: running transfers while they last and a little
/// after, or the latest few while the Downloads button is hovered. Pressing one opens the panel.
pub(crate) fn strip(state: &AppState, theme: &Theme, reduced: bool) -> Option<El> {
    let shelf = &state.downloads_shelf;
    if state.downloads_open
        || !(shelf.button_hovered
            || shelf.hovered
            || shelf.grace_until.is_some()
            || shelf.linger_until.is_some())
    {
        return None;
    }
    let (items, active) = state
        .browser
        .map_download_rows(theme::DOWNLOAD_SHELF_ITEMS, |download| {
            shelf_item(state, download, theme, reduced)
        });
    let active_more = active.saturating_sub(theme::DOWNLOAD_SHELF_ITEMS);
    if items.is_empty() {
        return None;
    }
    let mut shelf = col()
        .key("downloads-strip")
        .w_full()
        .gap(theme::TAB_GAP)
        .role("list")
        .label("Recent downloads")
        .on_hover_change(|state: &mut AppState, inside, tx| {
            let shelf = &mut state.downloads_shelf;
            if shelf.hovered != inside {
                shelf.hovered = inside;
                if inside {
                    shelf.grace_until = None;
                } else {
                    shelf.hovered_item = None;
                }
                tx.animated();
            }
        })
        .transition(if reduced {
            Transition::none()
        } else {
            Transition::offset(0.0, theme::DOWNLOAD_STRIP_ENTER_OFFSET)
                .combined(Transition::opacity())
        })
        .token_motion(if reduced {
            elaris_ui::Spring::NONE
        } else {
            theme::OMNIBOX_MOTION
        });
    for (index, item) in items.into_iter().enumerate() {
        shelf = shelf.child(
            item.transition(theme::overlay_row_transition(
                reduced,
                elaris_ui::Side::Bottom,
            ))
            .enter_delay(theme::overlay_row_delay(index, reduced)),
        );
    }
    if active_more > 0 {
        let label = format!("{active_more} more downloading");
        shelf = shelf.child(
            row()
                .key("downloads-strip-more")
                .w_full()
                .px(theme::DOWNLOAD_STRIP_PADDING)
                .py(space::S1)
                .radius(state.chrome_radius())
                .hover(theme.hover)
                .press(theme.press)
                .role("button")
                .focusable(true)
                .transition(theme::overlay_row_transition(
                    reduced,
                    elaris_ui::Side::Bottom,
                ))
                .on_press_tx(|state: &mut AppState, tx| toggle(state, tx))
                .child(text(label).font(type_::LABEL).color(theme.text_muted)),
        );
    }
    Some(shelf)
}

fn shelf_item(state: &AppState, download: &Download, theme: &Theme, reduced: bool) -> El {
    let status = status_text(download);
    let id = download.id;
    let hovered = state.downloads_shelf.hovered_item == Some(id);
    let trailing = match (download.status, progress(download)) {
        _ if hovered => None,
        (Status::Paused, _) => Some("Paused".to_owned()),
        (_, Some(progress)) => Some(format!("{:.0}%", progress * 100.0)),
        _ => None,
    };
    let mut details = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(theme::DOWNLOAD_STRIP_GAP / 2.0)
        .child(
            row()
                .w_full()
                .gap(theme::DOWNLOAD_STRIP_GAP)
                .center_y()
                .child(
                    text(download.filename.clone())
                        .font(type_::LABEL)
                        .color(theme.text)
                        .single_line()
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .children(trailing.map(|trailing| {
                    text(trailing)
                        .font(type_::LABEL)
                        .color(theme.text_muted)
                        .single_line()
                })),
        );
    details = if download.status.is_active() {
        details.child(progress_bar(download, theme, reduced, "downloads-strip"))
    } else {
        details.child(
            text(&status)
                .font(type_::LABEL)
                .color(theme.text_muted)
                .single_line()
                .truncate(),
        )
    };
    row()
        .key(format!("downloads-strip-item-{}", id.get()))
        .w_full()
        .px(theme::DOWNLOAD_STRIP_PADDING)
        .py(space::S1)
        .gap(theme::DOWNLOAD_STRIP_GAP + space::S1)
        .center_y()
        .radius(state.chrome_radius())
        .continuous_corners()
        .hover(theme.hover)
        .press(theme.press)
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .focusable(true)
        .role("button")
        .label(format!("{}, {}", download.filename, status))
        .help(if download.status == Status::Completed {
            "Open file"
        } else {
            "Show downloads"
        })
        .on_press_tx(move |state: &mut AppState, tx| {
            if state.browser.open_download(id).is_err() {
                toggle(state, tx);
            }
        })
        .on_hover_change(move |state: &mut AppState, inside, tx| {
            let item = &mut state.downloads_shelf.hovered_item;
            if inside && *item != Some(id) {
                *item = Some(id);
            } else if !inside && *item == Some(id) {
                *item = None;
            } else {
                return;
            }
            tx.animated();
        })
        .child(file_tile(
            download,
            theme::DOWNLOAD_STRIP_TILE,
            theme,
            "downloads-strip",
        ))
        .child(details)
        .children(hovered.then(|| {
            actions::buttons(state, download, theme, "downloads-strip").transition(if reduced {
                Transition::none()
            } else {
                Transition::scale(theme::OMNIBOX_SCOPE_SCALE).combined(Transition::opacity())
            })
        }))
}

/// A thin track whose fill springs toward the transfer's progress, or sweeps while its size is
/// unknown.
fn progress_bar(download: &Download, theme: &Theme, reduced: bool, scope: &str) -> El {
    let id = download.id.get();
    let fill = match progress(download) {
        Some(progress) => el()
            .key(format!("{scope}-fill-{id}"))
            .h_full()
            .w_frac(progress)
            .radius(theme::DOWNLOAD_PROGRESS_HEIGHT / 2.0)
            .fill(theme.icon)
            .token_motion(if reduced {
                elaris_ui::Spring::NONE
            } else {
                theme::DOWNLOAD_PROGRESS_MOTION
            }),
        None => {
            let fill = el()
                .key(format!("{scope}-indeterminate-{id}"))
                .h_full()
                .w_frac(0.25)
                .radius(theme::DOWNLOAD_PROGRESS_HEIGHT / 2.0)
                .fill(theme.icon);
            if reduced || download.status == Status::Paused {
                fill
            } else {
                fill.looping(LoopSpec::slide(
                    theme::DOWNLOAD_INDETERMINATE_PERIOD,
                    [-1.0, 0.0],
                    [4.0, 0.0],
                ))
            }
        }
    };
    el().key(format!("{scope}-progress-{id}"))
        .w_full()
        .h(theme::DOWNLOAD_PROGRESS_HEIGHT)
        .clip_soft(0.0)
        .radius(theme::DOWNLOAD_PROGRESS_HEIGHT / 2.0)
        .fill(theme.overlay_border)
        .child(fill)
}

/// A rounded tile naming the file's type by its extension.
fn file_tile(download: &Download, size: f32, theme: &Theme, scope: &str) -> El {
    let extension = download.filename.rsplit_once('.').filter(|(base, ext)| {
        !base.is_empty()
            && (1..=4).contains(&ext.len())
            && ext.bytes().all(|b| b.is_ascii_alphanumeric())
    });
    let mark = if let Some((_, ext)) = extension {
        let label = ext.to_ascii_uppercase();
        let style = if label.len() == 4 {
            theme::DOWNLOAD_EXTENSION
        } else {
            type_::LABEL
        };
        let style = if elaris_ui::text::advance(&label, style) > size - space::S1 {
            theme::DOWNLOAD_EXTENSION.mono()
        } else {
            style
        };
        text(label).font(style).single_line().max_w(size).truncate()
    } else {
        elaris_ui::icon(&crate::ui::icons::PAGE, theme::ICON)
    };
    col()
        .key(format!("{scope}-icon-{}", download.id.get()))
        .size(size, size)
        .center()
        .radius(theme::MENU_ITEM_RADIUS)
        .continuous_corners()
        .fill(theme.overlay_well)
        .child(mark.color(theme.text_muted).a11y_hidden())
}

fn status_text(download: &Download) -> String {
    match download.status {
        Status::Pending => "Starting…".to_owned(),
        Status::Downloading if download.retrying => "Connection lost · retrying…".to_owned(),
        Status::Downloading => match download.total_bytes {
            Some(total) => format!(
                "{} of {}",
                format_bytes(download.bytes_downloaded),
                format_bytes(total)
            ),
            None => format!("{} downloaded", format_bytes(download.bytes_downloaded)),
        },
        Status::Completed => match &download.error {
            Some(error) => error.clone(),
            None => finished(download, &format_bytes(download.bytes_downloaded)),
        },
        Status::Failed => format!(
            "Failed · {}",
            download.error.as_deref().unwrap_or("unknown error")
        ),
        Status::Cancelled => finished(download, "Cancelled"),
        Status::Paused => match download.total_bytes {
            Some(total) => format!(
                "Paused · {} of {}",
                format_bytes(download.bytes_downloaded),
                format_bytes(total)
            ),
            None => format!("Paused · {}", format_bytes(download.bytes_downloaded)),
        },
        _ => "Download status unavailable".to_owned(),
    }
}

/// `lead` followed by how long ago the download started, once it is history.
fn finished(download: &Download, lead: &str) -> String {
    match SystemTime::now().duration_since(download.started_at) {
        Ok(elapsed) => format!("{lead} · {}", ago(elapsed)),
        Err(_) => lead.to_owned(),
    }
}

fn ago(elapsed: Duration) -> String {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    match elapsed.as_secs() {
        seconds if seconds < MINUTE => "Just now".to_owned(),
        seconds if seconds < HOUR => format!("{} min ago", seconds / MINUTE),
        seconds if seconds < DAY => format!("{} h ago", seconds / HOUR),
        seconds if seconds < 2 * DAY => "Yesterday".to_owned(),
        seconds => format!("{} days ago", seconds / DAY),
    }
}

fn progress(download: &Download) -> Option<f32> {
    if !download.status.is_active() {
        return None;
    }
    let total = download.total_bytes.filter(|total| *total > 0)?;
    Some((download.bytes_downloaded as f64 / total as f64).clamp(0.0, 1.0) as f32)
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut amount = bytes as f64;
    let mut unit = 0;
    while amount >= 1024.0 && unit < UNITS.len() - 1 {
        amount /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{amount:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::ago;
    use std::time::Duration;

    #[test]
    fn elapsed_time_reads_naturally() {
        assert_eq!(ago(Duration::from_secs(5)), "Just now");
        assert_eq!(ago(Duration::from_secs(5 * 60)), "5 min ago");
        assert_eq!(ago(Duration::from_secs(3 * 3600)), "3 h ago");
        assert_eq!(ago(Duration::from_secs(30 * 3600)), "Yesterday");
        assert_eq!(ago(Duration::from_secs(5 * 86_400)), "5 days ago");
    }
}
