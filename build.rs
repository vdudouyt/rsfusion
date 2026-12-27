use std::env;
use std::path::PathBuf;
use std::process::Command;

/// Sizes for a build that has no Qt headers to probe. The values are only used
/// when compiling the Rust side; an executable that actually opens a Qt window
/// still has to be linked against a real Qt5 installation.
const DUMMY_QT5_SIZES: &str = r#"// Qt5 sizes not detected; this build cannot link a runnable Qt backend.
pub const SIZEOF_QAPPLICATION: usize = 16;
pub const SIZEOF_QWIDGET: usize = 48;
pub const SIZEOF_QMAINWINDOW: usize = 64;
pub const SIZEOF_QDIALOG: usize = 48;
pub const SIZEOF_QPUSHBUTTON: usize = 48;
pub const SIZEOF_QLABEL: usize = 48;
pub const SIZEOF_QLINEEDIT: usize = 48;
pub const SIZEOF_QPLAINTEXTEDIT: usize = 48;
pub const SIZEOF_QVBOXLAYOUT: usize = 32;
pub const SIZEOF_QHBOXLAYOUT: usize = 32;
pub const SIZEOF_QTABLEWIDGET: usize = 64;
pub const SIZEOF_QTABLEWIDGETITEM: usize = 64;
pub const SIZEOF_QCOMBOBOX: usize = 48;
pub const SIZEOF_QLISTWIDGET: usize = 48;
pub const SIZEOF_QCHECKBOX: usize = 48;
pub const SIZEOF_QFRAME: usize = 48;
pub const SIZEOF_QPROGRESSBAR: usize = 48;
pub const SIZEOF_QSLIDER: usize = 48;
pub const SIZEOF_QSPINBOX: usize = 48;
pub const SIZEOF_QDATEEDIT: usize = 48;
pub const SIZEOF_QTABBAR: usize = 48;
pub const SIZEOF_QIMAGE: usize = 8;
pub const SIZEOF_QPIXMAP: usize = 8;
pub const SIZEOF_QICON: usize = 8;
pub const SIZEOF_QMENU: usize = 48;
pub const SIZEOF_QMENUBAR: usize = 48;
pub const SIZEOF_QTOOLBAR: usize = 48;
pub const SIZEOF_QSYSTEMTRAYICON: usize = 16;
pub const SIZEOF_QSPLITTER: usize = 48;
pub const SIZEOF_QTREEWIDGET: usize = 64;
pub const SIZEOF_QTREEWIDGETITEM: usize = 64;
pub const SIZEOF_QTEXTEDIT: usize = 48;
pub const SIZEOF_QDOUBLESPINBOX: usize = 48;
pub const SIZEOF_QSCROLLBAR: usize = 48;
pub const SIZEOF_QTIMEEDIT: usize = 48;
pub const SIZEOF_QCOLORDIALOG: usize = 48;
pub const SIZEOF_QFONTDIALOG: usize = 48;
pub const SIZEOF_QINPUTDIALOG: usize = 48;
pub const SIZEOF_QPROGRESSDIALOG: usize = 48;
pub const SIZEOF_QSHORTCUT: usize = 16;
pub const SIZEOF_QKEYSEQUENCE: usize = 8;
pub const SIZEOF_QEVENT: usize = 24;
pub const SIZEOF_QSTRING: usize = 8;
pub const SIZEOF_QFONT: usize = 16;
pub const SIZEOF_QFONTMETRICS: usize = 8;
pub const SIZEOF_QCOLOR: usize = 16;
pub const SIZEOF_QBRUSH: usize = 8;
pub const SIZEOF_QPALETTE: usize = 16;
pub const SIZEOF_QVARIANT: usize = 16;
pub const SIZEOF_QPAINTER: usize = 8;
pub const SIZEOF_QPEN: usize = 8;
pub const SIZEOF_QOBJECT: usize = 16;
pub const QT_EVENT_MOUSEBUTTONPRESS: u16 = 2;
pub const QT_EVENT_MOUSEBUTTONRELEASE: u16 = 3;
pub const QT_EVENT_MOUSEMOVE: u16 = 5;
pub const QT_EVENT_ENTER: u16 = 10;
pub const QT_EVENT_RESIZE: u16 = 14;
pub const QT_EVENT_PAINT: u16 = 12;
pub const QT_EVENT_LEAVE: u16 = 11;
pub const QT_EVENT_KEYPRESS: u16 = 6;
pub const QT_EVENT_FOCUSIN: u16 = 8;
pub const QT_EVENT_FOCUSOUT: u16 = 9;
pub const QT_EVENT_WHEEL: u16 = 31;
pub const QT_EVENT_INPUTMETHOD: u16 = 83;
pub const QT_WA_MOUSETRACKING: i32 = 2;
pub const QT_WA_INPUT_METHOD_ENABLED: i32 = 14;
pub const QT_STRONG_FOCUS: i32 = 11;
pub const QT_FOCUS_REASON_MOUSE: i32 = 0;
pub const QT_FOCUS_REASON_OTHER: i32 = 7;
pub const QT_SHORTCUT_CONTEXT_WINDOW: i32 = 1;
pub const QT_IMAGE_FORMAT_RGBA8888: i32 = 17;
pub const QT_MOUSEBUTTON_LEFT: u32 = 1;
pub const OFFSET_QEVENT_T: usize = 16;
pub const OFFSET_QWIDGET_QPAINTDEVICE: usize = 16;
pub const OFFSET_QMOUSEEVENT_LOCALPOS: usize = 32;
pub const OFFSET_QMOUSEEVENT_BUTTON: usize = 80;
"#;

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    println!("cargo:rustc-check-cfg=cfg(rsfusion_winapi)");
    println!("cargo:rustc-check-cfg=cfg(rsfusion_qt5)");
    println!("cargo:rustc-check-cfg=cfg(rsfusion_haiku)");
    println!("cargo:rustc-check-cfg=cfg(rsfusion_gtk3)");
    println!("cargo:rustc-check-cfg=cfg(rsfusion_appkit)");
    println!("cargo:rustc-check-cfg=cfg(rsfusion_android)");
    println!("cargo:rustc-check-cfg=cfg(rsfusion_ios)");
    println!("cargo:rustc-check-cfg=cfg(rsfusion_dummy)");
    println!("cargo:rerun-if-changed=build.rs");
    // Toolchain selection and pkg-config lookup must invalidate the build script
    // when the caller changes them, including per-target CC_<target>/AR_<target>.
    // Every variable read by this script is listed so CI/cross builds with
    // overridden tools or pkg-config search paths rebuild deterministically.
    for var in [
        "PKG_CONFIG",
        "PKG_CONFIG_PATH",
        "PKG_CONFIG_LIBDIR",
        "PKG_CONFIG_SYSROOT_DIR",
        "CC",
        "CXX",
        "AR",
        "LD",
        "WINDRES",
        "CFLAGS",
        "CXXFLAGS",
        "LDFLAGS",
    ] {
        println!("cargo:rerun-if-env-changed={var}");
        if let Ok(target) = env::var("TARGET") {
            println!("cargo:rerun-if-env-changed={var}_{target}");
            println!("cargo:rerun-if-env-changed={var}_{}", target.replace('-', "_"));
        }
    }
    if let Ok(target) = env::var("TARGET") {
        println!("cargo:rerun-if-env-changed=TARGET_{target}");
    }

    let enabled: Vec<&str> = [
        ("winapi", "CARGO_FEATURE_WINAPI"),
        ("qt5", "CARGO_FEATURE_QT5"),
        ("gtk3", "CARGO_FEATURE_GTK3"),
        ("appkit", "CARGO_FEATURE_APPKIT"),
        ("haiku", "CARGO_FEATURE_HAIKU"),
        ("android", "CARGO_FEATURE_ANDROID"),
        ("ios", "CARGO_FEATURE_IOS"),
        ("dummy", "CARGO_FEATURE_DUMMY"),
    ]
    .into_iter()
    .filter(|&(_, var)| env::var_os(var).is_some())
    .map(|(name, _)| name)
    .collect();
    if enabled.len() > 1 {
        panic!(
            "rsfusion backend features are mutually exclusive; enable only one of \
             winapi, qt5, gtk3, appkit, haiku, android, ios, dummy (got: {})",
            enabled.join(", ")
        );
    }
    let explicit = enabled.first().copied();
    let selected = explicit.unwrap_or_else(|| default_backend_for(&target_os));

    match selected {
        "winapi" => {
            println!("cargo:rustc-cfg=rsfusion_winapi");
            write_dummy_qt5_sizes();
            if target_os == "windows" {
                build_win32_manifest();
            }
        }
        "appkit" => {
            println!("cargo:rustc-cfg=rsfusion_appkit");
            write_dummy_qt5_sizes();
        }
        "android" => {
            // No Qt headers on Android; the Rust side only needs the size
            // constants to type-check, and the real backend lives in
            // src/ports/android.
            println!("cargo:rustc-cfg=rsfusion_android");
            write_dummy_qt5_sizes();
            // The Android port logs diagnostics through liblog.
            println!("cargo:rustc-link-lib=log");
        }
        "ios" => {
            // No Qt headers on iOS; the Rust side only needs the size constants
            // to type-check, and the real backend links UIKit through objc2.
            println!("cargo:rustc-cfg=rsfusion_ios");
            write_dummy_qt5_sizes();
        }
        "qt5" => {
            if qt5_available() {
                build_qt5();
            } else if explicit.is_some() {
                panic!(
                    "the qt5 backend feature was requested but Qt5Widgets was not found by pkg-config"
                );
            } else {
                println!(
                    "cargo:warning=Qt5Widgets not found; compiling without a native Linux/BSD \
                     backend. Use `--features gtk3` for GTK3 or install Qt5."
                );
                write_dummy_qt5_sizes();
                println!("cargo:rustc-cfg=rsfusion_dummy");
            }
        }
        "gtk3" => {
            if gtk3_available() {
                build_gtk3();
            } else {
                panic!(
                    "the gtk3 backend feature was requested but gtk+-3.0 was not found by pkg-config"
                );
            }
        }
        "haiku" => {
            build_haiku();
        }
        "dummy" => {
            println!("cargo:rustc-cfg=rsfusion_dummy");
            write_dummy_qt5_sizes();
        }
        _ => unreachable!("known backend feature"),
    }

    if target_os == "windows" {
        // Every windowed example is a GUI-subsystem executable. Tests and
        // benches stay console programs so their output is visible. (This
        // package has no `[[bin]]` targets, so `rustc-link-arg-bins` is not a
        // valid instruction here.)
        println!("cargo:rustc-link-arg-examples=-mwindows");
        println!("cargo:rustc-link-lib=dylib=user32");
        println!("cargo:rustc-link-lib=dylib=gdi32");
        println!("cargo:rustc-link-lib=dylib=kernel32");
        println!("cargo:rustc-link-lib=dylib=comctl32");
        println!("cargo:rustc-link-lib=dylib=comdlg32");
        println!("cargo:rustc-link-lib=dylib=shell32");
        println!("cargo:rustc-link-lib=dylib=ole32");
        println!("cargo:rustc-link-lib=dylib=uxtheme");
        println!("cargo:rustc-link-lib=dylib=msimg32");
        println!("cargo:rerun-if-changed=rsfusion.rc");
        println!("cargo:rerun-if-changed=rsfusion.manifest");
    }
}

