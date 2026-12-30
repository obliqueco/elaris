// SPDX-License-Identifier: GPL-3.0-only

use super::icon;
use elaris_ui::Icon;

pub(crate) static MAXIMIZE: Icon = icon(
    "maximize",
    r#"<g transform="scale(0.6666667)" fill="none" stroke="currentColor" stroke-width="2"><rect x="4" y="4" width="16" height="16"/></g>"#,
);

pub(crate) static WINDOW_MAXIMIZE: Icon = icon(
    "window-maximize",
    r#"<rect x="3.5" y="3.5" width="9" height="9" rx="1.6" fill="none" stroke="currentColor" stroke-width="1.55"/>"#,
);

pub(crate) static RESTORE: Icon = icon(
    "restore",
    r#"<g fill="none" stroke="currentColor" stroke-width="1.55"><rect x="3" y="5.5" width="7.5" height="7.5" rx="1"/><path d="M5.5 5.5V4Q5.5 3 6.5 3H12Q13 3 13 4V9.5Q13 10.5 12 10.5H10.5"/></g>"#,
);
