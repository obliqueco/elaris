// SPDX-License-Identifier: GPL-3.0-only

//! Elaris branding, build versions, the Passport and open source acknowledgements.

use elaris_ui::tok::{space, type_};
use elaris_ui::{El, Link, LinkPaint, Span, col, el, rich, row, text};

use crate::app::AppState;
use crate::ui::components::widgets;
use crate::ui::internal::PageContext;
use crate::ui::theme::{self, Theme};

use super::entry::Entry;
use super::{row::marked, versions};

const LADYBIRD_URL: &str = "https://ladybird.org";
const LOGO_SIZE: f32 = 48.0;
const BUILD_BADGE_HEIGHT: f32 = 16.0;
const BUILD_BADGE_RIGHT_OVERHANG: f32 = 8.0;
const BUILD_BADGE_BOTTOM_OVERHANG: f32 = 8.0;

const VERSION: Entry = Entry::new(
    "version",
    "Elaris version",
    "See the installed versions of Elaris and the Ladybird web engine.",
)
.keywords(&["build", "release", "engine"]);
const UPDATES: Entry = Entry::new(
    "software-updates",
    "Software updates",
    "Check whether a newer version of Elaris is available.",
)
.keywords(&["upgrade", "automatic", "download"]);
const FEEDBACK: Entry = Entry::new(
    "send-feedback",
    "Feedback",
    "Report a problem or suggest an improvement in a public GitHub issue.",
)
.keywords(&["send feedback", "suggestion", "report a problem"])
.when(crate::app::feedback::available);
const FEEDBACK_BAR: Entry = Entry::new(
    "feedback-button",
    "Show the feedback button in the sidebar",
    "Closing “Send feedback” hides it until you restart Elaris. Turn this off to keep it hidden.",
)
.keywords(&["hide", "dismiss"]);
const PASSPORT: Entry = Entry::new(
    "passport",
    "Your Passport",
    "View your Elaris Passport and stamps.",
);
pub(super) const ENTRIES: &[&Entry] = &[&VERSION, &UPDATES, &FEEDBACK, &FEEDBACK_BAR, &PASSPORT];

pub(super) fn sections(cx: &mut PageContext) -> Vec<El> {
    let updates = crate::ui::updates::section(cx);
    let mut sections = vec![
        marked(cx, VERSION.key(), identity(cx.theme)),
        marked(
            cx,
            UPDATES.key(),
            super::section(UPDATES.title, cx.theme, updates),
        ),
    ];
    let mut rows = Vec::new();
    if (FEEDBACK.visible)(cx.state) {
        let button = elaris_ui_kit::Button::new("Send Feedback…")
            .on_press(crate::app::feedback::open)
            .build(&cx.kit)
            .key("about-feedback");
        let feedback = widgets::setting(cx, FEEDBACK.title, FEEDBACK.description, button);
        rows.push(marked(cx, FEEDBACK.key(), feedback));
    }
    rows.push(super::row::preference(
        cx,
        &FEEDBACK_BAR,
        |s| s.settings.show_feedback_bar,
        AppState::set_show_feedback_bar,
    ));
    sections.push(super::section("Help & feedback", cx.theme, rows));
    let passport = crate::ui::passport::section(cx);
    sections.push(marked(
        cx,
        PASSPORT.key(),
        super::section_content(PASSPORT.title, cx.theme, None, passport),
    ));
    sections.push(acknowledgements(cx.theme));
    sections
}

fn identity(theme: &Theme) -> El {
    let channel = BuildChannel::current();
    let version = text(versions::summary())
        .key("about-version")
        .font(type_::BODY)
        .color(theme.text_muted)
        .wrap()
        .selectable(true);
    let brand = row()
        .key("about-brand")
        .w_full()
        .gap(space::S3)
        .center_y()
        .child(brand_mark(channel, theme))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(theme::PAGE_ROW_COPY_GAP)
                .child(
                    text("Elaris")
                        .font(theme::PAGE_CATEGORY_TITLE)
                        .color(theme.text)
                        .wrap()
                        .role("heading"),
                )
                .child(version),
        );

    super::settings_rows(theme, [brand])
}