/// Default backend when no backend feature was selected.
fn default_backend_for(target_os: &str) -> &'static str {
    match target_os {
        "windows" => "winapi",
        "macos" => "appkit",
        "android" => "android",
        "ios" => "ios",
        "linux" | "freebsd" | "openbsd" | "netbsd" | "dragonfly" => "qt5",
        "haiku" => "haiku",
        _ => "dummy",
    }
}

/// Compile the manifest resource into a static library and tell Cargo to link
/// it into every binary that depends on rsfusion. A marker symbol, called from
/// the backend, keeps the otherwise-unreferenced resource object from being
/// discarded. `windres`, `gcc`, `ld` and `ar` come from the GNU toolchain the
/// `*-pc-windows-gnu` target already needs, so no extra build dependency is
/// required.
fn build_win32_manifest() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let rc = manifest_dir.join("rsfusion.rc");
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_obj = out_dir.join("rsfusion_manifest.o");

    let target = env::var("TARGET").unwrap_or_default();
    let prefix = if target.starts_with("i686") || target.starts_with("i586") {
        "i686-w64-mingw32"
    } else if target.starts_with("aarch64") {
        "aarch64-w64-mingw32"
    } else {
        "x86_64-w64-mingw32"
    };
    let candidates = prefixed_tool_candidates("WINDRES", "windres", prefix, &[]);

    let mut last_error = None;
    let mut built = false;
    for windres in candidates {
        if windres.is_empty() {
            continue;
        }
        let shown = windres.join(" ");
        match Command::new(&windres[0])
            .args(&windres[1..])
            .current_dir(&manifest_dir)
            .arg(&rc)
            .arg("-I")
            .arg(&manifest_dir)
            .arg("-o")
            .arg(&rc_obj)
            .status()
        {
            Ok(status) if status.success() => {
                built = true;
                break;
            }
            Ok(status) => panic!("{shown} failed with {status}"),
            Err(e) => last_error = Some(format!("{shown}: {e}")),
        }
    }
    assert!(
        built,
        "no working windres found ({}); install the MinGW tools or set WINDRES",
        last_error.unwrap_or_default()
    );

    // The resource object has no symbol of its own, so a static library would
    // be skipped as unused. Compile a tiny marker function and merge both into
    // one object: rsfusion calls the marker, which makes the linker pull in the
    // object and, with it, the `.rsrc` section.
    let marker_c = out_dir.join("rsfusion_manifest_marker.c");
    std::fs::write(&marker_c, "void rsfusion_manifest_marker(void) {}\n").unwrap();
    let marker_obj = out_dir.join("rsfusion_manifest_marker.o");
    let combined_obj = out_dir.join("rsfusion_manifest_combined.o");

    let compilers = prefixed_tool_candidates("CC", "gcc", prefix, &[]);
    let mut last_error = None;
    let mut compiled = false;
    for cc in compilers {
        if cc.is_empty() {
            continue;
        }
        let shown = cc.join(" ");
        match Command::new(&cc[0])
            .args(&cc[1..])
            .current_dir(&out_dir)
            .args(["-c", "rsfusion_manifest_marker.c", "-o"])
            .arg(&marker_obj)
            .status()
        {
            Ok(status) if status.success() => {
                compiled = true;
                break;
            }
            Ok(status) => panic!("{shown} failed with {status}"),
            Err(e) => last_error = Some(format!("{shown}: {e}")),
        }
    }
    assert!(
        compiled,
        "no working compiler found ({}); install the MinGW tools or set CC",
        last_error.unwrap_or_default()
    );

    let linkers = prefixed_tool_candidates("LD", "ld", prefix, &[]);
    let mut last_error = None;
    let mut merged = false;
    for ld in linkers {
        if ld.is_empty() {
            continue;
        }
        let shown = ld.join(" ");
        match Command::new(&ld[0])
            .args(&ld[1..])
            .current_dir(&out_dir)
            .args(["-r", "-o"])
            .arg(&combined_obj)
            .arg(&rc_obj)
            .arg(&marker_obj)
            .status()
        {
            Ok(status) if status.success() => {
                merged = true;
                break;
            }
            Ok(status) => panic!("{shown} failed with {status}"),
            Err(e) => last_error = Some(format!("{shown}: {e}")),
        }
    }
    assert!(
        merged,
        "no working linker found ({}); install the MinGW tools or set LD",
        last_error.unwrap_or_default()
    );

    let archivers = prefixed_tool_candidates("AR", "ar", prefix, &["llvm-ar"]);

    // Rebuild the archive from scratch: `ar r` would keep the old resource-only
    // member from an earlier build next to the combined one, embedding the
    // manifest twice.
    let _ = std::fs::remove_file(out_dir.join("librsfusion_manifest.a"));

    let mut last_error = None;
    for archiver in archivers {
        if archiver.is_empty() {
            continue;
        }
        let shown = archiver.join(" ");
        match Command::new(&archiver[0])
            .args(&archiver[1..])
            .current_dir(&out_dir)
            .arg("crs")
            .arg("librsfusion_manifest.a")
            .arg("rsfusion_manifest_combined.o")
            .status()
        {
            Ok(status) if status.success() => {
                println!("cargo:rustc-link-search=native={}", out_dir.display());
                println!("cargo:rustc-link-lib=static=rsfusion_manifest");
                println!("cargo:rerun-if-changed=rsfusion.rc");
                println!("cargo:rerun-if-changed=rsfusion.manifest");
                return;
            }
            Ok(status) => panic!("{shown} failed with {status}"),
            Err(e) => last_error = Some(format!("{shown}: {e}")),
        }
    }
    panic!(
        "no working ar found ({}); install the MinGW tools or set AR",
        last_error.unwrap_or_default()
    );
}

