// SPDX-License-Identifier: GPL-3.0-only

#[derive(Clone, Copy)]
pub(crate) enum Layout {
    Chromium(&'static str, &'static str),
    /// The macOS directory, the Linux one in the home directory, and the newer Linux one in the
    /// XDG config directory for browsers known to use it.
    Firefox(&'static str, &'static str, Option<&'static str>),
    Arc,
    Dia,
    Ardia,
    Safari,
}

pub(super) struct Browser {
    pub layout: Layout,
    pub bundles: &'static [&'static str],
    pub desktop_entries: &'static [&'static str],
}

macro_rules! browsers {
    ($($name:ident => $layout:expr, $bundles:expr, $entries:expr;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Source { $($name,)+ }

        impl Source {
            pub const ALL: [Self; [$(stringify!($name)),+].len()] = [$(Self::$name,)+];

            pub const fn label(self) -> &'static str {
                match self { $(Self::$name => stringify!($name),)+ }
            }

            pub(super) fn browser(self) -> Browser {
                match self {
                    $(Self::$name => Browser {
                        layout: $layout,
                        bundles: $bundles,
                        desktop_entries: $entries,
                    },)+
                }
            }
        }
    };
}

browsers! {
    Arc => Layout::Arc,
        &["Arc"], &[];
    Dia => Layout::Dia,
        &["Dia"], &[];
    Ardia => Layout::Ardia,
        &["Ardia"], &[];
    Helium => Layout::Chromium("net.imput.helium", "helium"),
        &["Helium"], &["helium"];
    Chrome => Layout::Chromium("Google/Chrome", "google-chrome"),
        &["Google Chrome"], &["google-chrome"];
    Safari => Layout::Safari,
        &["Safari"], &[];
    Firefox => Layout::Firefox("Firefox", ".mozilla/firefox", Some("mozilla/firefox")),
        &["Firefox"], &["firefox", "org.mozilla.firefox"];
    Brave => Layout::Chromium("BraveSoftware/Brave-Browser", "BraveSoftware/Brave-Browser"),
        &["Brave Browser"], &["brave-browser", "com.brave.Browser"];
    Edge => Layout::Chromium("Microsoft Edge", "microsoft-edge"),
        &["Microsoft Edge"], &["microsoft-edge", "com.microsoft.Edge"];
    Vivaldi => Layout::Chromium("Vivaldi", "vivaldi"),
        &["Vivaldi"], &["vivaldi-stable", "com.vivaldi.Vivaldi"];
    Opera => Layout::Chromium("com.operasoftware.Opera", "opera"),
        &["Opera"], &["opera", "com.opera.Opera"];
    Chromium => Layout::Chromium("Chromium", "chromium"),
        &["Chromium"], &["chromium", "chromium-browser", "org.chromium.Chromium"];
    Zen => Layout::Firefox("zen", ".zen", Some("zen")),
        &["Zen", "Zen Browser"], &["zen", "zen-twilight", "app.zen_browser.zen", "io.github.zen_browser.zen"];
    LibreWolf => Layout::Firefox("librewolf", ".librewolf", Some("librewolf/librewolf")),
        &["LibreWolf"], &["librewolf", "io.gitlab.librewolf-community"];
    Waterfox => Layout::Firefox("Waterfox", ".waterfox", None),
        &["Waterfox"], &["waterfox", "net.waterfox.waterfox"];
    Floorp => Layout::Firefox("Floorp", ".floorp", None),
        &["Floorp"], &["floorp", "one.ablaze.floorp"];
}
