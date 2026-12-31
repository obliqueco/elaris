//! Normalizes `src/springs.wgsl` line endings.

use std::path::Path;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=src/springs.wgsl");
    let raw = std::fs::read_to_string("src/springs.wgsl")
        .unwrap_or_else(|e| panic!("src/springs.wgsl: {e}"))
        .replace("\r\n", "\n");
    let out = Path::new(&std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR")).join("springs.wgsl");
    std::fs::write(&out, raw).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
}
