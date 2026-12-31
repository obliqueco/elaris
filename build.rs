fn main() {
    println!("cargo::rustc-check-cfg=cfg(elaris_session_probes)");
    println!("cargo:rerun-if-env-changed=ELARIS_SESSION_PROBES");
    let session_probes = std::env::var("ELARIS_SESSION_PROBES").as_deref() == Ok("1");
    // The probe library opens sessions outside the default profile, which no shipped build may do.
    assert!(
        !session_probes || std::env::var("PROFILE").as_deref() == Ok("debug"),
        "ELARIS_SESSION_PROBES requires a debug build"
    );
    if session_probes {
        println!("cargo::rustc-cfg=elaris_session_probes");
        // rusqlite bundles a SQLite into the test binary and Ladybird links its own. Whether the
        // binary exports its copy depends on what the linker sees, so a database could be opened
        // by one SQLite and used by the other, and free memory the other allocated. Export all of
        // the binary's SQLite on every Linux build, so every caller in the process shares one.
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
            println!("cargo::rustc-link-arg=-Wl,--export-dynamic-symbol=sqlite3_*");
        }
    }
    println!("cargo::rustc-check-cfg=cfg(elaris_ui, values(\"linux\", \"macos\", \"other\"))");
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_OS");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_LINUX_UI");
    // Windows shares the Linux layout and controls. Native frame setup still uses target_os.
    // The linux-ui feature previews this layout on macOS.
    let ui = if std::env::var_os("CARGO_FEATURE_LINUX_UI").is_some() {
        "linux"
    } else {
        match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
            Ok("linux" | "windows") => "linux",
            Ok("macos") => "macos",
            _ => "other",
        }
    };
    println!("cargo::rustc-cfg=elaris_ui=\"{ui}\"");
    build_channel();
    linux_update_trust();
    versions();
    println!("cargo:rerun-if-env-changed=ELARIS_SPARKLE_FIXTURE_VERSION");
    println!("cargo:rerun-if-env-changed=ELARIS_LINUX_FIXTURE_VERSION");
    let fixture = std::env::var_os("CARGO_FEATURE_SPARKLE_TEST_FEED").is_some()
        && std::env::var("PROFILE").as_deref() == Ok("debug");
    let linux_fixture = std::env::var_os("CARGO_FEATURE_LINUX_UPDATES_TEST_FEED").is_some();
    assert!(
        !linux_fixture || std::env::var("PROFILE").as_deref() == Ok("debug"),
        "local Linux feeds require a debug build"
    );
    let version = if linux_fixture {
        std::env::var("ELARIS_LINUX_FIXTURE_VERSION")
            .unwrap_or_else(|_| std::env::var("CARGO_PKG_VERSION").expect("package version"))
    } else if fixture {
        std::env::var("ELARIS_SPARKLE_FIXTURE_VERSION")
            .unwrap_or_else(|_| std::env::var("CARGO_PKG_VERSION").expect("package version"))
    } else {
        std::env::var("CARGO_PKG_VERSION").expect("package version")
    };
    println!("cargo:rustc-env=ELARIS_BUILD_VERSION={version}");
    if env_is_sparkle() {
        println!("cargo:rustc-link-arg=-Wl,-rpath,@executable_path/../Frameworks");
    }

    if std::env::var_os("CARGO_FEATURE_LADYBIRD_BRIDGE").is_none() {
        return;
    }

    let library_dir = std::env::var("ELARIS_LADYBIRD_LIB_DIR")
        .expect("ELARIS_LADYBIRD_LIB_DIR is required with ladybird-bridge");
    println!("cargo:rustc-link-search=native={library_dir}");
    println!("cargo:rerun-if-env-changed=ELARIS_LADYBIRD_LIB_DIR");
    if session_probes {
        println!("cargo:rustc-link-search=native={library_dir}/../probes");
    }
    // Windows loads the bridge and its dependencies from PATH.
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        // Match the helpers' code page when Ladybird passes UTF-8 profile paths to the CRT.
        let manifest = "vendor/ladybird/Meta/CMake/utf8-code-page.manifest";
        println!("cargo:rerun-if-changed={manifest}");
        println!("cargo:rustc-link-arg-bin=elaris=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bin=elaris=/MANIFESTINPUT:{manifest}");
    } else {
        if session_probes {
            println!("cargo:rustc-link-arg=-Wl,-rpath,{library_dir}/../probes");
        }
        println!("cargo:rustc-link-arg=-Wl,-rpath,{library_dir}");
    }
}

