# RSFusion
A XUL-like native look and feel reactive UI framework

<img src="https://raw.githubusercontent.com/vdudouyt/rsfusion/master/docs/images/rstorrent.png" width="230">

## Features
* Uses real native widgets for rendering
* Compact, declarative XML-like DSL inspired by XUL
* Angular-like 2-way data binding, following the **MVVC** pattern
* Supports Windows (Win32), macOS (AppKit), Linux/BSDs (Qt5 or GTK3), Haiku (native BeAPI) and a headless dummy backend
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
| `dummy` | headless | other targets / explicit headless builds |

With no backend feature enabled, the build script picks the default for the
target platform. Enable one explicitly with e.g. `cargo add rsfusion --features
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
