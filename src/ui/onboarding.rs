// SPDX-License-Identifier: GPL-3.0-only

use super::components::browser_logo;
use super::{components, icons, theme};
use crate::app::{
    AppState,
    onboarding::{Setup, Step, Transfer},
};
use elaris_bookmark_import::Source;
use elaris_core::{address::SearchEngine, settings::SidebarSide};
use elaris_ui::{
    Color, El, Pixels, Tx, col, el, icon, row, text,
    tok::{Family, TextStyle, space},
};

const WHITE: Color = Color::WHITE;
const WIDTH: f32 = 416.;

fn color(code: &str) -> Color {
    elaris_ui::color::hex(code).unwrap_or(WHITE)
}

fn ink() -> Color {
    color("#172044")
}
fn accent() -> Color {
    color("#5154e8")
}
fn label(value: &str, size: f32, weight: f32) -> El {
    let style = TextStyle::new(size, weight)
        .family(Family::Named("Allo Variable"))
        .optical_size(size.min(32.));
    text(value.to_owned()).font(style).color(ink())
}
fn heading(title: &str, size: f32) -> El {
    label(title, size, 670.)
}
fn detail(value: &str) -> El {
    label(value, 14., 470.).color(color("#535d7c"))
}

fn control(name: &str, action: impl Fn(&mut AppState, &mut Tx) + 'static) -> El {
    row()
        .key(format!("setup-{name}"))
        .role("button")
        .label(name)
        .focusable(true)
        .focus_ring(2., 3., accent())
        .cursor(elaris_ui::Cursor::Pointer)
        .center()
        .press_brightness(0.94)
        .press_scale(theme::SETUP_PRESS_SCALE)
        .on_press_tx(move |s: &mut AppState, tx| {
            if s.setup.as_ref().is_none_or(|setup| setup.finishing) {
                return;
            }
            action(s, tx)
        })
}

fn primary(caption: &str, next: Option<Step>) -> El {
    control(caption, move |s, t| s.setup_step(next, t))
        .gap(space::S3)
        .h(if caption.is_empty() { 48. } else { 42. })
        .min_w(if caption.is_empty() { 112. } else { 0. })
        .px(if caption.is_empty() { 24. } else { 21. })
        .radius(if caption.is_empty() { 14. } else { 12. })
        .continuous_corners()
        .fill(ink())
        .hover_fill(color("#333d69"))
        .shadow(4., 10., ink().alpha(0.14))
        .children((!caption.is_empty()).then(|| label(caption, 15., 600.).color(WHITE)))
        .child(icon(&icons::FORWARD, if caption.is_empty() { 25. } else { 17. }).color(WHITE))
}

fn navigation(back: Step, forward: El) -> El {
    row()
        .w(WIDTH)
        .items_center()
        .justify_between()
        .child(
            control("Back", move |s, t| s.setup_step(Some(back), t))
                .size(42., 42.)
                .radius(12.)
                .fill(WHITE.alpha(0.6))
                .hover_fill(WHITE)
                .child(icon(&icons::BACK, 18.).color(ink())),
        )
        .child(forward)
}

fn planet(width: f32) -> El {
    thread_local! {
        static LOGO: Pixels=elaris_ui::image::svg_rgba(include_bytes!("../../assets/brand-kit/logo/logo-cropped.svg"),384)
        .map(|(w,h,bytes)|Pixels::from_rgba(w,h,bytes)).unwrap_or_else(|_|Pixels::new());
    }
    LOGO.with(|image| {
        el().size(width, width * 779. / 1146.)
            .pixels(image)
            .a11y_hidden()
    })
}

fn app_icon(width: f32) -> El {
    thread_local! {
        static ICON: Pixels = elaris_ui::image::png_rgba8(include_bytes!(
            "../../assets/brand-kit/apple/Icon Exports/Icon-iOS-Default-512@1x.png"
        ))
        .map(|image| Pixels::from_rgba(image.width(), image.height(), image.into_raw()))
        .unwrap_or_else(|_| Pixels::new());
    }
    ICON.with(|image| el().size(width, width).pixels(image).a11y_hidden())
}

