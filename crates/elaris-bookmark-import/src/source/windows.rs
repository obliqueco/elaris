// SPDX-License-Identifier: GPL-3.0-only

use std::path::PathBuf;

use super::Source;

fn directory(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

fn local() -> Option<PathBuf> {
    directory("LOCALAPPDATA").or_else(|| Some(directory("USERPROFILE")?.join("AppData/Local")))
}

fn roaming() -> Option<PathBuf> {
    directory("APPDATA").or_else(|| Some(directory("USERPROFILE")?.join("AppData/Roaming")))
}

pub(super) fn chromium_data(source: Source) -> Option<PathBuf> {
    let product = match source {
        Source::Chrome => "Google/Chrome",
        Source::Edge => "Microsoft/Edge",
        Source::Brave => "BraveSoftware/Brave-Browser",
        Source::Vivaldi => "Vivaldi",
        Source::Chromium => "Chromium",
        Source::Helium => "imput/Helium",
        Source::Opera => return Some(roaming()?.join("Opera Software/Opera Stable")),
        Source::Arc => {
            let local = local()?;
            let packaged =
                local.join("Packages/TheBrowserCompany.Arc_ttt1ap7aakyb4/LocalCache/Local/Arc");
            let root = if packaged.join("StorableSidebar.json").is_file()
                || packaged.join("User Data").is_dir()
            {
                packaged
            } else {
                local.join("Arc")
            };
            return Some(root.join("User Data"));
        }
        _ => return None,
    };
    Some(local()?.join(product).join("User Data"))
}

pub(super) fn firefox_roots(source: Source) -> impl Iterator<Item = PathBuf> {
    let standard = roaming().map(|root| {
        let product = match source {
            Source::Firefox => "Mozilla/Firefox",
            Source::Zen => "zen",
            Source::LibreWolf => "librewolf",
            Source::Waterfox => "Waterfox",
            Source::Floorp => "Floorp",
            _ => unreachable!(),
        };
        root.join(product).join("Profiles")
    });
    let store = local().filter(|_| source == Source::Firefox).map(|root| {
        root.join(
            "Packages/Mozilla.Firefox_n80bbvh6b1yt2/LocalCache/Roaming/Mozilla/Firefox/Profiles",
        )
    });
    standard.into_iter().chain(store)
}

pub(super) fn executable(source: Source) -> Option<PathBuf> {
    let path = match source {
        Source::Chrome => "Google/Chrome/Application/chrome.exe",
        Source::Edge => "Microsoft/Edge/Application/msedge.exe",
        Source::Brave => "BraveSoftware/Brave-Browser/Application/brave.exe",
        Source::Vivaldi => "Vivaldi/Application/vivaldi.exe",
        Source::Chromium => "Chromium/Application/chrome.exe",
        Source::Helium => "imput/Helium/Application/chrome.exe",
        Source::Opera => "Opera/opera.exe",
        Source::Firefox => "Mozilla Firefox/firefox.exe",
        Source::Zen => "Zen Browser/zen.exe",
        Source::LibreWolf => "LibreWolf/librewolf.exe",
        Source::Waterfox => "Waterfox/waterfox.exe",
        Source::Floorp => "Ablaze Floorp/floorp.exe",
        _ => return None,
    };
    let local = local();
    [
        directory("ProgramFiles"),
        directory("ProgramFiles(x86)"),
        local.as_ref().map(|p| p.join("Programs")),
        local,
    ]
    .into_iter()
    .flatten()
    .map(|root| root.join(path))
    .find(|p| p.is_file())
}
