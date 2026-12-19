// SPDX-License-Identifier: GPL-3.0-only

use super::icon;
use elaris_ui::Icon;

pub(crate) static DOWNLOAD: Icon = icon(
    "download",
    r#"<g transform="scale(0.6666667)" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 14v3a3 3 0 0 0 3 3h10a3 3 0 0 0 3-3v-3"/><path d="M12 3V15"/><path d="M7 10L12 15L17 10"/></g>"#,
);

pub(crate) static DOWNLOAD_MOTION: Icon = icon(
    "download-motion",
    r#"<g transform="scale(0.6666667)" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 14v3a3 3 0 0 0 3 3h10a3 3 0 0 0 3-3v-3"/><g><animateTransform attributeName="transform" type="translate" values="0 0;0 3;0 0" keyTimes="0;0.5;1" calcMode="spline" keySplines="0.4 0 0.2 1;0.4 0 0.2 1" dur="0.5s"/><path d="M12 3V15"/><path d="M7 10L12 15L17 10"/></g></g>"#,
);
