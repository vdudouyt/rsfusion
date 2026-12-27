# RSFusion
A XUL-like native look and feel reactive UI framework

<img src="https://raw.githubusercontent.com/vdudouyt/rsfusion/master/docs/images/rstorrent.png" width="230">

## Features
* Uses real native widgets for rendering
* Compact, declarative XML-like DSL inspired by XUL
* Angular-like 2-way data binding, following the **MVVC** pattern
* Supports Windows (Win32), macOS (AppKit), Linux/BSDs (Qt5 or GTK3), Haiku (native BeAPI), iOS (UIKit), Android (native framework widgets via a minimal Java host/JNI) and a headless dummy backend
* Small binary footprint

## Backends and feature flags

The rendering backend is selected at compile time with mutually exclusive Cargo
features:

| Feature | Backend | Default for |
|---|---|---|
| `winapi` | Win32 | Windows |
| `qt5` | minimal Qt5 | Linux and BSDs |
| `gtk3` | native GTK3 | optional |
| `appkit` | AppKit | macOS |
| `haiku` | native Haiku (libbe) | Haiku |
| target default | native Android framework widgets | Android |
| target default | UIKit | iOS |
| `dummy` | headless | other targets / explicit headless builds |

With no backend feature enabled, the build script picks the default for the
target platform. Android and iOS use their native ports automatically for
those targets. Enable one explicitly with e.g. `cargo add rsfusion --features
gtk3` or `cargo build --features gtk3`. Explicit features are not restricted by
the build script to a particular target OS.

