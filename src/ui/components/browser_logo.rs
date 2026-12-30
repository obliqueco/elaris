// SPDX-License-Identifier: GPL-3.0-only

//! Another browser's logo, for importing from it: the installed app's own icon, else a vendored
//! logo (see `assets/browser-logos/README.md`), else a badge with its initial.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use elaris_bookmark_import::Source;
use elaris_ui::{Color, El, Pixels, el, text};

/// Rasterised large enough for the transfer stage on a 2× display.
const RASTER_PX: u32 = 256;

fn svg(source: Source) -> Option<&'static [u8]> {
    macro_rules! logo {
        ($name:literal) => {
            Some(
                include_bytes!(concat!("../../../assets/browser-logos/", $name, ".svg")).as_slice(),
            )
        };
    }
    match source {
        Source::Brave => logo!("brave"),
        Source::Chrome => logo!("chrome"),
        Source::Chromium => logo!("chromium"),
        Source::Edge => logo!("edge"),
        Source::Firefox => logo!("firefox"),
        Source::Opera => logo!("opera"),
        Source::Safari => logo!("safari"),
        Source::Vivaldi => logo!("vivaldi"),
        _ => None,
    }
}

/// The badge colour for a browser without a logo, close to its own brand colour.
fn badge(source: Source) -> Color {
    let hex = match source {
        Source::Arc => "#3139fb",
        Source::Dia => "#1f1f24",
        Source::Ardia => "#7a5cff",
        Source::Helium => "#2f6df6",
        Source::Zen => "#f76f53",
        Source::LibreWolf => "#00acff",
        Source::Waterfox => "#1b6fd1",
        Source::Floorp => "#4b6bfb",
        _ => "#6b7280",
    };
    elaris_ui::color::hex(hex).unwrap_or(Color::BLACK)
}

pub(crate) struct BrowserLogo {
    pub source: Source,
    pixels: OnceLock<Option<Pixels>>,
}

pub(crate) fn preload_installed() -> Arc<[BrowserLogo]> {
    let (logos, paths): (Vec<_>, Vec<_>) = Source::ALL
        .into_iter()
        .filter_map(|source| {
            // Windows Store and portable browsers can have profiles without a discoverable exe.
            let app = source.app();
            let offer = if cfg!(windows) {
                source.is_available()
            } else {
                app.is_some()
            };
            offer.then(|| (BrowserLogo::new(source), app))
        })
        .unzip();
    let logos: Arc<[BrowserLogo]> = logos.into();
    if logos.is_empty() {
        return logos;
    }
    let worker = Arc::clone(&logos);
    if std::thread::Builder::new()
        .name("browser-logos".into())
        .spawn(move || {
            for (logo, path) in worker.iter().zip(paths) {
                logo.load_blocking(path.as_deref());
            }
        })
        .is_err()
    {
        for logo in logos.iter() {
            let _ = logo.pixels.set(None);
        }
    }
    logos
}

impl BrowserLogo {
    pub(crate) fn new(source: Source) -> Self {
        Self {
            source,
            pixels: OnceLock::new(),
        }
    }

    pub(crate) fn ready(&self) -> bool {
        self.pixels.get().is_some()
    }

    /// Icons rasterised off the UI thread, by browser. Reading an app's icon goes through
    /// LaunchServices and takes long enough per app to stall a frame.
    pub(crate) fn load_blocking(&self, path: Option<&Path>) {
        self.pixels.get_or_init(|| {
            let app = path.and_then(|path| elaris_ui::image::app_icon_rgba(path, RASTER_PX).ok());
            app.or_else(|| {
                svg(self.source).and_then(|bytes| elaris_ui::image::svg_rgba(bytes, RASTER_PX).ok())
            })
            .map(|(w, h, rgba)| Pixels::from_rgba(w, h, rgba))
        });
    }

    pub(crate) fn view(&self, size: f32) -> El {
        match self.pixels.get() {
            Some(Some(pixels)) => return el().size(size, size).pixels(pixels).a11y_hidden(),
            // Still loading: hold the space so nothing jumps when it lands.
            None => return el().size(size, size).a11y_hidden(),
            Some(None) => {}
        }
        let source = self.source;
        let initial = source.label().chars().next().unwrap_or('?').to_string();
        el().size(size, size)
            .radius(size * 0.28)
            .fill(badge(source))
            .center()
            .a11y_hidden()
            .child(
                text(initial)
                    .font(elaris_ui::TextStyle::new(size * 0.5, 700.))
                    .color(Color::WHITE),
            )
    }
}
