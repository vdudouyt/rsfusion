# RSFusion
A XUL-like native look and feel reactive UI framework

<img src="https://raw.githubusercontent.com/vdudouyt/rsfusion/master/docs/images/rstorrent.png" width="230">

## Features
* Uses real native widgets for rendering
* Compact, declarative XML-like DSL inspired by XUL
* Angular-like 2-way data binding, following the **MVVC** pattern
* Supports Windows, Linux (through the minimal subset of Qt5), macOS and iOS
* Small binary footprint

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
* Compact stacks keep their natural size on the phone viewport while expanding
  widgets (tables, text areas, splitters, spacers) fill the available space.
* On mobile ports (iOS/Android), a `<Table>` `<Cell>` must contain one leaf or
  native composite control (for example `Text`, `Button`, `ProgressBar`, or
  `SpinBox`). Logical container/splitter subtrees inside a cell are unsupported:
  the shared table layout does not assign rectangles to descendants of a cell
  widget, and the Android host warns and hides such descendants.

The iOS dependency set enables objc2's `disable-encoding-assertions` feature
(see `Cargo.toml`): UIKit resolves some optional `UITextInputTraits` methods
dynamically, so objc2's debug selector encoding check rejects valid sends to
`UITextField`/`UITextView`.