fn brand_mark(channel: BuildChannel, theme: &Theme) -> El {
    let label = channel.badge_label();
    let description = label.map_or_else(
        || "Elaris logo".to_owned(),
        |label| format!("Elaris {label} build logo"),
    );
    let mut mark = el()
        .key("about-logo")
        .size(LOGO_SIZE, LOGO_SIZE)
        .center()
        .pixels(crate::platform::app_icon::pixels(
            channel.uses_yellow_logo(),
            theme.dark,
        ))
        .role("img")
        .label(description);
    if let (Some(label), Some((fill, text_color))) = (label, channel.badge_colors(theme)) {
        mark = mark.child(
            row()
                .key("about-build-badge")
                .pin(
                    None,
                    None,
                    Some(-BUILD_BADGE_RIGHT_OVERHANG),
                    Some(-BUILD_BADGE_BOTTOM_OVERHANG),
                )
                .h(BUILD_BADGE_HEIGHT)
                .px(space::S1)
                .center_y()
                .justify_center()
                .radius(theme::PAGE_GROUP_RADIUS)
                .continuous_corners()
                .fill(fill)
                .border(1.0, theme.build_badge_edge)
                .a11y_hidden()
                .child(
                    text(label)
                        .font(elaris_ui::TextStyle::new(9.0, 700.0).lh(11.0))
                        .color(text_color)
                        .single_line(),
                ),
        );
    }
    mark
}

fn acknowledgements(theme: &Theme) -> El {
    let copy = "Elaris is built on Ladybird and other open source software.";
    let start = copy.find("Ladybird").expect("credit contains Ladybird");
    let end = start + "Ladybird".len();
    let credit = rich(
        copy,
        vec![
            Span::new(start, end)
                .color(theme.accent)
                .underline(theme.accent.alpha(0.45)),
        ],
    )
    .font(type_::BODY)
    .color(theme.text_muted)
    .link(
        Link::new(start..end, LADYBIRD_URL)
            .help("Open Ladybird in your default browser")
            .hover(LinkPaint::new().color(theme.accent).underline(theme.accent)),
    )
    .on_link(|_: &mut AppState, url, tx| {
        let _ = tx.open_url(url);
    });

    super::settings_rows(theme, [credit])
}

#[derive(Clone, Copy)]
enum BuildChannel {
    Stable,
    Alpha,
    Dev,
    Canary,
}

impl BuildChannel {
    fn current() -> Self {
        #[cfg(target_os = "macos")]
        if let Some(channel) = crate::platform::macos::dock_tag::channel().and_then(Self::from_name)
        {
            return channel;
        }

        Self::from_name(env!("ELARIS_CHANNEL")).unwrap_or(Self::Stable)
    }

    fn from_name(channel: &str) -> Option<Self> {
        match channel {
            "stable" => Some(Self::Stable),
            "alpha" => Some(Self::Alpha),
            "dev" => Some(Self::Dev),
            "canary" => Some(Self::Canary),
            _ => None,
        }
    }

    fn uses_yellow_logo(self) -> bool {
        matches!(self, Self::Dev | Self::Canary)
    }

    fn badge_label(self) -> Option<&'static str> {
        match self {
            Self::Alpha => Some("ALPHA"),
            Self::Dev => Some("DEV"),
            Self::Stable | Self::Canary => None,
        }
    }

    fn badge_colors(self, theme: &Theme) -> Option<(elaris_ui::Color, elaris_ui::Color)> {
        match self {
            Self::Alpha => Some((theme.build_badge_alpha_fill, theme.build_badge_alpha_text)),
            Self::Dev => Some((theme.build_badge_dev_fill, theme.build_badge_dev_text)),
            Self::Stable | Self::Canary => None,
        }
    }
}
