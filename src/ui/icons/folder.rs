// SPDX-License-Identifier: GPL-3.0-only

use super::icon;
use elaris_ui::Icon;

pub(crate) static FOLDER: Icon = icon(
    "folder",
    r#"<g transform="scale(0.6666667)" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 4H8.59A1 1 0 0 1 9.29 4.29L10.71 5.71A1 1 0 0 0 11.41 6H18A3 3 0 0 1 21 9V17A3 3 0 0 1 18 20H6A3 3 0 0 1 3 17V7A3 3 0 0 1 6 4Z"/><path d="M3 10H21"/></g>"#,
);

// The paths meet at (3, 17). Skew around that point so the hinge stays joined.
pub(crate) static FOLDER_MOTION: Icon = icon(
    "folder-motion",
    r#"<g transform="scale(0.6666667)" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
      <g transform="translate(0 17)">
        <path d="M3 0V-10A3 3 0 0 1 6 -13H8.59L10.59 -11H17.5A3 3 0 0 1 20.5 -8V-7">
          <animateTransform attributeName="transform" type="skewX" values="0;7" dur="0.2s" calcMode="spline" keySplines="0.42 0 0 1" fill="freeze"/>
        </path>
        <path d="M3 -7H20.5V0A3 3 0 0 1 17.5 3H6A3 3 0 0 1 3 0Z">
          <animateTransform attributeName="transform" type="skewX" values="0;-20" dur="0.2s" calcMode="spline" keySplines="0.42 0 0 1" fill="freeze"/>
        </path>
      </g>
    </g>"#,
);

pub(crate) static FOLDER_PLUS: Icon = icon(
    "folder-plus",
    r#"<g transform="scale(0.6666667)" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 4H8.59A1 1 0 0 1 9.29 4.29L10.71 5.71A1 1 0 0 0 11.41 6H18A3 3 0 0 1 21 9V17A3 3 0 0 1 18 20H6A3 3 0 0 1 3 17V7A3 3 0 0 1 6 4Z"/><path d="M12 10V16"/><path d="M9 13H15"/></g>"#,
);

pub(crate) static FOLDER_MINUS: Icon = icon(
    "folder-minus",
    r#"<g transform="scale(0.6666667)" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 4H8.59A1 1 0 0 1 9.29 4.29L10.71 5.71A1 1 0 0 0 11.41 6H18A3 3 0 0 1 21 9V17A3 3 0 0 1 18 20H6A3 3 0 0 1 3 17V7A3 3 0 0 1 6 4Z"/><path d="M9 13H15"/></g>"#,
);