fn layout_option(state: &AppState, side: SidebarSide, name: &str) -> El {
    let active = state.settings.sidebar_side == side;
    let chosen = theme::accent_color(state.settings.accent_color);
    let rail = col()
        .w(46.)
        .gap(5.)
        .child(
            row().gap(3.).children(
                ["#fc827b", "#ffc764", "#63d5a1"]
                    .map(|dot| el().size(5., 5.).radius(3.).fill(color(dot))),
            ),
        )
        .children([35., 26., 31.].map(|w| {
            row()
                .gap(4.)
                .items_center()
                .child(el().size(6., 6.).radius(2.).fill(chosen.alpha(0.75)))
                .child(el().size(w, 3.).radius(2.).fill(ink().alpha(0.18)))
        }));
    let page = col()
        .size(108., 61.)
        .center()
        .radius(5.)
        .fill(WHITE)
        .gap(6.)
        .child(planet(22.))
        .child(el().size(62., 6.).radius(3.).fill(ink().alpha(0.07)));
    let preview = row()
        .padding(6.)
        .gap(5.)
        .radius(10.)
        .gradient(color("#d6eaff"), color("#dcdafa"))
        .children(if side == SidebarSide::Left {
            [rail, page]
        } else {
            [page, rail]
        });
    let mark = radio_mark(active);
    control(name, move |s, _| s.set_sidebar_side(side))
        .role("radio")
        .checked(active)
        .radius(10.)
        .size(201., 120.)
        .fill(WHITE.alpha(if active { 0.95 } else { 0.56 }))
        .hover_fill(WHITE)
        .border(
            if active { 2. } else { 1. },
            if active { accent() } else { ink().alpha(0.1) },
        )
        .child(col().items_center().gap(9.).child(preview).child(
            row().items_center().gap(6.).child(mark).child(label(
                &format!("{name} sidebar"),
                14.,
                560.,
            )),
        ))
}

fn preferences(state: &AppState) -> El {
    use SearchEngine::*;
    let mut engines = row()
        .role("radiogroup")
        .label("Search engine")
        .padding(4.)
        .radius(13.)
        .fill(ink().alpha(0.065));
    for engine in [Google, DuckDuckGo, Brave, Bing] {
        let selected = state.settings.search_engine == engine;
        let mut item = control(engine.label(&[]), move |s, _| s.set_search_engine(engine))
            .role("radio")
            .checked(selected)
            .size(102., 32.)
            .radius(10.)
            .hover_fill(WHITE.alpha(0.58));
        if selected {
            item = item.fill(WHITE).shadow(1., 4., ink().alpha(0.13));
        }
        engines = engines.child(item.child(label(
            if engine == Brave {
                "Brave"
            } else {
                engine.label(&[])
            },
            13.,
            if selected { 650. } else { 490. },
        )));
    }
    let on = state.settings.content_blocking.enabled;
    let toggle = control("Content blocking", move |s, tx| {
        if !s.reduced_motion() {
            tx.animated();
            tx.motion(theme::SIDEBAR_TOGGLE);
        }
        s.set_content_blocking(!on)
    })
    .role("switch")
    .checked(on)
    .size(40., 24.)
    .radius(12.)
    .fill(if on { accent() } else { ink().alpha(0.22) })
    .hover_brightness(1.08)
    .child(
        el().size(20., 20.)
            .radius(10.)
            .fill(WHITE)
            .offset(if on { 8. } else { -8. }, 0.),
    );
    Page::new()
        .child(
            col()
                .items_center()
                .gap(6.)
                .child(heading("Browse your way", 34.))
                .child(detail("Choose how you search and what gets blocked.")),
        )
        .child(
            col()
                .gap(space::S2)
                .child(label("Search engine", 14., 600.))
                .child(engines),
        )
        .child(
            row()
                .w(WIDTH)
                .items_center()
                .justify_between()
                .child(
                    col()
                        .gap(2.)
                        .child(label("Content blocking", 14., 600.))
                        .child(detail("Block ads and trackers as you browse.")),
                )
                .child(toggle),
        )
        .child(navigation(
            Step::Look,
            primary("Continue", Some(Step::Bookmarks)),
        ))
        .build()
}

fn accent_swatches(state: &AppState) -> El {
    use elaris_core::appearance::AccentColor;
    let mut swatches = row()
        .role("radiogroup")
        .label("Accent colour")
        .gap(space::S3)
        .padding(6.)
        .radius(22.)
        .fill(ink().alpha(0.065));
    for accent in AccentColor::ALL {
        let selected = state.settings.accent_color == accent;
        let swatch = theme::accent_color(accent);
        swatches = swatches.child(
            control(accent.label(), move |s, tx| {
                if !s.reduced_motion() {
                    tx.animated();
                    tx.motion(theme::SIDEBAR_TOGGLE);
                }
                s.set_accent_color(accent)
            })
            .role("radio")
            .checked(selected)
            .size(32., 32.)
            .radius(16.)
            .border(if selected { 2. } else { 0. }, swatch)
            .hover_fill(WHITE.alpha(0.6))
            .child(
                el().size(22., 22.)
                    .radius(11.)
                    .fill(swatch)
                    .scale(if selected { 0.82 } else { 1. }),
            ),
        );
    }
    swatches
}