See [`docs/handbook.md`](docs/handbook.md#backend-selection-and-linux-notes)
for backend selection details, the GTK3 and Haiku widget mappings, standard
dialogs/progress pumping, theme and colour resolution, self-drawn input/IME
notes, shortcut/menu/toolbar/tray behaviour, and known limitations. GTK3
snapshot capture is X11-only and its tray icons are limited on Wayland; on
Haiku, snapshot capture reads the window area from the screen and `TrayIcon`
uses a floating borderless fallback window rather than a Deskbar replicant.

## Getting started
Add rsfusion into your project:
```nohighlight
$ cargo add rsfusion
```
Open ```./views/mainwindow.xml``` and write your first UI specification in rsfusion's declarative UI language:
```xml
<MainWindow>
   <HStack>
       <TextField model="name" placeholder="Enter name"/>
       <Button onclick="#greet">Greet</Button>
   </HStack>
</MainWindow>
```
In ```./src/main.rs```, place a controller that wires up the things:
```rust
use rsfusion::core::{Scalar, View};
use rsfusion::msgbox_info;

#[derive(Default, View)]
#[view(path = "mainwindow.xml")]
struct GreeterView {
    name: Scalar<String>,
}

impl GreeterView {
    fn greet(&mut self) {
        msgbox_info!("Hello, {}!", self.name.get());
    }
}

fn main() {
    rsfusion::runner::run(GreeterView::default());
}
```

## iOS Simulator development

The iOS port uses native UIKit widgets. Build and run it on a Mac with Xcode
and an iOS Simulator runtime installed, plus the Rust simulator target:

```nohighlight
$ rustup target add x86_64-apple-ios
```

Snapshot an example to a PNG and exit:

```nohighlight
$ scripts/ios-run.sh counter /tmp/rsfusion-ios-shots
```

Or build the `.app` and run it interactively in the Simulator:

```nohighlight
$ scripts/ios-run-interactive.sh counter /tmp/rsfusion-ios-apps
```

Both scripts use `IOS_SIM_DEVICE` to select a simulator by UDID or unique name
(otherwise a booted simulator, or the first available iPhone, is used).
`IOS_SIM_APPEARANCE=light|dark` switches the simulator appearance for the run;
`ios-run.sh` restores the previous appearance afterwards. `ios-run.sh` exits
non-zero and prints captured app output when the example crashes or produces no
snapshot.

iOS/mobile differences:

* No app menu bar or system tray (`MenuBar`/`TrayIcon` are not available on iOS).
* Dialogs are presented as UIKit sheets/full-screen controllers; `save_file_dialog`
  returns a path inside the app's sandbox container.
* `Splitter` and `ScrollBar` are custom UIKit views; the splitter uses a pan
  gesture on its dividers and clips pane content to each pane.
* On mobile ports (iOS/Android), a `<Table>` `<Cell>` must contain one leaf or
  native composite control (for example `Text`, `Button`, `ProgressBar`, or
  `SpinBox`). Logical container/splitter subtrees inside a cell are unsupported:
  the shared table layout does not assign rectangles to descendants of a cell
  widget, and the Android host warns and hides such descendants.

The iOS dependency set enables objc2's `disable-encoding-assertions` feature
(see `Cargo.toml`): UIKit resolves some optional `UITextInputTraits` methods
dynamically, so objc2's debug selector encoding check rejects valid sends to
`UITextField`/`UITextView`.

## Android development

The Android port renders native Android framework widgets (`android.widget.*`
and `android.app.*`) through a minimal Java runtime shell and JNI bridge. No
Gradle, AndroidX, or CSS is used.

Architecture:

* The Java shell is exactly three files under
  `android/host/src/dev/rsfusion/android/host/`: `HostActivity.java`
  (Activity, theme/insets lifecycle, fixed native entry points),
  `AndroidHost.java` (UI-thread task trampoline, generic platform listener
  adapters, ready/snapshot/teardown lifecycle), and `NativeCanvasView.java`
  (generic display-list `View` with Canvas decoding, pointer input, and
  shadow-document IME/keyboard handling). There are no per-widget Java classes.
* All widget, dialog, toolbar, shortcut, table/tree, splitter, tab bar,
  scrollbar, group box, self-drawn, and window logic lives in Rust under
  `src/ports/android/`, using class/method/field IDs cached in
  `jni_support.rs`. Rust runs its core on a dedicated thread; every Android
  View operation is marshalled to the Java UI thread through `AndroidHost`
  (`runTask` synchronous, `postTask`/`postDelayedTask` FIFO posted tasks).
  Java input/layout callbacks queue events back to the Rust core without
  blocking the UI thread.
* Self-drawn widgets and table/tree grid surfaces send one compact binary
  display list per repaint as a single `byte[]`; `NativeCanvasView` decodes and
  paints it locally on the Android `Canvas` (no per-primitive JNI calls).
  Geometry updates still touch only changed parts, with measurement and layout
  caching on the Rust side. Grid frames are posted directly to the canvas view
  and acknowledge once the frame traversal completes, so redraws coalesce to
  the latest scroll state; table/tree cell markup parsing and `StaticLayout`s
  are cached, and virtual accessibility nodes are only built and pushed while
  an accessibility service is active (enabling one triggers an immediate
  refresh).

Build requirements:

* JDK 17 (`JAVA_HOME`).
* Android SDK platform 34 (`android.jar`), build-tools 34.0.0, and NDK r27d
  under `ANDROID_HOME` and `ANDROID_NDK_HOME` (`ANDROID_SDK_ROOT` is accepted as
  an SDK-root fallback).
* Rust targets for the emulator/device you build:
  `rustup target add x86_64-linux-android` and/or
  `rustup target add aarch64-linux-android`.

Build a signed debug APK:

```nohighlight
$ scripts/android-build.sh counter [outdir]
```

The output is `<outdir>/<example>.apk` (default outdir: `target/android/`).
Environment overrides:

| Variable | Meaning |
|---|---|
| `RSFUSION_ANDROID_TARGET` | Rust target: `x86_64-linux-android` (default, emulator) or `aarch64-linux-android` (device). |
| `RSFUSION_ANDROID_PROFILE` | Rust profile: `release` (default) or `debug`. |
| `JAVA_HOME` | JDK 17 installation providing `javac` and `keytool`. |
| `ANDROID_HOME` | Android SDK root. |
| `ANDROID_NDK_HOME` | Android NDK r27d installation. |
| `ANDROID_PLATFORM_JAR` | Override for `platforms/android-34/android.jar`. |
| `ANDROID_BUILD_TOOLS` | Override for `build-tools/34.0.0`. |

Snapshot an example to a PNG in an emulator and exit:

```nohighlight
$ scripts/android-run.sh counter [outdir]
```

The snapshot is written to `<outdir>/<example>.png` (default outdir:
`/tmp/opencode/android-shots`). By default the script uses local `adb` and
`emulator` tooling; with `RSFUSION_ANDROID_SSH=user@host` it copies the APK to a
remote Mac whose SDK is under `$HOME/Library/Android/sdk` and uses that Mac's
emulator/adb over non-interactive SSH. `RSFUSION_ANDROID_SSH_PORT` selects a
non-default SSH port.

The emulator uses the AVD selected by `RSFUSION_ANDROID_AVD` (default
`rsfusion_api34`): an already-running emulator is reused, otherwise the script
starts that AVD headlessly and waits for `sys.boot_completed=1`
(`RSFUSION_ANDROID_BOOT_TIMEOUT`, default 240 seconds). Create the AVD once in
Android Studio or with `avdmanager` using an API 34 system image. The app is
launched with `--es rsfusion_snapshot <file>`; it writes the PNG under its
external files directory (or internal files fallback) and exits, and the script
pulls it to the output path. A snapshot timeout (`RSFUSION_ANDROID_SNAPSHOT_TIMEOUT`,
default 40 seconds) prevents hangs. On failure the app is stopped, logcat is
saved to `<outdir>/<example>.log`, useful excerpts are printed, and the script
exits non-zero.

Run the lightweight pure-Java shell test (packing/event-code ABI checks; no
device or emulator needed):

```nohighlight
$ scripts/android-test-java.sh
```

Android/mobile differences:

* There is no app menu bar or system tray (`MenuBar`/`TrayIcon` are documented
  no-ops). `<ToolBar>` is supported as a native `android.widget.Toolbar` for
  main-window chrome at the top or bottom: the content area reflows when the bar
  is installed or removed (including teardown), and the action strip reflows
  into a native overflow menu as the window width changes. There is no runtime
  show/hide path (`hidden="true"` omits the bar at installation), and dialog
  windows do not inherit it.
* Standard dialogs are native Android `AlertDialog`s, and custom `<Dialog>`
  views use native Android `Dialog` windows. Colour and font pickers are custom
  native `AlertDialog`-based pickers (Android has no platform colour/font dialog
  API). `DatePicker`/`TimePicker` widgets are compact fields that open native
  `DatePickerDialog`/`TimePickerDialog` dialogs. Progress updates are
  asynchronous and coalesced on the Java UI thread (about a 16 ms drain
  throttle), so fast loops can skip intermediate values and must yield
  regularly; on slow or software-rendered emulators the 100×10 ms
  `progress_dialog_demo` loop can take several seconds (~7–8 s observed) instead
  of about 1 s.
* `open_file` and `pick_directory` use the Storage Access Framework and
  asynchronously copy the picked document/tree into the app cache, returning a
  stable local `PathBuf` (SAF does not display the supplied title).
  `save_file` mirrors the iOS sandbox deviation: it atomically reserves a unique
  writable empty file in the app's external app-specific Documents directory,
  falling back to the app external files root and then the internal files
  directory, and returns that path for the caller to write.
* On mobile ports (Android/iOS), context menus are flat pickers (Android uses a
  native `AlertDialog` list, iOS a native `UIAlertController` action sheet):
  separators are skipped, checked items get a `✓ ` prefix, and submenu parents
  appear as disabled rows (marked `›`) whose children are not navigable.
* Keyboard shortcuts require a hardware keyboard. `mods="Ctrl"` matches the
  physical Ctrl key, not Meta/Cmd; active IME composition/marked text takes
  precedence over shortcut matching; and `Escape` maps to the Back key. Back
  cancels dialogs or modal dialog windows when no shortcut consumes it.
* `Splitter`, `ScrollBar`, `GroupBox`, and self-drawn/custom widgets are
  custom native Android views managed by Rust. Table and Tree render their
  grid/header surface through the shared `GridCanvas` display list and place
  native cell widgets in clipped host containers above it.
* Snapshot mode skips blocking dialogs, context menus, file pickers, and custom
  modal dialogs so the main view can be captured and the app can exit.
