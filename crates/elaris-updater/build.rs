use std::{env, path::PathBuf, process::Command};

fn main() {
    if env::var_os("CARGO_FEATURE_SPARKLE").is_none()
        || env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos")
    {
        return;
    }
    println!("cargo:rerun-if-env-changed=ELARIS_SPARKLE_SDK");
    println!("cargo:rerun-if-changed=native/sparkle.m");
    let sdk = PathBuf::from(env::var_os("ELARIS_SPARKLE_SDK").expect("set ELARIS_SPARKLE_SDK"));
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        _ => panic!("unsupported Sparkle architecture"),
    };
    let object = out.join("sparkle.o");
    let mut compiler = Command::new("xcrun");
    if env::var_os("CARGO_FEATURE_SPARKLE_TEST_FEED").is_some() {
        assert_eq!(
            env::var("PROFILE").as_deref(),
            Ok("debug"),
            "test feeds require a debug build"
        );
        compiler.args(["clang", "-DELARIS_SPARKLE_TEST_FEED=1"]);
        println!("cargo:rustc-link-lib=framework=AppKit");
    } else {
        compiler.arg("clang");
    }
    let status = compiler
        .args([
            "-arch",
            arch,
            "-mmacosx-version-min=14.4",
            "-fobjc-arc",
            "-Werror",
            "-Wall",
            "-F",
        ])
        .arg(&sdk)
        .args(["-c", "native/sparkle.m", "-o"])
        .arg(&object)
        .status()
        .expect("run Apple clang");
    assert!(status.success(), "compile Sparkle bridge");
    let status = Command::new("xcrun")
        .args(["ar", "crs"])
        .arg(out.join("libelaris_sparkle.a"))
        .arg(object)
        .status()
        .expect("archive Sparkle bridge");
    assert!(status.success(), "archive Sparkle bridge");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-search=framework={}", sdk.display());
    println!("cargo:rustc-link-lib=static=elaris_sparkle");
    println!("cargo:rustc-link-lib=framework=Sparkle");
    println!("cargo:rustc-link-lib=framework=Foundation");
}