fn look(state: &AppState) -> El {
    Page::new()
        .child(heading("Make Elaris yours", 34.))
        .child(
            row()
                .role("radiogroup")
                .label("Sidebar placement")
                .gap(14.)
                .child(layout_option(state, SidebarSide::Left, "Left"))
                .child(layout_option(state, SidebarSide::Right, "Right")),
        )
        .child(
            col()
                .items_center()
                .gap(space::S2)
                .child(label("Accent colour", 14., 600.))
                .child(accent_swatches(state)),
        )
        .child(navigation(
            Step::Welcome,
            primary("Continue", Some(Step::Preferences)),
        ))
        .build()
}

fn radio_mark(active: bool) -> El {
    let mark = el()
        .size(15., 15.)
        .center()
        .radius(8.)
        .border(1., ink().alpha(0.2));
    if active {
        mark.fill(accent())
            .child(icon(&icons::CHECK, 11.).color(WHITE))
    } else {
        mark
    }
}

fn default_browser(state: &AppState, setup: &Setup) -> El {
    let body = if state.default_browser == Some(true) {
        col().items_center().gap(space::S3).child(
            row()
                .gap(space::S2)
                .items_center()
                .child(radio_mark(true))
                .child(label("Elaris is already your default browser", 15., 600.)),
        )
    } else {
        let toggle = control("Make Elaris my default browser", |s, _| {
            if let Some(setup) = s.setup.as_mut() {
                setup.make_default = !setup.make_default;
            }
        })
        .role("switch")
        .checked(setup.make_default)
        .size(WIDTH, 64.)
        .radius(16.)
        .fill(WHITE.alpha(0.72))
        .hover_fill(WHITE)
        .border(1., ink().alpha(0.1))
        .justify_between()
        .px(18.)
        .child(label("Make Elaris my default browser", 15., 600.))
        .child(
            el().size(46., 26.)
                .radius(13.)
                .fill(if setup.make_default {
                    accent()
                } else {
                    ink().alpha(0.16)
                })
                .child(
                    el().size(20., 20.)
                        .radius(10.)
                        .fill(WHITE)
                        .offset(if setup.make_default { 23. } else { 3. }, 3.),
                ),
        );
        let mut cards = col().items_center().gap(space::S3).child(toggle);
        if let Some(error) = &state.default_browser_error {
            cards = cards.child(
                detail(error)
                    .align(elaris_ui::Align::Center)
                    .w(WIDTH)
                    .wrap(),
            );
        }
        cards
    };
    Page::new()
        .child(
            col()
                .items_center()
                .gap(6.)
                .child(heading("One final thing", 34.))
                .child(detail("Make Elaris your default browser?")),
        )
        .child(body)
        .child(navigation(Step::Bookmarks, primary("Start browsing", None)))
        .build()
}

fn logo_id(source: Source) -> String {
    format!("setup-logo-{}", source.label())
}

/// One browser to import from: its logo over its name.
fn source_tile(source: Source) -> El {
    control(source.label(), move |s, tx| s.setup_import(source, tx))
        .label(format!("Import from {}", source.label()))
        .size(theme::SETUP_TILE_WIDTH, theme::SETUP_TILE_HEIGHT)
        .radius(16.)
        .fill(WHITE.alpha(0.62))
        .hover_fill(WHITE)
        .child(
            col()
                .items_center()
                .gap(space::S2)
                .child(
                    browser_logo::view(source, theme::SETUP_TILE_LOGO)
                        .key(logo_id(source))
                        .matched(logo_id(source)),
                )
                .child(label(source.label(), 13., 560.)),
        )
}

/// The browsers installed here, looked for once.
fn installed_sources() -> Vec<Source> {
    thread_local! {
        static INSTALLED: Vec<Source> =
            Source::ALL.into_iter().filter(|s| s.app().is_some()).collect();
    }
    INSTALLED.with(Clone::clone)
}

