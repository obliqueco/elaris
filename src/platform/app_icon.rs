// SPDX-License-Identifier: GPL-3.0-only

use std::sync::OnceLock;

use elaris_ui::Pixels;

const ECLIPSE: &[u8] =
    include_bytes!("../../packaging/linux/icons/hicolor/256x256/apps/org.elarisbrowser.Elaris.png");
const HONEY: &[u8] = include_bytes!(
    "../../packaging/linux/icons-dev/hicolor/256x256/apps/org.elarisbrowser.Elaris.png"
);
const GRAPHITE: &[u8] = include_bytes!("../../assets/brand-kit/apple/Icon Exports/Graphite.png");

pub(crate) fn development() -> bool {
    matches!(env!("ELARIS_CHANNEL"), "dev" | "canary")
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(crate) fn install() {
    use elaris_ui::AppIcon;

    let icon = if development() {
        AppIcon::Pair {
            light: HONEY.to_vec(),
            dark: GRAPHITE.to_vec(),
        }
    } else {
        AppIcon::Image(ECLIPSE.to_vec())
    };
    if let Err(error) = elaris_ui::set_app_icon_choice(icon) {
        eprintln!("Could not load the Elaris icon: {error}");
    }
}

pub(crate) fn pixels(dev: bool, dark: bool) -> &'static Pixels {
    static RELEASE: OnceLock<Pixels> = OnceLock::new();
    static LIGHT: OnceLock<Pixels> = OnceLock::new();
    static DARK: OnceLock<Pixels> = OnceLock::new();
    let (cache, bytes) = match (dev, dark) {
        (false, _) => (&RELEASE, ECLIPSE),
        (true, false) => (&LIGHT, HONEY),
        (true, true) => (&DARK, GRAPHITE),
    };
    cache.get_or_init(|| {
        let image = elaris_ui::image::png_rgba8(bytes).expect("bundled Elaris icon");
        Pixels::from_rgba(image.width(), image.height(), image.into_raw())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_development_icons_switch_with_appearance() {
        for (dev, dark, expected) in [
            (false, false, ECLIPSE),
            (false, true, ECLIPSE),
            (true, false, HONEY),
            (true, true, GRAPHITE),
        ] {
            let icon = pixels(dev, dark);
            assert_eq!(icon.size(), (256, 256));
            let image = elaris_ui::image::png_rgba8(expected).unwrap();
            assert!(icon.rgba() == image.into_raw());
        }
    }
}