/// Compile the Haiku C++ shim that bridges libbe's C++ API to a raw C ABI.
/// Haiku ships its headers and libbe in the system development tree, so no
/// pkg-config discovery is needed; a wrong-target build fails naturally when
/// the compiler cannot find <Application.h>.
fn build_haiku() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let src = manifest_dir.join("src/ports/haiku/haiku_shim.cpp");
    println!("cargo:rerun-if-changed={}", src.display());
    println!("cargo:rerun-if-changed=src/ports/haiku/haiku_shim.h");
    println!("cargo:rerun-if-changed=src/ports/haiku");

    let obj = out_dir.join("rsfusion_haiku_shim.o");
    let compilers = tool_candidates("CXX", "g++");
    let compiled = run_tool(&compilers, "Haiku shim compilation", |cmd| {
        cmd.args(["-std=c++17", "-fPIC", "-O2", "-c"])
            .arg(&src)
            .arg("-o")
            .arg(&obj);
        if let Some(flags) = env_override("CXXFLAGS") {
            for flag in split_tool(&flags) {
                cmd.arg(flag);
            }
        }
    });
    assert!(
        compiled,
        "no working C++ compiler found for Haiku backend (install g++ or set CXX)"
    );

    let lib = out_dir.join("librsfusion_haiku_shim.a");
    let _ = std::fs::remove_file(&lib);
    let archivers = tool_candidates("AR", "ar");
    let archived = run_tool(&archivers, "Haiku shim archiving", |cmd| {
        cmd.args(["crs"]).arg(&lib).arg(&obj);
    });
    assert!(
        archived,
        "no working archiver found for Haiku backend (install ar or set AR)"
    );

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=rsfusion_haiku_shim");
    println!("cargo:rustc-link-lib=dylib=be");
    println!("cargo:rustc-link-lib=dylib=translation");
    println!("cargo:rustc-link-lib=dylib=tracker");
    println!("cargo:rustc-link-lib=dylib=stdc++");
    println!("cargo:rustc-cfg=rsfusion_haiku");
}

