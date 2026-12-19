//! Lists the installed font families once per process, off the UI thread, for the font picker.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

static FAMILIES: OnceLock<Vec<String>> = OnceLock::new();
static STARTED: AtomicBool = AtomicBool::new(false);

/// Starts listing the installed families in the background, once, waking every window when done.
pub(crate) fn scan() {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("elaris-fonts".into())
        .spawn(|| {
            let families =
                crate::startup_perf::measure_once("font_family_scan", installed_families);
            let _ = FAMILIES.set(families);
            crate::engine::wake_all_windows();
        });
    if spawned.is_err() {
        STARTED.store(false, Ordering::SeqCst);
    }
}

/// The installed families, once the background scan has finished.
pub(crate) fn installed() -> Option<&'static [String]> {
    FAMILIES.get().map(Vec::as_slice)
}

fn installed_families() -> Vec<String> {
    let mut collection = fontique::Collection::new(fontique::CollectionOptions {
        shared: false,
        system_fonts: true,
    });
    let mut families: Vec<String> = collection
        .family_names()
        .filter(|name| !name.starts_with('.'))
        .map(str::to_owned)
        .collect();
    families.sort_by_key(|name| name.to_lowercase());
    families.dedup();
    families
}