fn source_grid(state: &AppState) -> El {
    let import = &state.bookmark_import;
    let sources = installed_sources();
    let mut list = col().gap(space::S2).items_center();
    if sources.is_empty() {
        list = list.child(detail("No other browsers found."));
    }
    let mut tile = 0;
    for group in sources.chunks(theme::SETUP_TILE_COLUMNS) {
        list = list.child(
            row()
                .gap(space::S2)
                .children(group.iter().copied().map(|source| {
                    // Tiles settle in one after another, behind the section's own entrance.
                    let Stage { progress, .. } = STAGE.with(std::cell::Cell::get);
                    let start = 0.2 + 0.035 * tile as f32;
                    tile += 1;
                    let t = ease_out(span(progress, start, start + 0.5));
                    source_tile(source).opacity(t).scale(0.96 + 0.04 * t)
                })),
        );
    }
    list = list.child(
        control("Choose file…", |state: &mut AppState, tx: &mut Tx| {
            state.import_bookmarks_from_file(tx, false);
        })
        .h(34.)
        .gap(space::S2)
        .child(icon(&icons::FOLDER, 16.).color(accent()))
        .child(label("Choose a bookmarks file…", 14., 560.).color(accent())),
    );
    if let Some(status) = &import.status {
        list = list.child(
            detail(&status.message)
                .align(elaris_ui::Align::Center)
                .w(WIDTH)
                .wrap(),
        );
    }
    list
}

/// The chosen browser's logo on the left hands a stream of bookmarks to Elaris on the right.
fn transfer_stage(state: &AppState, transfer: &Transfer) -> El {
    let import = &state.bookmark_import;
    let source = transfer.source;
    let e = transfer.elapsed;
    let reduced = state.reduced_motion();
    // Seconds since the outcome showed.
    let after = transfer.landed.map(|at| if reduced { 1e3 } else { e - at });
    let failed = after.is_some() && import.status.as_ref().is_some_and(|s| s.failed);
    let arrived = after.filter(|_| !failed);
    let complete = arrived.is_some();
    let gap = theme::SETUP_TRANSFER_GAP;

    // The source bobs as it sends, settles once done, and shakes off a failed read.
    let mut logo_dx = 0.;
    let mut logo_dy = if after.is_none() && !reduced {
        (e * 3.2).sin() * 3.
    } else {
        0.
    };
    if let (true, Some(t)) = (failed, after) {
        let k = (1. - t / 0.5).max(0.);
        logo_dx = (t * 42.).sin() * 7. * k;
        logo_dy = 0.;
    }
    let sender = if complete {
        el().size(0., 0.)
    } else {
        browser_logo::view(source, theme::SETUP_TRANSFER_LOGO)
            .key(logo_id(source))
            .matched(logo_id(source))
            .offset(logo_dx, logo_dy)
    };

    // Bookmarks travel along an arc: a ribbon of dots that thins out once the read has ended.
    let stream_out = after.map_or(0., |t| ease_out(span(t, 0., 0.35)));
    let mut path = el().size(if complete { 0. } else { gap }, theme::SETUP_TRANSFER_LOGO);
    if !reduced {
        for i in 0..theme::SETUP_TRANSFER_DOTS {
            let phase = (e * 0.62 + i as f32 / theme::SETUP_TRANSFER_DOTS as f32).fract();
            let x = phase * gap;
            let lift = (phase * std::f32::consts::PI).sin();
            let size = 4. + 3. * lift;
            path = path.child(
                el().absolute(
                    x - size / 2.,
                    theme::SETUP_TRANSFER_LOGO / 2. - size / 2. - 22. * lift,
                )
                .size(size, size)
                .radius(size / 2.)
                .fill(accent())
                .opacity(lift * (1. - stream_out)),
            );
        }
    }

    // Elaris swells as the last bookmarks land, with a ring rippling out of it.
    let pulse = arrived.map_or(0., |t| (std::f32::consts::PI * span(t, 0., 0.5)).sin());
    let ring = arrived.map_or(0., |t| ease_out(span(t, 0., 0.9)));
    let size = theme::SETUP_TRANSFER_LOGO;
    let receiver = el()
        .size(size * 1.3, size)
        .center()
        .child(
            el().absolute(0., 0.).size(size * 1.3, size).center().child(
                el().size(size, size)
                    .radius(size / 2.)
                    .border(2., accent().alpha(0.6 * (1. - ring)))
                    .scale(0.9 + 0.6 * ring)
                    .opacity(if arrived.is_some() { 1. } else { 0. }),
            ),
        )
        .child(app_icon(size).scale(1. + 0.1 * pulse))
        .child(if complete {
            el().absolute(size * 0.98, size * 0.03)
                .size(24., 24.)
                .radius(12.)
                .fill(accent())
                .center()
                .child(icon(&icons::CHECK, 14.).color(WHITE))
        } else {
            el()
        });

    let caption = match (after, &import.status) {
        (Some(_), Some(status)) if !complete => status.message.clone(),
        _ => format!("Importing {}…", source.label()),
    };
    let mut info = if complete {
        col()
            .items_center()
            .gap(4.)
            .w(WIDTH)
            .child(heading("Ready to browse", 22.))
            .child(
                detail("Your browsing is ready in Elaris.")
                    .align(elaris_ui::Align::Center)
                    .w(WIDTH)
                    .wrap(),
            )
    } else {
        col().items_center().gap(space::S2).w(WIDTH).child(
            detail(&caption)
                .align(elaris_ui::Align::Center)
                .w(WIDTH)
                .wrap(),
        )
    };
    if failed && import.status.as_ref().is_some_and(|s| s.needs_disk_access) {
        info = info.child(
            control("Open Full Disk Access", |s, _| {
                s.open_disk_access_settings()
            })
            .child(label("Open Full Disk Access", 14., 600.).color(accent())),
        );
    }
    if after.is_some() && !complete {
        info = info.child(
            control(
                "Import from another browser",
                AppState::setup_import_another,
            )
            .h(30.)
            .child(label("Import from another browser", 14., 560.).color(accent())),
        );
    }
    col()
        .items_center()
        .gap(space::S6)
        .child(
            row()
                .items_center()
                .child(sender)
                .child(path)
                .child(receiver),
        )
        .child(info)
}