fn build_gtk3() {
    build_gtk3_helpers();
    link_gtk3();
    println!("cargo:rustc-cfg=rsfusion_gtk3");
}

fn build_qt5() {
    build_qt5_sizes();
    build_qt_helpers();
    link_qt5();
    println!("cargo:rustc-cfg=rsfusion_qt5");
}

/// Split a command line / flag list the way a POSIX shell would for the
/// simple quoting and backslash escaping pkg-config emits. This keeps paths
/// with spaces intact (`-I"/tmp/my sdk/include"`).
fn split_tool(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut has_token = false;
    for ch in value.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            has_token = true;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            escaped = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                cur.push(ch);
            }
            has_token = true;
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
            has_token = true;
        } else if ch.is_whitespace() {
            if has_token {
                out.push(std::mem::take(&mut cur));
                has_token = false;
            }
        } else {
            cur.push(ch);
            has_token = true;
        }
    }
    if escaped {
        cur.push('\\');
    }
    if has_token {
        out.push(cur);
    }
    out
}

/// The pkg-config program prefix, allowing `PKG_CONFIG="ccache pkg-config"`
/// or a wrapper script with arguments.
fn pkg_config_cmd(args: &[&str]) -> Option<Command> {
    let raw = env_override("PKG_CONFIG").unwrap_or_else(|| "pkg-config".to_string());
    let mut parts = split_tool(&raw);
    if parts.is_empty() {
        parts.push("pkg-config".to_string());
    }
    let mut cmd = Command::new(&parts[0]);
    cmd.args(&parts[1..]);
    cmd.args(args);
    Some(cmd)
}

/// Run pkg-config, returning stdout only when it exited successfully.
fn pkg_config(args: &[&str]) -> Option<String> {
    let mut cmd = pkg_config_cmd(args)?;
    match cmd.output() {
        Ok(output) if output.status.success() => {
            Some(String::from_utf8_lossy(&output.stdout).into_owned())
        }
        _ => None,
    }
}

fn pkg_config_exists(pkg: &str) -> bool {
    pkg_config_cmd(&["--exists", pkg])
        .and_then(|mut cmd| cmd.status().ok())
        .map(|status| status.success())
        .unwrap_or(false)
}

fn gtk3_available() -> bool {
    pkg_config_exists("gtk+-3.0")
}

fn link_gtk3() {
    let libs = pkg_config(&["--libs", "gtk+-3.0"])
        .expect("pkg-config --libs gtk+-3.0 failed for GTK3 backend");
    for token in split_tool(&libs) {
        if let Some(lib) = token.strip_prefix("-l") {
            // Emit link-lib rather than link-arg so the flags propagate into
            // downstream binaries/tests/examples that depend on rsfusion.
            println!("cargo:rustc-link-lib=dylib={}", lib);
        } else if let Some(dir) = token.strip_prefix("-L") {
            println!("cargo:rustc-link-search=native={}", dir);
        } else if token == "-pthread" {
            // Keep the link line thread-safe when pkg-config asks for it.
        }
        // Other flags from pkg-config (e.g. -Wl,...) are not portable
        // rustc-link-arg values; rustc's standard Linux link line and the
        // dynamic GTK libraries already carry their own dependencies.
    }
}


