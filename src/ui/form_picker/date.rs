// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::tok::{space, type_};
use elaris_ui::{El, col, el, row, text};
use elaris_ui_kit::{Button, ButtonVariant, IconButton, IconButtonVariant, Kit};

use super::{ActivePicker, AppState, Theme};
use crate::ui::{icons, theme};

fn is_leap_year(year: u32) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

fn jan1_weekday(year: u32) -> u32 {
    // Gregorian weekday of January 1, with Monday = 0 and Sunday = 6.
    let prior_year = u64::from(year - 1);
    ((365 * prior_year + prior_year / 4 - prior_year / 100 + prior_year / 400) % 7) as u32
}

fn weeks_in_year(year: u32) -> u32 {
    // ISO-8601 years have 53 weeks if Jan 1 is Thursday, or Wednesday in a leap year.
    let jan1 = jan1_weekday(year);
    if jan1 == 3 || (jan1 == 2 && is_leap_year(year)) {
        53
    } else {
        52
    }
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        2 if is_leap_year(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn month_of(value: &str) -> Option<(u32, u32)> {
    let (year, rest) = value.split_once('-')?;
    let (month, _) = rest.split_once('-')?;
    let (year, month) = (year.parse().ok()?, month.parse().ok()?);
    (year > 0 && (1..=12).contains(&month)).then_some((year, month))
}

fn current_month() -> (u32, u32) {
    use std::time::{SystemTime, UNIX_EPOCH};

    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let local = elaris_ui::time::LocalTime::at(elapsed.as_millis() as i64);
    (local.year as u32, local.month)
}

fn adjacent_month(year: u32, month: u32, next: bool) -> (u32, u32) {
    match (month, next) {
        (12, true) if year < u32::MAX => (year + 1, 1),
        (1, false) if year > 1 => (year - 1, 12),
        (12, true) | (1, false) => (year, month),
        (_, true) => (year, month + 1),
        (_, false) => (year, month - 1),
    }
}

pub(super) fn calendar(
    active: &ActivePicker,
    minimum: &str,
    maximum: &str,
    theme: &Theme,
    kit: &Kit,
    compact: bool,
) -> El {
    let (year, month) = active
        .calendar_month
        .or_else(|| month_of(&active.input.text))
        .or_else(|| month_of(minimum))
        .or_else(|| month_of(maximum))
        .unwrap_or_else(current_month);
    let navigate = |label: &'static str, next| {
        let target = adjacent_month(year, month, next);
        IconButton::new(if next { &icons::FORWARD } else { &icons::BACK })
            .variant(IconButtonVariant::Ghost)
            .label(label)
            .help(label)
            .disabled(target == (year, month))
            .on_press(move |state: &mut AppState| {
                if let Some(active) = state.form_picker.as_mut() {
                    active.calendar_month = Some(target);
                }
            })
            .build(kit)
    };
    let header = row()
        .w_full()
        .center_y()
        .child(navigate("Previous month", false))
        .child(
            el().grow(1.0).center().child(
                text(format!("{year:04}-{month:02}"))
                    .font(type_::BODY)
                    .color(theme.text),
            ),
        )
        .child(navigate("Next month", true));
    // Gregorian weekday of the first day, with Monday in the first column.
    let prior_months: u64 = (1..month)
        .map(|month| u64::from(days_in_month(year, month)))
        .sum();
    let first = ((u64::from(jan1_weekday(year)) + prior_months) % 7) as u32;
    let gap = if compact { space::S1 / 2.0 } else { space::S1 };
    let day_height = if compact {
        space::S6
    } else {
        theme::ACTION_HEIGHT
    };
    let mut grid = col().w_full().gap(gap).child(header);
    let mut weekdays = row().w_full().gap(space::S1);
    for day in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] {
        weekdays = weekdays.child(
            el().w(0.0)
                .grow(1.0)
                .center()
                .child(text(day).font(type_::LABEL).color(theme.text_muted)),
        );
    }
    grid = grid.child(weekdays);
    for week in 0..(first + days_in_month(year, month)).div_ceil(7) {
        let mut line = row().w_full().gap(space::S1);
        for weekday in 0..7 {
            let slot = week * 7 + weekday;
            let cell = el().w(0.0).grow(1.0).center();
            if slot < first || slot >= first + days_in_month(year, month) {
                line = line.child(cell);
                continue;
            }
            let day = slot - first + 1;
            let value = format!("{year:04}-{month:02}-{day:02}");
            let selected = active.input.text == value;
            let enabled = within_bounds("date", &value, minimum, maximum);
            line = line.child(
                cell.child(
                    Button::new(day.to_string())
                        .variant(if selected {
                            ButtonVariant::Submit
                        } else {
                            ButtonVariant::Ghost
                        })
                        .disabled(!enabled)
                        .on_press(move |state: &mut AppState| {
                            if let Some(active) = state.form_picker.as_mut() {
                                active.input.replace_text(value.clone());
                            }
                        })
                        .build(kit)
                        .h(day_height)
                        .w_full()
                        .px(0.0)
                        .label(format!("{year:04}-{month:02}-{day:02}")),
                ),
            );
        }
        grid = grid.child(line);
    }
    grid
}