fn bookmarks(state: &AppState, setup: &Setup) -> El {
    let completed = setup.transfer.as_ref().is_some_and(|transfer| {
        transfer.landed.is_some()
            && !state
                .bookmark_import
                .status
                .as_ref()
                .is_some_and(|status| status.failed)
    });
    let body = match &setup.transfer {
        Some(transfer) => transfer_stage(state, transfer),
        None => {
            let include_history = control("Include browsing history", |state, _| {
                if let Some(setup) = state.setup.as_mut() {
                    setup.include_history = !setup.include_history;
                }
            })
            .role("switch")
            .checked(setup.include_history)
            .h(34.)
            .gap(space::S2)
            .child(radio_mark(setup.include_history))
            .child(label("Include browsing history", 14., 560.));
            col()
                .items_center()
                .gap(space::S2)
                .child(include_history)
                .child(source_grid(state))
        }
    };
    Page::new()
        .child(
            col()
                .items_center()
                .gap(6.)
                .child(heading(
                    if completed {
                        "You're ready"
                    } else {
                        "Bring it with you"
                    },
                    34.,
                ))
                .child(detail(if completed {
                    "Elaris is set up."
                } else {
                    "Import bookmarks from another browser."
                })),
        )
        .child(body)
        .child(navigation(
            Step::Preferences,
            primary("Continue", Some(Step::DefaultBrowser)),
        ))
        .build()
}

fn layer() -> El {
    el().pin(Some(0.), Some(0.), Some(0.), Some(0.))
}
fn sky(welcome: bool, scale: f32) -> El {
    let mut root = col()
        .w_full()
        .h_full()
        .center()
        .gradient(color("#e9edf7"), color("#f8f6f2"));
    for (center, radii, hex) in [
        ([0.02, 0.92], [520., 430.], "#a9c7ef"),
        ([0.98, 0.90], [500., 390.], "#c8b9ef"),
        ([0.52, 0.28], [430., 300.], "#ffffff"),
        ([0.16, 0.10], [270., 240.], "#f5cfd0"),
    ] {
        let c = color(hex);
        root = root.child(layer().radial_gradient(center, radii, [(0., c), (1., c.alpha(0.))]));
    }
    if !welcome {
        root = root.child(layer().fill(WHITE.alpha(0.62)));
    }
    root.child(components::grain::layer(true, 16, scale))
        .child(el().absolute(0., 0.).w_full().h(42.).window_drag())
}