/// Environment override keys for a tool, most specific first: the
/// target-specific Cargo spellings (`VAR_<target>` / `VAR_<target_underscored>`)
/// take precedence over the host/global `VAR`, which is what Cargo expects for
/// cross builds.
fn override_keys(env_name: &str) -> Vec<String> {
    let target = env::var("TARGET").unwrap_or_default();
    let mut keys = Vec::new();
    if !target.is_empty() {
        keys.push(format!("{env_name}_{target}"));
        keys.push(format!("{env_name}_{}", target.replace('-', "_")));
    }
    keys.push(env_name.to_string());
    keys
}

/// Environment override for a tool or pkg-config wrapper.
fn env_override(env_name: &str) -> Option<String> {
    for key in override_keys(env_name) {
        if let Ok(value) = env::var(&key) {
            let value = value.trim().to_string();
            if !value.is_empty() {
                return Some(value);
            }
        }
    }
    None
}

/// Resolve a tool command: target-specific environment override, host
/// environment override, target-prefixed executable, then the unprefixed
/// default. Each candidate is returned as program + argv so `CC="ccache gcc"`
/// or a quoted path works too.
fn tool_candidates(env_name: &str, default_name: &str) -> Vec<Vec<String>> {
    let target = env::var("TARGET").unwrap_or_default();
    let mut out = Vec::new();
    for key in override_keys(env_name) {
        if let Ok(value) = env::var(&key) {
            let value = value.trim();
            if !value.is_empty() {
                out.push(split_tool(value));
            }
        }
    }
    if !target.is_empty() {
        out.push(vec![format!("{target}-{default_name}")]);
    }
    out.push(vec![default_name.to_string()]);
    out
}

/// Tool candidates for the Windows GNU toolchain: target/global env overrides
/// (parsed with shell-style splitting like `CC="ccache gcc"`), then the MinGW
/// prefixed executable, then the unprefixed name and any explicit fallbacks.
fn prefixed_tool_candidates(
    env_name: &str,
    default_name: &str,
    prefix: &str,
    extras: &[&str],
) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for key in override_keys(env_name) {
        if let Ok(value) = env::var(&key) {
            let value = value.trim();
            if !value.is_empty() {
                let parts = split_tool(value);
                if !parts.is_empty() {
                    out.push(parts);
                }
            }
        }
    }
    out.push(vec![format!("{prefix}-{default_name}")]);
    out.push(vec![default_name.to_string()]);
    for extra in extras {
        out.push(vec![(*extra).to_string()]);
    }
    out
}

/// Run the first candidate command that can be spawned. A candidate that runs
/// and fails is a real build error and panics with its exit status; only a
/// missing executable falls through to the next candidate.
fn run_tool(
    candidates: &[Vec<String>],
    what: &str,
    mut configure: impl FnMut(&mut Command),
) -> bool {
    for candidate in candidates {
        if candidate.is_empty() {
            continue;
        }
        let mut cmd = Command::new(&candidate[0]);
        cmd.args(&candidate[1..]);
        configure(&mut cmd);
        match cmd.status() {
            Ok(status) if status.success() => return true,
            Ok(status) => panic!(
                "{what} failed using {} (status {status})",
                candidate.join(" ")
            ),
            Err(_) => continue,
        }
    }
    false
}

/// Compile the GTK3 C shim: the custom `RsfFixed` exact-placement container,
/// GdkEvent field accessors, Pango/Cairo measurement/drawing helpers, and a
/// few widget-local ABI-sensitive helpers. It is built with gcc using the
/// cflags reported by pkg-config for `gtk+-3.0`.
fn build_gtk3_helpers() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let src = manifest_dir.join("src/ports/gtk3/gtk_helpers.c");
    println!("cargo:rerun-if-changed={}", src.display());
    println!("cargo:rerun-if-changed=src/ports/gtk3");

    let cflags = pkg_config(&["--cflags", "gtk+-3.0"])
        .expect("pkg-config --cflags gtk+-3.0 failed for GTK3 backend");

    let obj = out_dir.join("rsfusion_gtk3_helpers.o");
    let compilers = tool_candidates("CC", "gcc");
    let compiled = run_tool(&compilers, "GTK3 helper compilation", |cmd| {
        cmd.args(["-std=c11", "-fPIC", "-O2", "-c"])
            .arg(&src)
            .arg("-o")
            .arg(&obj);
        for flag in split_tool(&cflags) {
            cmd.arg(flag);
        }
    });
    assert!(
        compiled,
        "no working C compiler found for GTK3 helper (install gcc or set CC)"
    );

    let lib = out_dir.join("librsfusion_gtk3_helpers.a");
    let _ = std::fs::remove_file(&lib);
    let archivers = tool_candidates("AR", "ar");
    let archived = run_tool(&archivers, "GTK3 helper archiving", |cmd| {
        cmd.args(["crs"]).arg(&lib).arg(&obj);
    });
    assert!(
        archived,
        "no working archiver found for GTK3 helper (install ar or set AR)"
    );

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=rsfusion_gtk3_helpers");
}

fn qt5_available() -> bool {
    pkg_config_exists("Qt5Widgets")
}

