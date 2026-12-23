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
    println!("cargo:rustc-check-cfg=cfg(rsfusion_qt5)");

    if target_os == "linux" {
        if qt5_available() {
            build_qt5_sizes();
            build_qt_helpers();
            link_qt5();
            println!("cargo:rustc-cfg=rsfusion_qt5");
        } else {
            println!(
                "cargo:warning=Qt5Widgets not found; compiling with fallback sizes and no Qt5 link flags. \
                 An executable that opens a window still needs Qt5."
            );
            write_dummy_qt5_sizes();
        }
        println!("cargo:rerun-if-changed=build.rs");
    } else if target_os == "ios" {
        // No Qt headers on iOS; the Rust side only needs the size constants to
        // type-check, and the real backend links UIKit through objc2.
        write_dummy_qt5_sizes();
        println!("cargo:rerun-if-changed=build.rs");
    } else if target_os == "android" {
        // No Qt headers on Android; the Rust side only needs the size constants
        // to type-check, and the real backend lives in src/ports/android.
        write_dummy_qt5_sizes();
        // The Android port logs diagnostics through liblog.
        println!("cargo:rustc-link-lib=log");
        println!("cargo:rerun-if-changed=build.rs");
    } else if target_os == "windows" {
        write_dummy_qt5_sizes();
        build_win32_manifest();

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
    let mut candidates = Vec::new();
    if let Ok(explicit) = env::var("WINDRES") {
        candidates.push(explicit);
    }
    candidates.push(format!("{prefix}-windres"));
    // MSYS2 and native GNU toolchains usually expose the unprefixed name.
    candidates.push("windres".to_string());

    let mut last_error = None;
    let mut built = false;
    for windres in candidates {
        match Command::new(&windres)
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
            Ok(status) => panic!("{windres} failed with {status}"),
            Err(e) => last_error = Some(format!("{windres}: {e}")),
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

    let mut compilers = Vec::new();
    if let Ok(explicit) = env::var("CC") {
        compilers.push(explicit);
    }
    compilers.push(format!("{prefix}-gcc"));
    compilers.push("gcc".to_string());
    let mut last_error = None;
    let mut compiled = false;
    for cc in compilers {
        match Command::new(&cc)
            .current_dir(&out_dir)
            .args(["-c", "rsfusion_manifest_marker.c", "-o"])
            .arg(&marker_obj)
            .status()
        {
            Ok(status) if status.success() => {
                compiled = true;
                break;
            }
            Ok(status) => panic!("{cc} failed with {status}"),
            Err(e) => last_error = Some(format!("{cc}: {e}")),
        }
    }
    assert!(
        compiled,
        "no working compiler found ({}); install the MinGW tools or set CC",
        last_error.unwrap_or_default()
    );

    let mut linkers = Vec::new();
    if let Ok(explicit) = env::var("LD") {
        linkers.push(explicit);
    }
    linkers.push(format!("{prefix}-ld"));
    linkers.push("ld".to_string());
    let mut last_error = None;
    let mut merged = false;
    for ld in linkers {
        match Command::new(&ld)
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
            Ok(status) => panic!("{ld} failed with {status}"),
            Err(e) => last_error = Some(format!("{ld}: {e}")),
        }
    }
    assert!(
        merged,
        "no working linker found ({}); install the MinGW tools or set LD",
        last_error.unwrap_or_default()
    );

    let mut archivers = Vec::new();
    if let Ok(explicit) = env::var("AR") {
        archivers.push(explicit);
    }
    archivers.push(format!("{prefix}-ar"));
    archivers.push("ar".to_string());
    archivers.push("llvm-ar".to_string());

    // Rebuild the archive from scratch: `ar r` would keep the old resource-only
    // member from an earlier build next to the combined one, embedding the
    // manifest twice.
    let _ = std::fs::remove_file(out_dir.join("librsfusion_manifest.a"));

    let mut last_error = None;
    for archiver in archivers {
        match Command::new(&archiver)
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
            Ok(status) => panic!("{archiver} failed with {status}"),
            Err(e) => last_error = Some(format!("{archiver}: {e}")),
        }
    }
    panic!(
        "no working ar found ({}); install the MinGW tools or set AR",
        last_error.unwrap_or_default()
    );
}

fn qt5_available() -> bool {
    Command::new("pkg-config")
        .args(["--exists", "Qt5Widgets"])
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn link_qt5() {
    println!("cargo:rustc-link-lib=dylib=Qt5Core");
    println!("cargo:rustc-link-lib=dylib=Qt5Widgets");
    println!("cargo:rustc-link-lib=dylib=Qt5Gui");
    println!("cargo:rustc-link-lib=dylib=stdc++");

    if let Ok(output) = Command::new("pkg-config")
        .args(["--libs-only-L", "Qt5Widgets"])
        .output()
    {
        let paths = String::from_utf8_lossy(&output.stdout);
        for path in paths.split_whitespace() {
            if let Some(dir) = path.strip_prefix("-L") {
                println!("cargo:rustc-link-search=native={}", dir);
            }
        }
    }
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

    let cflags = Command::new("pkg-config")
        .args(["--cflags", "Qt5Core", "Qt5Gui", "Qt5Widgets"])
        .output()
        .expect("Failed to run pkg-config for Qt5 cflags");
    let cflags = String::from_utf8_lossy(&cflags.stdout);

    let obj = out_dir.join("rsfusion_qt_helpers.o");
    let mut cmd = Command::new("g++");
    cmd.args(["-std=c++11", "-fPIC", "-O2", "-c"])
        .arg(&src)
        .arg("-o")
        .arg(&obj);
    for flag in cflags.split_whitespace() {
        cmd.arg(flag);
    }
    let status = cmd.status().expect("Failed to compile Qt5 event helper");
    assert!(status.success(), "Qt5 event helper compilation failed");

    let lib = out_dir.join("librsfusion_qt5_helpers.a");
    let _ = std::fs::remove_file(&lib);
    let status = Command::new("ar")
        .args(["crs"])
        .arg(&lib)
        .arg(&obj)
        .status()
        .expect("Failed to archive Qt5 event helper");
    assert!(status.success(), "Qt5 event helper archiving failed");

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

    // Get Qt5 include paths from pkg-config
    let pkg_output = Command::new("pkg-config")
        .args(["--cflags", "Qt5Core", "Qt5Widgets", "Qt5Gui"])
        .output()
        .expect("Failed to run pkg-config for Qt5. Is qtbase5-dev installed?");

    let cflags = String::from_utf8_lossy(&pkg_output.stdout);

    let pkg_libs_output = Command::new("pkg-config")
        .args(["--libs", "Qt5Core", "Qt5Widgets", "Qt5Gui"])
        .output()
        .expect("Failed to run pkg-config for Qt5 libs");

    let libs = String::from_utf8_lossy(&pkg_libs_output.stdout);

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

    // Compile the probe
    let probe_bin = out_dir.join("qt5_probe");
    let mut cmd = Command::new("g++");
    cmd.arg("-fPIC").arg("-o").arg(&probe_bin).arg(&probe_src);

    for flag in cflags.split_whitespace() {
        cmd.arg(flag);
    }
    for flag in libs.split_whitespace() {
        cmd.arg(flag);
    }

    let compile_result = cmd.output().expect("Failed to compile Qt5 size probe");

    if !compile_result.status.success() {
        panic!(
            "Qt5 probe compilation failed:\n{}",
            String::from_utf8_lossy(&compile_result.stderr)
        );
    }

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