fn parse_number(value: &str, digits: usize, min: u32, max: u32) -> Option<u32> {
    if value.len() != digits || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value
        .parse()
        .ok()
        .filter(|parsed| (min..=max).contains(parsed))
}

fn parse_date(value: &str, require_day: bool) -> Option<(u32, u32, u32)> {
    let mut parts = value.split('-');
    let year = parts
        .next()
        .and_then(|part| parse_number(part, part.len().max(4), 1, u32::MAX))?;
    let month = parts.next().and_then(|part| parse_number(part, 2, 1, 12))?;
    let day = if require_day {
        parts
            .next()
            .and_then(|part| parse_number(part, 2, 1, days_in_month(year, month)))?
    } else {
        0
    };
    parts.next().is_none().then_some((year, month, day))
}

fn parse_time_ms(value: &str) -> Option<u32> {
    let mut parts = value.split(':');
    let hour = parts.next().and_then(|part| parse_number(part, 2, 0, 23))?;
    let minute = parts.next().and_then(|part| parse_number(part, 2, 0, 59))?;
    let (second, millis) = if let Some(seconds) = parts.next() {
        let (whole, fraction) = seconds
            .split_once('.')
            .map_or((seconds, None), |(whole, fraction)| (whole, Some(fraction)));
        let second = parse_number(whole, 2, 0, 59)?;
        let millis = match fraction {
            None => 0,
            Some(fraction)
                if (1..=3).contains(&fraction.len())
                    && fraction.bytes().all(|byte| byte.is_ascii_digit()) =>
            {
                let mut value = fraction.parse::<u32>().ok()?;
                for _ in fraction.len()..3 {
                    value *= 10;
                }
                value
            }
            Some(_) => return None,
        };
        (second, millis)
    } else {
        (0, 0)
    };
    parts
        .next()
        .is_none()
        .then_some(((hour * 60 + minute) * 60 + second) * 1000 + millis)
}

fn parse_key(kind: &str, value: &str) -> Option<(u32, u32, u32, u32)> {
    match kind {
        "date" => {
            let (year, month, day) = parse_date(value, true)?;
            Some((year, month, day, 0))
        }
        "month" => {
            let (year, month, _) = parse_date(value, false)?;
            Some((year, month, 0, 0))
        }
        "time" => Some((0, 0, 0, parse_time_ms(value)?)),
        "week" => {
            let (year, week) = value.split_once("-W")?;
            let year = parse_number(year, year.len().max(4), 1, u32::MAX)?;
            let week = parse_number(week, 2, 1, weeks_in_year(year))?;
            Some((year, week, 0, 0))
        }
        "datetime-local" => {
            let (day, clock) = value.split_once('T')?;
            let (year, month, day) = parse_date(day, true)?;
            let ms = parse_time_ms(clock)?;
            Some((year, month, day, ms))
        }
        _ => None,
    }
}

pub(super) fn within_bounds(kind: &str, value: &str, minimum: &str, maximum: &str) -> bool {
    let Some(value) = parse_key(kind, value) else {
        return false;
    };
    let min_key = parse_key(kind, minimum);
    let max_key = parse_key(kind, maximum);
    let above_minimum = min_key.is_none_or(|min| value >= min);
    let below_maximum = max_key.is_none_or(|max| value <= max);
    if kind == "time"
        && let (Some(min), Some(max)) = (min_key, max_key)
        && min > max
    {
        above_minimum || below_maximum
    } else {
        above_minimum && below_maximum
    }
}

pub(super) fn valid_value(kind: &str, value: &str) -> bool {
    parse_key(kind, value).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_time_and_datetime_bounds_compare_instants() {
        assert!(within_bounds("time", "09:30:00", "", "09:30"));
        assert!(within_bounds("time", "09:30", "09:30:00", ""));
        assert!(within_bounds("time", "09:30:00.5", "", "09:30:00.500"));
        assert!(within_bounds("time", "09:30:00.05", "", "09:30:00.5"));
        assert!(!within_bounds("time", "09:30:00.5", "", "09:30:00.05"));
        assert!(within_bounds("time", "23:00", "22:00", "02:00"));
        assert!(within_bounds("time", "01:00", "22:00", "02:00"));
        assert!(!within_bounds("time", "12:00", "22:00", "02:00"));
        assert!(within_bounds("time", "09:30", "09:30:00", "09:30"));
        assert!(!within_bounds("time", "12:00", "09:30:00", "09:30"));
        assert!(within_bounds(
            "datetime-local",
            "2026-06-01T09:30:00",
            "",
            "2026-06-01T09:30"
        ));
        assert!(within_bounds(
            "datetime-local",
            "2026-06-01T09:30:00.5",
            "2026-06-01T09:30:00.500",
            ""
        ));
    }

    #[test]
    fn week_validation_respects_iso_52_and_53_week_years() {
        assert!(!valid_value("week", "2025-W53"));
        assert!(valid_value("week", "2026-W53"));
        assert!(valid_value("week", "2020-W53"));
        assert!(valid_value("week", "2025-W52"));
    }
}