fn link_qt5() {
    if let Some(libs) = pkg_config(&["--libs", "Qt5Widgets", "Qt5Gui", "Qt5Core"]) {
        for token in split_tool(&libs) {
            if let Some(lib) = token.strip_prefix("-l") {
                println!("cargo:rustc-link-lib=dylib={}", lib);
            } else if let Some(dir) = token.strip_prefix("-L") {
                println!("cargo:rustc-link-search=native={}", dir);
            }
        }
    } else {
        println!("cargo:rustc-link-lib=dylib=Qt5Core");
        println!("cargo:rustc-link-lib=dylib=Qt5Widgets");
        println!("cargo:rustc-link-lib=dylib=Qt5Gui");
    }
    // The C++ helper archive needs the C++ runtime; keep this even when
    // pkg-config only names the Qt libraries.
    println!("cargo:rustc-link-lib=dylib=stdc++");
}

/// Compile the tiny C++ shim that exposes Qt's inline event accessors
/// (`QKeyEvent::key()/text()`, `QInputMethodEvent::commitString()`, mouse and
/// wheel coordinates) to Rust through a plain C ABI. The rest of the Qt port
/// stays on hand-declared mangled symbols; only inline-only accessors live in
/// this helper.
fn build_qt_helpers() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let src = manifest_dir.join("src/ports/qt5/qt_helpers.cpp");
    println!("cargo:rerun-if-changed={}", src.display());

    let cflags = pkg_config(&["--cflags", "Qt5Core", "Qt5Gui", "Qt5Widgets"])
        .expect("pkg-config --cflags for Qt5 failed for Qt5 backend");

    let obj = out_dir.join("rsfusion_qt_helpers.o");
    let compilers = tool_candidates("CXX", "g++");
    let compiled = run_tool(&compilers, "Qt5 event helper compilation", |cmd| {
        cmd.args(["-std=c++11", "-fPIC", "-O2", "-c"])
            .arg(&src)
            .arg("-o")
            .arg(&obj);
        for flag in split_tool(&cflags) {
            cmd.arg(flag);
        }
    });
    assert!(
        compiled,
        "no working C++ compiler found for Qt5 helper (install g++ or set CXX)"
    );

    let lib = out_dir.join("librsfusion_qt5_helpers.a");
    let _ = std::fs::remove_file(&lib);
    let archivers = tool_candidates("AR", "ar");
    let archived = run_tool(&archivers, "Qt5 event helper archiving", |cmd| {
        cmd.args(["crs"]).arg(&lib).arg(&obj);
    });
    assert!(
        archived,
        "no working archiver found for Qt5 helper (install ar or set AR)"
    );

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=rsfusion_qt5_helpers");
}

fn write_dummy_qt5_sizes() {
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    std::fs::write(out_dir.join("qt5_sizes.rs"), DUMMY_QT5_SIZES)
        .expect("Failed to write qt5_sizes.rs");
}