pub(super) fn view(state: &AppState, setup: &Setup, scale: f32, window: [f32; 2]) -> El {
    let mut root = sky(setup.step == Step::Welcome, scale);
    let mut p = setup.progress;
    if setup.intro() {
        let rise = (1. - (p / 0.48).min(1.)).powi(3);
        let exit = ((p - 0.44) / 0.22).clamp(0., 1.);
        root = root.child(
            layer().center().child(
                planet(124.)
                    .offset(0., 42. * rise - 26. * exit * exit)
                    .opacity((1. - rise) * (1. - exit)),
            ),
        );
        p = ((p - 0.64) / 0.36).clamp(0., 1.);
    }
    STAGE.with(|stage| {
        stage.set(Stage {
            progress: if setup.finishing { 1. } else { p },
            direction: if setup.back { -1. } else { 1. },
        })
    });
    let body = match setup.step {
        Step::Welcome => col()
            .items_center()
            .gap(28.)
            // Waits for the logo to rise and clear before it enters.
            .child(enter(heading("Welcome to Elaris", 52.), 0))
            .child(enter(primary("", Some(Step::Look)), 1)),
        Step::Look => look(state),
        Step::Preferences => preferences(state),
        Step::DefaultBrowser => default_browser(state, setup),
        Step::Bookmarks => bookmarks(state, setup),
    };
    if setup.finishing {
        return curtain(root, body, p, window);
    }
    root = root.key("onboarding");
    root.child(body)
}

/// How far the current step has entered, and from which side, shared by every [`Page`] in the
/// view being built.
#[derive(Clone, Copy)]
struct Stage {
    progress: f32,
    /// 1 when moving forward, -1 when going back.
    direction: f32,
}

thread_local! {
    static STAGE: std::cell::Cell<Stage> = const {
        std::cell::Cell::new(Stage { progress: 1., direction: 1. })
    };
}

/// When each section of a step starts entering, as a share of the step's entrance. Gaps narrow
/// down the page so the cascade reads as one motion.
const STAGGER: [f32; 5] = [0., 0.14, 0.25, 0.33, 0.39];

/// `child` as the `index`th section of the step entering: it fades and slides in from the side
/// the user came from, a little after the section above it.
fn enter(child: El, index: usize) -> El {
    let Stage {
        progress,
        direction,
    } = STAGE.with(std::cell::Cell::get);
    let start = STAGGER[index.min(STAGGER.len() - 1)];
    let t = ease_out(span(progress, start, start + 0.6));
    child
        .opacity(t)
        .offset(direction * theme::SETUP_STEP_SLIDE * (1. - t), 0.)
}

/// A step's page: sections spaced down the setup panel, each sliding in from the side the user
/// came from, a little after the one above it.
struct Page {
    el: El,
    index: usize,
}

impl Page {
    fn new() -> Self {
        Self {
            el: col()
                .items_center()
                .min_h(390.)
                .justify_between()
                .gap(space::S2),
            index: 0,
        }
    }

    fn child(mut self, child: El) -> Self {
        self.el = self.el.child(enter(child, self.index));
        self.index += 1;
        self
    }

    fn build(self) -> El {
        self.el
    }
}

fn span(p: f32, from: f32, to: f32) -> f32 {
    ((p - from) / (to - from)).clamp(0., 1.)
}

/// Quint ease-out: a quick start that settles slowly.
fn ease_out(t: f32) -> f32 {
    1. - (1. - t).powi(5)
}

/// The exit: the controls lift away while the window grows, then the sky shrinks into a card,
/// as a sheet does before it is dismissed, and drops out of the window.
fn curtain(sky: El, body: El, p: f32, window: [f32; 2]) -> El {
    let leave = ease_out(span(p, 0., 0.3));
    let lift = ease_out(span(p, 0.36, 0.64));
    // Ease in, so the card gathers before it falls.
    let drop = span(p, 0.6, 0.97).powi(3);
    let card = sky
        .child(body.scale(1. + 0.08 * leave).opacity(1. - leave))
        .clip_rounded(theme::SETUP_EXIT_RADIUS * lift)
        .shadow(
            theme::SETUP_EXIT_SHADOW_Y * lift,
            theme::SETUP_EXIT_SHADOW_BLUR * lift,
            Color::BLACK.alpha(0.22 * lift),
        )
        .scale(1. - (1. - theme::SETUP_EXIT_SCALE) * lift)
        .offset(0., drop * window[1] * 1.1);
    el().absolute(0., 0.)
        .w(window[0])
        .h(window[1])
        .key("onboarding")
        .instant_changes()
        .hit()
        .child(card)
}