/// Records which release channel the executable belongs to, for channel-specific branding.
fn build_channel() {
    let channel = std::env::var("ELARIS_CHANNEL")
        .ok()
        .filter(|channel| {
            matches!(
                channel.as_str(),
                "stable" | "alpha" | "beta" | "dev" | "canary"
            )
        })
        .unwrap_or_else(|| {
            let profile = std::env::var("PROFILE").unwrap_or_default();
            let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
            if profile == "debug" {
                "dev".to_owned()
            } else if version.contains("-alpha") {
                "alpha".to_owned()
            } else if version.contains("-beta") || version.starts_with("0.") {
                "beta".to_owned()
            } else {
                "stable".to_owned()
            }
        });
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // The unoptimized gallery exceeds the Windows main thread's default stack.
        if std::env::var("PROFILE").as_deref() == Ok("debug") {
            println!("cargo:rustc-link-arg-bin=elaris=/STACK:8388608");
        }
        let icon = match channel.as_str() {
            "dev" | "canary" => "packaging/windows/honey.ico",
            _ => "packaging/windows/eclipse.ico",
        };
        println!("cargo:rerun-if-changed={icon}");
        winresource::WindowsResource::new()
            .set_icon(icon)
            .compile_for("elaris")
            .expect("embed the Elaris executable icon");
    }
    println!("cargo::rustc-env=ELARIS_CHANNEL={channel}");
    println!("cargo:rerun-if-env-changed=ELARIS_CHANNEL");
}

/// Records the committed Elaris and Ladybird revisions shown at the foot of Settings.
///
/// Ladybird's master has no version number of its own, so Elaris identifies it by the pinned
/// commit and that commit's date. Each value is empty when Git can't tell, such as in a source
/// tarball.
fn versions() {
    let elaris = git(&["rev-parse", "HEAD"]);
    let ladybird = git(&["rev-parse", "HEAD:vendor/ladybird"]);
    let ladybird_date = if ladybird.is_empty() {
        String::new()
    } else {
        git(&[
            "-C",
            "vendor/ladybird",
            "show",
            "-s",
            "--format=%cs",
            &ladybird,
        ])
    };
    let elaris_date = git(&["show", "-s", "--format=%cs", "HEAD"]);
    println!("cargo:rustc-env=ELARIS_COMMIT={elaris}");
    println!("cargo:rustc-env=ELARIS_DATE={elaris_date}");
    println!("cargo:rustc-env=ELARIS_LADYBIRD_COMMIT={ladybird}");
    println!("cargo:rustc-env=ELARIS_LADYBIRD_DATE={ladybird_date}");

    // Re-run when a commit moves HEAD, which is also when the Ladybird pin changes.
    println!("cargo:rerun-if-changed=Cargo.toml");
    for name in ["HEAD", "packed-refs"] {
        let path = std::path::PathBuf::from(git(&["rev-parse", "--git-path", name]));
        if path.is_file() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    let branch = git(&["symbolic-ref", "-q", "HEAD"]);
    if !branch.is_empty() {
        let path = std::path::PathBuf::from(git(&["rev-parse", "--git-path", &branch]));
        if let Some(existing) = path.ancestors().find(|path| path.exists()) {
            println!("cargo:rerun-if-changed={}", existing.display());
        }
    }
}

fn git(args: &[&str]) -> String {
    std::process::Command::new("git")
        .args(args)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|output| output.trim().to_owned())
        .unwrap_or_default()
}

fn env_is_sparkle() -> bool {
    std::env::var_os("CARGO_FEATURE_SPARKLE").is_some()
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
}

fn linux_update_trust() {
    println!("cargo:rustc-check-cfg=cfg(elaris_linux_update_trust)");
    println!("cargo:rerun-if-env-changed=ELARIS_LINUX_TUF_ROOT");
    println!("cargo:rerun-if-env-changed=ELARIS_LINUX_TUF_REPOSITORY");
    let (Some(root), Ok(repository)) = (
        std::env::var_os("ELARIS_LINUX_TUF_ROOT"),
        std::env::var("ELARIS_LINUX_TUF_REPOSITORY"),
    ) else {
        return;
    };
    if std::env::var_os("CARGO_FEATURE_LINUX_UPDATES").is_none()
        || std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux")
    {
        return;
    }
    let root = std::path::PathBuf::from(root)
        .canonicalize()
        .expect("available TUF root");
    assert!(
        (repository.starts_with("https://")
            || (std::env::var_os("CARGO_FEATURE_LINUX_UPDATES_TEST_FEED").is_some()
                && repository.starts_with("http://127.0.0.1:")))
            && repository.ends_with('/')
            && !repository.contains(char::is_whitespace),
        "expected an HTTPS repository directory"
    );
    println!("cargo:rerun-if-changed={}", root.display());
    println!("cargo:rustc-env=ELARIS_LINUX_ROOT_PATH={}", root.display());
    println!("cargo:rustc-env=ELARIS_LINUX_REPOSITORY={repository}");
    println!("cargo:rustc-cfg=elaris_linux_update_trust");
}