fn build_qt5_sizes() {
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    // Get Qt5 include paths from pkg-config. Check exit status: a non-zero
    // pkg-config must be a clear build error, not an empty flag list.
    let cflags = pkg_config(&["--cflags", "Qt5Core", "Qt5Widgets", "Qt5Gui"])
        .expect("pkg-config --cflags failed for Qt5 (is qtbase5-dev installed?)");
    let libs = pkg_config(&["--libs", "Qt5Core", "Qt5Widgets", "Qt5Gui"])
        .expect("pkg-config --libs failed for Qt5");

    // Write the C++ probe program
    let probe_src = out_dir.join("qt5_probe.cpp");
    std::fs::write(
        &probe_src,
        r#"
#include <QApplication>
#include <QWidget>
#include <QMainWindow>
#include <QDialog>
#include <QPushButton>
#include <QLabel>
#include <QLineEdit>
#include <QPlainTextEdit>
#include <QVBoxLayout>
#include <QHBoxLayout>
#include <QTableWidget>
#include <QTableWidgetItem>
#include <QComboBox>
#include <QListWidget>
#include <QCheckBox>
#include <QFrame>
#include <QProgressBar>
#include <QSlider>
#include <QSpinBox>
#include <QDateEdit>
#include <QTabBar>
#include <QImage>
#include <QPixmap>
#include <QIcon>
#include <QMenu>
#include <QMenuBar>
#include <QToolBar>
#include <QSystemTrayIcon>
#include <QSplitter>
#include <QTreeWidget>
#include <QTreeWidgetItem>
#include <QTextEdit>
#include <QDoubleSpinBox>
#include <QScrollBar>
#include <QTimeEdit>
#include <QColorDialog>
#include <QFontDialog>
#include <QInputDialog>
#include <QProgressDialog>
#include <QShortcut>
#include <QKeySequence>
#include <QEvent>
#include <QString>
#include <QFont>
#include <QFontMetrics>
#include <QColor>
#include <QBrush>
#include <QPalette>
#include <QVariant>
#include <QObject>
#include <QPainter>
#include <QPen>
#include <QMouseEvent>
#include <QPointF>
#include <cstdio>
// Protected-member offsets via derived-class `using` declarations — the ABI
// facts the Rust event-filter trampoline needs, printed from the real headers
// (never hand-assumed).
struct EvProbe : QEvent {
    using QEvent::t;
    EvProbe() : QEvent(QEvent::None) {}
};
struct MouseProbe : QMouseEvent {
    using QMouseEvent::l;
    using QMouseEvent::b;
    MouseProbe()
        : QMouseEvent(QEvent::MouseButtonPress, QPointF(1, 2), Qt::LeftButton,
                      Qt::LeftButton, Qt::NoModifier) {}
};
int main() {
    printf("pub const SIZEOF_QAPPLICATION: usize = %zu;\n", sizeof(QApplication));
    printf("pub const SIZEOF_QWIDGET: usize = %zu;\n", sizeof(QWidget));
    printf("pub const SIZEOF_QMAINWINDOW: usize = %zu;\n", sizeof(QMainWindow));
    printf("pub const SIZEOF_QDIALOG: usize = %zu;\n", sizeof(QDialog));
    printf("pub const SIZEOF_QPUSHBUTTON: usize = %zu;\n", sizeof(QPushButton));
    printf("pub const SIZEOF_QLABEL: usize = %zu;\n", sizeof(QLabel));
    printf("pub const SIZEOF_QLINEEDIT: usize = %zu;\n", sizeof(QLineEdit));
    printf("pub const SIZEOF_QPLAINTEXTEDIT: usize = %zu;\n", sizeof(QPlainTextEdit));
    printf("pub const SIZEOF_QVBOXLAYOUT: usize = %zu;\n", sizeof(QVBoxLayout));
    printf("pub const SIZEOF_QHBOXLAYOUT: usize = %zu;\n", sizeof(QHBoxLayout));
    printf("pub const SIZEOF_QTABLEWIDGET: usize = %zu;\n", sizeof(QTableWidget));
    printf("pub const SIZEOF_QTABLEWIDGETITEM: usize = %zu;\n", sizeof(QTableWidgetItem));
    printf("pub const SIZEOF_QCOMBOBOX: usize = %zu;\n", sizeof(QComboBox));
    printf("pub const SIZEOF_QLISTWIDGET: usize = %zu;\n", sizeof(QListWidget));
    printf("pub const SIZEOF_QCHECKBOX: usize = %zu;\n", sizeof(QCheckBox));
    printf("pub const SIZEOF_QFRAME: usize = %zu;\n", sizeof(QFrame));
    printf("pub const SIZEOF_QPROGRESSBAR: usize = %zu;\n", sizeof(QProgressBar));
    printf("pub const SIZEOF_QSLIDER: usize = %zu;\n", sizeof(QSlider));
    printf("pub const SIZEOF_QSPINBOX: usize = %zu;\n", sizeof(QSpinBox));
    printf("pub const SIZEOF_QDATEEDIT: usize = %zu;\n", sizeof(QDateEdit));
    printf("pub const SIZEOF_QTABBAR: usize = %zu;\n", sizeof(QTabBar));
    printf("pub const SIZEOF_QIMAGE: usize = %zu;\n", sizeof(QImage));
    printf("pub const SIZEOF_QPIXMAP: usize = %zu;\n", sizeof(QPixmap));
    printf("pub const SIZEOF_QICON: usize = %zu;\n", sizeof(QIcon));
    printf("pub const SIZEOF_QMENU: usize = %zu;\n", sizeof(QMenu));
    printf("pub const SIZEOF_QMENUBAR: usize = %zu;\n", sizeof(QMenuBar));
    printf("pub const SIZEOF_QTOOLBAR: usize = %zu;\n", sizeof(QToolBar));
    printf("pub const SIZEOF_QSYSTEMTRAYICON: usize = %zu;\n", sizeof(QSystemTrayIcon));
    printf("pub const SIZEOF_QSPLITTER: usize = %zu;\n", sizeof(QSplitter));
    printf("pub const SIZEOF_QTREEWIDGET: usize = %zu;\n", sizeof(QTreeWidget));
    printf("pub const SIZEOF_QTREEWIDGETITEM: usize = %zu;\n", sizeof(QTreeWidgetItem));
    printf("pub const SIZEOF_QTEXTEDIT: usize = %zu;\n", sizeof(QTextEdit));
    printf("pub const SIZEOF_QDOUBLESPINBOX: usize = %zu;\n", sizeof(QDoubleSpinBox));
    printf("pub const SIZEOF_QSCROLLBAR: usize = %zu;\n", sizeof(QScrollBar));
    printf("pub const SIZEOF_QTIMEEDIT: usize = %zu;\n", sizeof(QTimeEdit));
    printf("pub const SIZEOF_QCOLORDIALOG: usize = %zu;\n", sizeof(QColorDialog));
    printf("pub const SIZEOF_QFONTDIALOG: usize = %zu;\n", sizeof(QFontDialog));
    printf("pub const SIZEOF_QINPUTDIALOG: usize = %zu;\n", sizeof(QInputDialog));
    printf("pub const SIZEOF_QPROGRESSDIALOG: usize = %zu;\n", sizeof(QProgressDialog));
    printf("pub const SIZEOF_QSHORTCUT: usize = %zu;\n", sizeof(QShortcut));
    printf("pub const SIZEOF_QKEYSEQUENCE: usize = %zu;\n", sizeof(QKeySequence));
    printf("pub const SIZEOF_QEVENT: usize = %zu;\n", sizeof(QEvent));
    printf("pub const SIZEOF_QSTRING: usize = %zu;\n", sizeof(QString));
    printf("pub const SIZEOF_QFONT: usize = %zu;\n", sizeof(QFont));
    printf("pub const SIZEOF_QFONTMETRICS: usize = %zu;\n", sizeof(QFontMetrics));
    printf("pub const SIZEOF_QCOLOR: usize = %zu;\n", sizeof(QColor));
    printf("pub const SIZEOF_QBRUSH: usize = %zu;\n", sizeof(QBrush));
    printf("pub const SIZEOF_QPALETTE: usize = %zu;\n", sizeof(QPalette));
    printf("pub const SIZEOF_QVARIANT: usize = %zu;\n", sizeof(QVariant));
    printf("pub const SIZEOF_QPAINTER: usize = %zu;\n", sizeof(QPainter));
    printf("pub const SIZEOF_QPEN: usize = %zu;\n", sizeof(QPen));
    printf("pub const SIZEOF_QOBJECT: usize = %zu;\n", sizeof(QObject));
    printf("pub const OFFSET_QWIDGET_QPAINTDEVICE: usize = %zu;\n",
           (size_t)(reinterpret_cast<char*>(static_cast<QPaintDevice*>(reinterpret_cast<QWidget*>(0x1000))) - reinterpret_cast<char*>(0x1000)));
    // Canvas / event-filter enum values, from the headers (a plausible-but-
    // wrong ordinal compiles and silently no-ops — never guess these).
    printf("pub const QT_EVENT_MOUSEBUTTONPRESS: u16 = %d;\n", (int)QEvent::MouseButtonPress);
    printf("pub const QT_EVENT_MOUSEBUTTONRELEASE: u16 = %d;\n", (int)QEvent::MouseButtonRelease);
    printf("pub const QT_EVENT_MOUSEMOVE: u16 = %d;\n", (int)QEvent::MouseMove);
    printf("pub const QT_EVENT_ENTER: u16 = %d;\n", (int)QEvent::Enter);
    printf("pub const QT_EVENT_RESIZE: u16 = %d;\n", (int)QEvent::Resize);
    printf("pub const QT_EVENT_PAINT: u16 = %d;\n", (int)QEvent::Paint);
    printf("pub const QT_EVENT_LEAVE: u16 = %d;\n", (int)QEvent::Leave);
    printf("pub const QT_EVENT_KEYPRESS: u16 = %d;\n", (int)QEvent::KeyPress);
    printf("pub const QT_EVENT_FOCUSIN: u16 = %d;\n", (int)QEvent::FocusIn);
    printf("pub const QT_EVENT_FOCUSOUT: u16 = %d;\n", (int)QEvent::FocusOut);
    printf("pub const QT_EVENT_WHEEL: u16 = %d;\n", (int)QEvent::Wheel);
    printf("pub const QT_EVENT_INPUTMETHOD: u16 = %d;\n", (int)QEvent::InputMethod);
    printf("pub const QT_WA_MOUSETRACKING: i32 = %d;\n", (int)Qt::WA_MouseTracking);
    printf("pub const QT_WA_INPUT_METHOD_ENABLED: i32 = %d;\n",
           (int)Qt::WA_InputMethodEnabled);
    printf("pub const QT_STRONG_FOCUS: i32 = %d;\n", (int)Qt::StrongFocus);
    printf("pub const QT_FOCUS_REASON_MOUSE: i32 = %d;\n", (int)Qt::MouseFocusReason);
    printf("pub const QT_FOCUS_REASON_OTHER: i32 = %d;\n", (int)Qt::OtherFocusReason);
    printf("pub const QT_SHORTCUT_CONTEXT_WINDOW: i32 = %d;\n", (int)Qt::WindowShortcut);
    printf("pub const QT_IMAGE_FORMAT_RGBA8888: i32 = %d;\n", (int)QImage::Format_RGBA8888);
    printf("pub const QT_MOUSEBUTTON_LEFT: u32 = %u;\n", (unsigned)Qt::LeftButton);
    EvProbe ep;
    printf("pub const OFFSET_QEVENT_T: usize = %zu;\n",
           (size_t)((char*)&ep.t - (char*)&ep));
    MouseProbe mp;
    printf("pub const OFFSET_QMOUSEEVENT_LOCALPOS: usize = %zu;\n",
           (size_t)((char*)&mp.l - (char*)&mp));
    printf("pub const OFFSET_QMOUSEEVENT_BUTTON: usize = %zu;\n",
           (size_t)((char*)&mp.b - (char*)&mp));
    return 0;
}
"#,
    )
    .expect("Failed to write probe source");

    // Compile the probe with the C++ candidate list (honouring CXX and
    // target-prefixed compilers).
    let probe_bin = out_dir.join("qt5_probe");
    let compilers = tool_candidates("CXX", "g++");
    let mut last_err = String::new();
    let mut built = false;
    for compiler in &compilers {
        if compiler.is_empty() {
            continue;
        }
        let mut cmd = Command::new(&compiler[0]);
        cmd.args(&compiler[1..]);
        cmd.arg("-fPIC").arg("-o").arg(&probe_bin).arg(&probe_src);
        for flag in split_tool(&cflags) {
            cmd.arg(flag);
        }
        for flag in split_tool(&libs) {
            cmd.arg(flag);
        }
        match cmd.output() {
            Ok(output) if output.status.success() => {
                built = true;
                break;
            }
            Ok(output) => {
                panic!(
                    "Qt5 probe compilation failed with {}:\n{}",
                    compiler.join(" "),
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            Err(e) => last_err = format!("{}: {e}", compiler.join(" ")),
        }
    }
    assert!(
        built,
        "no working C++ compiler found for Qt5 size probe ({last_err})"
    );

    // Run the probe
    let run_result = Command::new(&probe_bin)
        .output()
        .expect("Failed to run Qt5 size probe");

    if !run_result.status.success() {
        panic!("Qt5 probe execution failed");
    }

    let sizes_rs = String::from_utf8_lossy(&run_result.stdout);

    // Write the sizes to a Rust file
    let sizes_path = out_dir.join("qt5_sizes.rs");
    std::fs::write(&sizes_path, sizes_rs.as_ref()).expect("Failed to write qt5_sizes.rs");

    println!("cargo:rerun-if-changed=build.rs");
}
