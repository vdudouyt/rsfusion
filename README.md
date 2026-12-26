# RSFusion
A XUL-like native look and feel reactive UI framework

<img src="https://raw.githubusercontent.com/vdudouyt/rsfusion/master/docs/images/rstorrent.png" width="230">

## Features
* Uses real native widgets for rendering
* Compact, declarative XML-like DSL inspired by XUL
* Angular-like 2-way data binding, following the **MVVC** pattern
* Supports Windows, Linux (GTK3, with a minimal subset of Qt5 as fallback) and macOS
* Small binary footprint

## Linux backend

The Linux port uses native GTK3 by default and falls back to a minimal Qt5
backend when GTK3 is not available. Force a backend with
`RSFUSION_LINUX_BACKEND=gtk3` or `RSFUSION_LINUX_BACKEND=qt5`; an explicitly
requested toolkit that is missing fails the build clearly. See
[`docs/handbook.md`](docs/handbook.md#linux-backend-notes-gtk3-primary-qt5-fallback)
for the GTK3 widget mapping, standard dialogs/progress pumping, theme and
colour resolution, self-drawn input/IME notes, shortcut/menu/toolbar/tray
behaviour, and known limitations (snapshot capture is X11-only and tray icons
are limited on Wayland).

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
