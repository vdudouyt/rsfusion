# The RSFusion handbook

RSFusion is a **native look-and-feel** reactive GUI framework for Rust.
For defining the views, it puts an emphasis on the compact XUL-inspired XML dialect - so think of it like a statically-typed compiled dialect of XUL with Angular-like data binding capabilities.

When rendering the widgets, it **actually** uses the underlying OS libraries instead of mocking them: [WinAPI](https://crates.io/crates/winapi) on Windows, [AppKit](https://crates.io/crates/objc2-app-kit) on macOS, a minimal subset of Qt5 on Linux (which we consider a **lingua franca** toolkit of the Linux world UIs, alongside GTK), native Android framework widgets through a minimal Java host + JNI harness on Android, and UIKit on iOS.

## Getting started

As RSFusion is relying on Rust's **cargo** infrastructure, adding it into your project is pretty straightforward. Let's start with creating a simple hello world program to test the installation:

```nohighlight
$ cargo new hello-rsfusion && cd hello-rsfusion
$ cargo add rsfusion
```
In the project's root, add ``./views/mainwindow.xml`` file with **TextField** and a **Button** vertically stacked:
```xml
<MainWindow title="Hello, RSFusion!">
   <HStack>
       <TextField placeholder="Enter name"/>
       <Button>Greet</Button>
   </HStack>
</MainWindow>
```

In ``./src/main.rs``, tie mainwindow.xml to an empty (at this moment) struct depicting our app model and call the runner:
```rust,ignore
use rsfusion::core::View;

#[derive(View)]
#[view(path = "mainwindow.xml")]
struct HelloWorldApp {
}

fn main() {
    rsfusion::runner::run(HelloWorldApp { });
}
```

Now, start your first app with ``cargo run``. If everything is right, you should now see your first RSFusion app's main window - all rendered with your target platform native widgets.

## Events

Event handlers are defined by using **event attributes**, usually beginning with `on`. At this moment, the only supported syntax is ``oneventtype="#method_name"``, where method_name is a name of a method associated with our model structure - taking no arguments but ``&mut self``.

As we know how to deal with events now, let's extend our hello world app by adding ``onclick`` event handler to greet button:
```xml
<Button onclick="#say_hello">Greet</Button>
```
In main.rs, define ``fn say_hello()``:
```rust,ignore
use rsfusion::msgbox_info;

impl HelloWorldApp {
   fn say_hello(&mut self) {
       msgbox_info!("Hello, stranger!");
   }
}
```

If you start your example now and click "Greet", you'll see a messagebox with a greeting.

## Data binding

Up to this moment, we have not exposed any way to collect user-supplied data, nor to make any runtime UI changes. The raison d'être of this section is to close that gap.

For both of that purposes, **RSFusion** provides a mechanism that should be familiar to you if you have experience with Angular or any other MVVC framework: the data binding. Key concepts are similar to others - besides of being statically-typed and compile-time checked:

* One-way binding: Changes in the model automatically update the UI
* Two-way binding: Changes in the model update the UI, and changes made through the UI update the model

From Rust side, we provide two helper types to support that: ``Scalar<T>`` and ``Collection<T>``. Basically, these are the sentinels singaling the RSFusion's data binding layer that something has changed.

From XML side, the following data-binding attributes are currently supported:

| Attribute              | Behavior                                                                         |
|------------------------|----------------------------------------------------------------------------------|
| model="field"          | Two-way binding to a Scalar<T> field (TextField, CheckBox, etc.).              |
| selection="field"      | Two-way binding to Scalar<Vec<usize>> selected indexes (ListBox, Table, Tree). |
| if="field"             | Live conditional visibility from a bool field.                                 |
| repeat="item in field" | Rebuilds an element per item in Collection<T> or Scalar<Vec<T>>              |
| {{ field }}            | Live interpolation, e.g. <Text>{{ count }}</Text> or title="{{ name }}".     |

### Interpolation rules (considering the static typing)
**String** data bindings:
* Ropes (e.g. ``myarg="{{ first_name }} {{ last_name }}"``) are supported
* Interpolated variables can have any type as long as it implements ``Display``

**Non-string** data bindings:
* Should look exactly like ``myarg="{{ value }}"``
* Types are matched exactly

Failure to comply with any of this rules results in a compilation error.

### Example

Having that knowledge, let's now tweak our hello world app to greet exactly entered person name. First of all, add a field into ``struct HelloWorldApp`` to store typed person's name:

```rust,ignore
#[derive(View)]
#[view(path = "mainwindow.xml")]
struct HelloWorldApp {
    person_name: Scalar<String>,
}
```

In mainwindow.xml, point RSFusion that it should establish a two-way binding between a TextField and ``person_name`` in the model:

```xml
<TextField model="person_name" placeholder="Enter name"/>
```

Finally, we can extract the typed name in ``fn say_hello()`` now:

```rust,ignore
impl HelloWorldApp {
   fn say_hello(&mut self) {
       msgbox_info!("Hello, {}!", self.person_name.get());
   }
}
```

## External wakers

**RSFusion** follows the message-passing concurrency model that may be familiar to you if you have any experience in developing Google Chrome or XUL apps. For passing messages from an external thread or asynchronous runtime to rsfusion UI thread, first of all define a message handler:
```xml
<MainWindow>
    <mpsc name="messenger" onmessage="#onmessage"/>
</MainWindow>
```
In controller, create ``rsfusion::mpsc::channel`` and put the receiver part into model:

```rust,ignore
struct MyApp {
    messenger: Receiver<MyMessageType>,
}

impl MyApp {
    fn onmessage(&mut self, msg: MyMessageType) {
        // ... any updates you need ...
    }
}

fn main() {
    let (tx, rx) = rsfusion::mpsc::channel::<MyMessageType>();
    let app = MyApp { messenger: rx };
    std::thread::spawn(move || {
        // ... call tx.send(message) when you need ...
    });
    rsfusion::runner::run(app);
}
```
As soon as the messages arrive, ``onmessage`` will be called and any requested UI propagations will be handled afterwards.

* Although **RSFusion** is synchronous by design, don't worry about calling tx.send() from asynchronous runtimes like [tokio](https://crates.io/crates/tokio) as it shouldn't be IO-bound in any way
* For sending messages from UI thread (the opposite operation), use any channel flavor which is convenient for you. It can be std::sync::mpsc, tokio::sync::mpsc, or whatever else.


## Keyboard shortcuts

Declared as non-visual root-level `<Shortcut>` entries:

```xml
<Shortcut key="Q" mods="Ctrl" onpressed="#quit"/>
<Shortcut key="F"             onpressed="#find"/>
<Shortcut key="Escape"        onpressed="#cancel"/>
```

`key` is a character or a named key (`Escape`, `Enter`, `F1`…`F12`, arrows, etc.);
`mods` is optional (`Ctrl`, `Shift`, `Alt`, combinable with `|`).

On Android, shortcuts require a hardware keyboard. `mods="Ctrl"` matches the
physical Ctrl key (toolbar/menu shortcut specs accept `Meta`/`Cmd` as portable
aliases that map to Ctrl, but a physical Meta modifier prevents matching),
active IME composition/marked text takes precedence over shortcut matching, and
`Escape` maps to Android's Back key. Back cancels native/modal dialogs when no
shortcut consumes it.

## Menu bars & tray icons

On desktop ports, a top menu bar uses `<MenuBar>` with nested `<Menu label="…">`:

```xml
<MenuBar>
    <Menu label="File">
        <MenuItem label="Open" onpressed="#open"/>
        <MenuItem label="Quit" onpressed="#quit"/>
    </Menu>
</MenuBar>
```

On Android and iOS there is no native application menu bar or system tray:
`<MenuBar>` and `<TrayIcon>` are accepted as documented no-ops. Use `<ToolBar>`
(supported as native main-window chrome on Android) or in-view controls for
those actions.

A toolbar and a tray icon reuse the same menu-entry vocabulary:

```xml
<ToolBar label="Main" position="top">
    <MenuItem label="Open" onpressed="#open" tooltip="Open a file"/>
    <Separator/>
    <MenuItem label="Toggle" onpressed="#toggle" checked="true"/>
</ToolBar>

<TrayIcon icon="icons/app.png" tooltip="My app">
    <MenuItem label="Show" onpressed="#show"/>
    <Separator/>
    <MenuItem label="Quit" onpressed="#quit"/>
</TrayIcon>
```

A leaf entry names its controller method with `onpressed="#method"`, matching
`<Shortcut>`: the method is nullary, and its name (without the `#`) becomes the
native routing key. A plain `onpressed="name"` is instead passed to one view-wide
fallback, `handle_menu_action(action)`, which is only needed when at least one
such entry exists:

```xml
<Menu label="File">
    <MenuItem label="Open" onpressed="#open"/>
    <MenuItem label="Quit" onpressed="quit"/>
</Menu>
```

```rust,ignore
impl App {
    fn open(&mut self) {
        // ...
    }

    // Only entries with a plain onpressed= reach this.
    fn handle_menu_action(&mut self, action: &str) {
        match action {
            "quit" => rsfusion::runner::request_quit(),
            other => eprintln!("unknown action: {other}"),
        }
    }
}
```

A view whose entries all use `onpressed="#method"` needs no `handle_menu_action` at
all.

---

## Standard dialogs

The toolkit ships ready-made dialogs for common tasks: text and number input,
colour and font pickers, file choosers, message boxes and progress windows.
They are opened by calling a function and use the platform's native dialog
where one exists.

On Android the standard dialogs are native `AlertDialog`-based dialogs; the
colour and font pickers are custom pickers built from native `AlertDialog`
controls, and custom `<Dialog>` views use native Android `Dialog` windows. The
Rust core waits for a result on its own thread while the Java UI thread remains
responsive. In snapshot mode (used by `scripts/android-run.sh`), blocking
dialogs, context menus, and file pickers are skipped and return their default
values (while `msgbox` logs its message) so the main view can be captured.

### `rsfusion::inputdialog::text`

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> custom modal prompt (STATIC + EDIT) | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSAlert + NSTextField / NSSecureTextField | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QInputDialog::getText

`text(title, label, initial, password) -> Option<String>`

Asks for one line of text; `password` masks the input. Returns `None` when
cancelled.

### `rsfusion::inputdialog::int`

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> custom modal prompt (STATIC + EDIT) | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSAlert + NSTextField + NSStepper | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QInputDialog::getInt

`int(title, label, initial, min, max, step) -> Option<i64>`

Asks for an integer in the inclusive `min..=max` range; `step` sets the
increment where the platform supports it. Returns `None` when cancelled.

### `rsfusion::inputdialog::double`

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> custom modal prompt (STATIC + EDIT) | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSAlert + NSTextField + NSStepper | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QInputDialog::getDouble

`double(title, label, initial, min, max, decimals) -> Option<f64>`

Asks for a floating-point value in `min..=max`; `decimals` sets the displayed
precision. Returns `None` when cancelled.

### `rsfusion::inputdialog::item`

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> custom modal prompt (STATIC + COMBOBOX) | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSAlert + NSPopUpButton / NSComboBox | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QInputDialog (combo-box mode)

`item(title, label, items, current, editable) -> Option<usize>`

Chooses one entry from `items`, starting at index `current`; `editable` allows
typing a new value. Returns the chosen index, or `None` when cancelled.

### `rsfusion::colordialog::pick`

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> ChooseColorW | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSAlert + NSColorWell | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QColorDialog::getColor

`pick(initial) -> Option<Color>`

Opens the native colour chooser seeded with `initial`; `show(initial)` is an
alias. `Color::Inherit` has no concrete value and is seeded as black on Qt5 and
AppKit. Returns `None` when cancelled.

On Android this is a custom native `AlertDialog` picker with preset colours,
RGB sliders, a hex value, and a preview; Android has no platform colour-chooser
intent that returns a `Color`.

### `rsfusion::fontdialog::pick`

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> ChooseFontW | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSAlert + NSFontManager controls | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QFontDialog::getFont

`pick(initial) -> Option<Font>`

Opens the native font chooser seeded with `initial`; `show(initial)` is an
alias. The returned [`Font`](crate::types::Font) carries `family`, `point_size`,
`bold`, `italic`, `underline` and `strikeout`. Returns `None` when cancelled.

On Android this is a custom native `AlertDialog` picker with family presets,
point-size field/slider, bold/italic/underline/strikeout toggles, and a live
preview.

### `rsfusion::filedialog::open_file`

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> GetOpenFileNameW | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSOpenPanel | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QFileDialog::getOpenFileName

`open_file(title, filter) -> Option<PathBuf>`

Opens a file chooser. `filter` is the customary Qt-style string with
`;;`-separated groups. Returns the chosen path, or `None` when cancelled.

On Android this uses the Storage Access Framework (`ACTION_OPEN_DOCUMENT`) and
asynchronously copies the picked document into the app cache, returning a
stable local `PathBuf`; SAF does not display the `title` argument.

### `rsfusion::filedialog::save_file`

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> GetSaveFileNameW | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSSavePanel | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QFileDialog::getSaveFileName

`save_file(title, filter) -> Option<PathBuf>`

Opens a save chooser. `filter` uses the same `;;`-separated syntax as
`open_file`. Returns the chosen path, or `None` when cancelled.

On Android, mirroring the iOS sandbox deviation, SAF does not provide a
writable local destination path. The call atomically reserves a unique empty
writable file in this fallback order: the app's external app-specific Documents
directory, the app external files root, then the app internal files directory;
it returns that path, and you write the saved data there after the call
returns.

### `rsfusion::filedialog::pick_directory`

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> SHBrowseForFolderW | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSOpenPanel (directories only) | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QFileDialog::getExistingDirectory

`pick_directory(title) -> Option<PathBuf>`

Opens a directory chooser. Returns the chosen directory, or `None` when
cancelled.

On Android this uses the Storage Access Framework directory picker
(`ACTION_OPEN_DOCUMENT_TREE`) and copies the picked document tree into the app
cache, returning a stable local directory `PathBuf`. SAF does not display
`title`; the copy is bounded and rejects duplicate/cyclic document ids.

### `rsfusion::msgbox::show`

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> MessageBoxW | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSAlert | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QMessageBox (information / warning / critical)

`show(kind, title, msg)`

Displays a message with an OK button. `MsgBoxKind` has the variants `Info`,
`Warning` and `Error`. Convenience macros: `msgbox_info!`, `msgbox_warning!`
and `msgbox_error!`. Returns `()`.

### `rsfusion::msgbox::confirm`

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> MessageBoxW (MB_YESNO) | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSAlert (OK/Cancel) | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QMessageBox::question

`confirm(title, msg) -> bool`

Asks a confirmation question. Returns `true` when the user accepts, otherwise
`false`; `msgbox_confirm!` is the convenience macro.

### `rsfusion::ProgressDialog`

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> custom modeless window + PROGRESS_CLASSW | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSWindow + NSProgressIndicator | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QProgressDialog

`ProgressDialog::open(title, label, min, max, cancelable) -> ProgressDialog`

Opens a modeless progress window. The returned handle updates the bar and
label, polls for cancellation, and closes the dialog; dropping it also closes
the dialog. The operation driving it should yield regularly: the Qt5 and AppKit
implementations pump their native event queues from `set_value`, while Win32
updates the control directly and handles input through the normal message loop.

On Android, `ProgressDialog` is a modeless native `AlertDialog` containing a
native `ProgressBar` and label. When cancelable, Cancel/Back marks it cancelled;
it is also dismissed on host teardown. `set_value`/`set_label` updates are
asynchronous and coalesced on the Java UI thread: the first update is posted
immediately, while subsequent updates drain at most every 16 ms, so fast loops
can skip intermediate values and must yield regularly to let the UI thread
process input and render. On a slow or software-rendered emulator, a loop that
sleeps briefly between updates (for example the `progress_dialog_demo` 100×10 ms
loop) can take several seconds (~7–8 s observed) instead of about 1 s. Standard
modal dialogs and progress windows run on the Java UI thread without blocking it
while Rust waits for the dialog result.

| Method | Returns | Purpose |
|---|---|---|
| `open(title, label, min, max, cancelable)` | `ProgressDialog` | Create and show the dialog. |
| `set_value(value)` | `()` | Move the bar. |
| `set_label(label)` | `()` | Replace the descriptive label. |
| `was_cancelled()` | `bool` | Whether the user pressed Cancel or closed the window. |
| `close()` | `bool` | Close the dialog and return whether it was cancelled. |

## Custom dialogs

A custom dialog is just another view: a struct plus a `<Dialog>` template. It
can be opened from an event handler or from `oninit`, and nested dialogs are
supported (a dialog can open another dialog over itself).

[`run_dialog`](crate::run_dialog) builds the dialog, runs its modal event loop,
tears it down, and returns the dialog's **state**:

* `Some(state)` when the dialog was accepted;
* `None` when it was cancelled or closed.

`state` is the controller struct itself for a `#[derive(View)]` type.

```rust,ignore
use rsfusion::core::{Scalar, View};
use rsfusion::dialog::{dialog_accept, dialog_cancel};

#[derive(Default, View)]
#[view(path = "dialog_name.xml")]
struct NameDialog {
    name: Scalar<String>,
}

impl NameDialog {
    fn accept(&mut self) { dialog_accept(); }
    fn cancel(&mut self) { dialog_cancel(); }
}

fn open_name_dialog(&mut self) {
    if let Some(done) = rsfusion::run_dialog(NameDialog::default()) {
        self.name.set(done.name.get().clone());
    }
}
```

`views/dialog_name.xml`:

```xml
<Dialog title="Enter name">
    <VStack spacing="8">
        <TextField model="name" placeholder="Name"/>
        <HStack spacing="4">
            <Button onclick="#accept" default>OK</Button>
            <Button onclick="#cancel">Cancel</Button>
        </HStack>
    </VStack>
</Dialog>
```

Inside the dialog's handlers, call [`dialog_accept`](crate::dialog_accept) or
[`dialog_cancel`](crate::dialog_cancel). Escape (and on Android, Back) and the
window manager's/system close button cancel the dialog without needing a
handler. The `default` attribute on a button marks it as the Enter-activated
button where the platform supports a native default (Qt5 and Win32); on Android,
iOS, and AppKit it is accepted as a no-op.

The lower-level [`dialog`](crate::dialog::dialog) function takes any
[`View`](crate::core::View) and returns `Option<V>` instead of extracting a
separate state type. [`current_outcome`](crate::dialog::current_outcome) reports
`DialogOutcome::Pending`, `Accept` or `Cancel`, and
[`current_window_handle`](crate::current_window_handle) returns the active
native window handle when a native API needs it.

**Seeding a dialog.** Build its fields before passing it to `run_dialog`:

```rust,ignore
let mut dlg = NameDialog::default();
dlg.name.set(record.name.clone());
if let Some(done) = rsfusion::run_dialog(dlg) {
    // use done.name
}
```

Platform widgets: Qt5 `QDialog`; Win32 a custom modal top-level window; AppKit
`NSWindow` + `runModalForWindow:`; Android a native `Dialog` window with its own
content view; iOS a UIKit modal view controller.

On Android, custom dialog content size is clamped to the available window area
minus system bars and IME, and changes reflow through resize callbacks. Nested
dialogs keep a window stack: closing an inner dialog restores focus to the
outer dialog, and closing the last dialog restores focus to the main window so
its widget shortcuts continue to work. Dialog windows have their own shortcut
dispatcher and do not inherit the main window's toolbar bindings.

---

## Compound widgets

A **compound widget** has its own XML template and is assembled from ordinary
built-in widgets. Its `#[prop]` fields are the attributes of the custom tag,
and `#[children]` declares the slot for caller-provided children.

Like all custom widgets, compound widgets are declared with `#[derive(Widget)]`
and mounted from XML by their qualified Rust path. The derive emits safe
[`rsfusion::decl`](crate::decl) calls; custom widgets never need `unsafe`.

```rust,ignore
use rsfusion::core::{Children, Scalar, Widget};

#[derive(Default, Widget)]
#[widget(path = "labeled.xml")]
struct Labeled {
    #[prop]
    title: Scalar<String>,
    #[children]
    children: Children,
}

impl Labeled {
    // Handlers in the component's own template run on the component.
    fn bump(&mut self) {
        let value = self.title.get().clone();
        self.title.set(format!("{value}!"));
    }
}
```

`views/labeled.xml`:

```xml
<VStack spacing="4">
    <Text>{{ title }}</Text>
    <Button onclick="#bump">Bump</Button>
    <Children/>
</VStack>
```

The parent template mounts it through its qualified path and supplies children
in the usual way:

```xml
<MainWindow title="Custom Widgets">
    <VStack spacing="20">
        <crate::Labeled title="First">
            <Text>Child A</Text>
        </crate::Labeled>
        <crate::Labeled title="Second"/>
    </VStack>
</MainWindow>
```

`<Children/>` is where the caller's children are spliced. It takes no
attributes, creates no node and may appear at most once; the struct must also
declare a `#[children]` field. The caller's children become direct children of
the surrounding container at that position, so the template's layout and spacing
apply to them. They are mounted with the parent view's state, so parent
interpolations and callbacks inside them keep working.

It is optional: a compound widget whose template has no `<Children/>` accepts
no children, and passing any to it is an error. A component template is content,
not a window: its root is a container or leaf widget such as `<VStack>`, not
`<MainWindow>`/`<Dialog>`.

**How props work.** `#[prop] title: Scalar<String>` is registered as a reactive
field of the component, so the component's own `{{ title }}` binding updates
when the component changes `title` (for example in `bump`). The attribute value
itself is read once at mount time through `FromAttr`; custom-element attributes
are **not** parent-state bindings in the current frontend. Use literal values
(`title="First"`) or construct the widget in Rust when the initial value must
come from the parent.

`#[model]` fields work the same way as `#[prop]` fields for the component's own
template: an internal widget can name the field with `model="…"`, and the
component's template will be wired to it. The parent does not get direct access
to that field; the component owns its state.

## Self-drawn widgets

A **self-drawn widget** paints itself with
[`Canvas`](crate::canvas::Canvas) commands instead of being assembled from
built-in widgets. It is declared with `#[derive(Widget)]` and mounted from XML
by its qualified Rust path; the derive emits safe
[`rsfusion::decl`](crate::decl) calls, so no `unsafe` is needed.

Implement [`SelfDrawn`](crate::canvas::SelfDrawn) and mark the struct with
`#[widget(draw)]`:

```rust,ignore
use rsfusion::canvas::{Canvas, SelfDrawn};
use rsfusion::core::Widget;
use rsfusion::types::Color;

#[derive(Default, Widget)]
#[widget(draw)]
struct BarWidget {
    #[prop]
    color: Color,
}

impl SelfDrawn for BarWidget {
    // The natural size when the template does not specify width/height.
    fn size(&self) -> (i32, i32) {
        (200, 30)
    }

    fn draw(&mut self, c: &mut Canvas) {
        c.clear(Color::White);
        c.set_fill(self.color);
        c.fill_rect(2, 2, c.width() - 4, c.height() - 4);
        c.set_color(Color::Black);
        c.draw_rect(0, 0, c.width(), c.height());
    }
}
```

Use it in a template by qualified path:

```xml
<MainWindow title="Self-Drawn Demo">
    <VStack spacing="10">
        <Text>Self-drawn bars:</Text>
        <crate::BarWidget color="red" width="200" height="30"/>
        <crate::BarWidget color="green" width="200" height="30"/>
        <crate::BarWidget color="blue" width="200" height="30"/>
    </VStack>
</MainWindow>
```

`#[prop]` fields become attributes of the custom tag. Their types are filled
from the literal attribute text through [`FromAttr`](crate::core::FromAttr):
`String`, `bool`, the integer types, `f64`, [`Color`](crate::types::Color),
[`SelRange`](crate::types::SelRange) and `Scalar<T>` are supported.

A field marked `#[prop(state)]` instead receives a clone of a controller field
written as `attr="{{ field }}"` on the element. This lets XML custom widgets
share non-string handles such as `Rc<RefCell<…>>` without global state:

```rust,ignore
#[derive(Widget)]
#[widget(draw)]
struct EditorWidget {
    #[prop(state)]
    editor: Rc<RefCell<Editor>>,
}
```

```xml
<crate::EditorWidget editor="{{ editor }}"/>
```

`Default` supplies the field value when no state attribute is given. Layout
attributes (`width`, `height`, `hstretch`, `if`, …) are consumed by the layout
system, not by the widget's `#[prop]` fields.

### Typed custom-widget events

A `#[event]` field is a typed callback owned by the widget. It is excluded from
`#[prop]`/`#[prop(state)]` parsing and keeps its `Default` value, like the
built-in callback fields:

```rust,ignore
#[derive(Default, Widget)]
#[widget(draw)]
struct MyWidget {
    #[event]
    onaction: rsfusion::core::EventCallback<MyAction>,
}

self.onaction.emit(MyAction::Something { ... });
```

Event fields must start with `on`, must have type `EventCallback<T>`, and cannot
be combined with `#[prop]`, `#[model]`, `#[callback]`, or `#[children]`. In a
view template the field is named by an `on...` attribute whose value is a
`#method` handler on the controller:

```xml
<crate::MyWidget onaction="#on_my_action"/>
```

```rust,ignore
fn on_my_action(&mut self, action: MyAction) {
    // mutate controller fields; the runner flushes bindings/layout afterwards
}
```

Emissions are **deferred**: `emit` enqueues a closure on the widget tree's
`EventQueue` instead of calling the controller while the widget or tree is
borrowed. The runner drains the queue FIFO after the event/paint pass, then
flushes bindings, layout and self-drawn canvases again. The drain/flush loop is
bounded so a widget that re-emits from every draw cannot hang the UI.
Programmatic widgets can construct `EventCallback::new(|action| …)`, or bind a
controller state handle with `EventCallback::bind(state, handler)`.

Attributes whose names start with `on` and whose values are `#method` handlers
are reserved for `#[event]` fields. Ordinary literal props remain literal — in
particular hex-colour values such as `on_color="#ff0000"` are not mistaken for
events. A `#method` value on an undeclared `on...` attribute, or a non-`#method`
value on a declared `#[event]` field, is reported at compile time.

The canvas API is deliberately small and portable:

| Method | Draws |
|---|---|
| `clear(color)` | Fill the whole canvas. |
| `set_color(color)` / `set_fill(color)` | Set the stroke/fill colour. |
| `set_stroke_width(w)` | Set the line width. |
| `draw_line(x1, y1, x2, y2)` | A line. |
| `draw_rect(x, y, w, h)` / `fill_rect(…)` | A rectangle outline / filled rectangle. |
| `draw_ellipse(x, y, w, h)` / `fill_ellipse(…)` | An ellipse outline / filled ellipse. |
| `draw_round_rect(x, y, w, h, r)` / `fill_round_rect(…)` | A rounded rectangle outline / filled rectangle; `r` is clamped to half the shorter side. |
| `push_clip(x, y, w, h)` / `pop_clip()` | Intersect the clip with a rectangle until the matching pop; an unmatched pop is ignored. |
| `draw_image(&RgbaImage, x, y, w, h)` | Draw a decoded RGBA8 image scaled to the destination rectangle, alpha-blended and clipped. |
| `set_font(family, size, bold, italic, underline)` / `set_font_spec(&FontSpec)` | Select the font for subsequent text drawing and measurement. An empty family/zero size keeps the backend default; `"monospace"` selects the platform fixed-pitch font. |
| `draw_text(x, y, text)` | Text at the given baseline position in the current font. |
| `measure_text(text)` | Text width/height in the current font, measured by the active backend. |
| `font_metrics()` | Current font `height`, `ascent` and `descent`; use `ascent` to turn a line top into the baseline for `draw_text`. |

`Color::Inherit` resolves to concrete theme colours when a command is
recorded: clear/fill inherit the theme background, stroke/text inherit the theme
foreground. Explicit named or custom colours always override the theme.
`clear` fills the whole canvas and ignores the active clip. Rounded rectangles
normalise their radius so all ports agree. `RgbaImage::from_rgba(width, height,
rgba)` wraps non-premultiplied RGBA8 pixels (the buffer is shared cheaply via
`Arc` between clones); decoding PNG/JPEG data is left to the application.

### Theme and default fonts

[`rsfusion::theme`](crate::theme) exposes the resolved OS palette and default
fonts:

```rust,ignore
let theme = rsfusion::theme::current(); // handled by the active backend
c.set_fill(theme.palette.background);
c.set_color(theme.palette.foreground);
c.set_fill(theme.palette.surface);
// Palette fields: foreground, background, surface (alias base()),
// border, muted_foreground, accent, selection, link, error, success.
c.set_font_spec(&theme.ui_font);
// or use theme.monospace_font for fixed-pitch text.
```

`Theme` also has `ui_font`/`monospace_font` (`FontSpec` values with `family`,
`size`, `bold`, `italic`, `underline`) and a `dark` flag. There is a sensible
light fallback for headless/dummy backends; Qt5 queries `QPalette` and the
system fonts, Win32 uses `GetSysColor` and `NONCLIENTMETRICS` (classic,
high-contrast or customized system colours; it does not opt the process into
Windows 10/11 dark app mode), and AppKit uses the dynamic system
`NSColor`/`NSFont` values. Repaints and `Canvas::new` use a cached resolved
snapshot, while an explicit `theme::current()` refreshes that snapshot from the
OS (when the active backend provides a resolver). RSFusion does not register OS
theme-change notifications, so a running window is not automatically repainted
when the OS appearance changes.

Font metrics come from the real platform font engine (Qt `QFontMetrics`, GDI
`TEXTMETRIC`/`GetTextExtentPoint32W`, AppKit `NSFont`/`NSStringDrawing`); when
there is no active backend (headless tests) `Canvas` falls back to deterministic
metrics. Higher-level layout such as monospace cell grids, line numbers and
cursor/selection rectangles belongs in the widget code, built from these
generic primitives.

`Canvas::width()` and `Canvas::height()` are the size the widget is drawn at:
the declared `width`/`height` attributes when present, `size()` before the
first layout, and the allocated layout rectangle afterwards. The widget is
repainted during update passes and whenever its allocated size changes, so a
stretched self-drawn widget grows with the window; `size()` supplies its
natural size.

Self-drawn widgets receive native input through the `SelfDrawn` hooks
`on_key`, `on_text`, `on_preedit`, `on_focus`, `on_mouse_down`, `on_mouse_up`,
`on_mouse_move`, `on_mouse_enter`, `on_mouse_leave` and `on_mouse_wheel`. The
ports translate their platform events into the portable types in
`rsfusion::input` (`KeyEvent`, `InputEvent`, `InputModifiers`, `MouseButton`)
and deliver them as `Event::Input(…)` to the widget's node:

* **Qt5** replaces the self-drawn QWidget's event-handler vtable slots so
  `keyPressEvent`, `inputMethodEvent`, mouse/wheel and focus events reach the
  widget; `Qt::WA_InputMethodEnabled` is set so the platform input method
  composes text and reports preedit/commit strings.
* **Win32** routes `WM_KEYDOWN`/`WM_CHAR`/`WM_UNICHAR` plus mouse, wheel and
  focus messages to the self-drawn HWND; printable text comes from
  `TranslateMessage`/`WM_CHAR`, preserving keyboard layouts, dead keys and
  IME composition. Ctrl+Alt is left to the layout so AltGr characters work.
* **AppKit** implements `NSTextInputClient` and forwards printable keys
  through `interpretKeyEvents:`, so dead keys, Option-composed characters and
  input methods (marked text plus commit) go through the native text input
  system. Control/Command/function keys map directly to portable key events.
* **Android** uses `NativeCanvasView`, a generic display-list Android `View`
  whose input connection delivers key/text/preedit/focus/mouse events and whose
  `Canvas` locally decodes the compact display list sent by Rust via a single
  `byte[]` per repaint. All widget/dialog/toolbar/table/tree/splitter logic is
  implemented in Rust and marshalled to the Java UI thread through the minimal
  three-file Java shell (`HostActivity.java`, `AndroidHost.java`,
  `NativeCanvasView.java`); JNI class/method/field IDs are cached in Rust.

`on_key` returns whether the key was handled; ports treat input delivered to a
self-drawn surface as consumed by it. `on_preedit` receives in-progress IME
composition text (an empty string clears it).

The same widget can be mounted directly in relation-level code:

```rust,ignore
ui.self_drawn(BarWidget { color: Color::Red })
    .width(200)
    .height(30);
```

---

## Clipboard

```rust,ignore
rsfusion::clipboard::set_text("copied!");

if let Some(text) = rsfusion::clipboard::get_text() {
    println!("clipboard: {text}");
}
```

`get_text()` returns `None` when the clipboard is unavailable or contains no text.

## Icons and images

There is no theme lookup: a widget's `icon="…"` or `leadingicon="…"` is an
**embedded file path** such as `icons/save.png`. The view macro embeds every static
path it sees at compile time. For a path chosen at runtime, declare it up front:

```xml
<Icons>
    <Icon path="icons/dot.png"/>
</Icons>
<Image model="picture"/>
```

```rust,ignore
view.picture.set("icons/dot.png".into());
```

---

# Layouts

rsfusion computes the child rectangles itself and sends low-level geometry
updates to the ports; no native layout manager is used.

## HBox/VBox

`<HStack>` is a horizontal box and `<VStack>` is a vertical one. Both accept
`spacing`, the gap between children:

```xml
<HStack spacing="8">
    <Button onclick="#ok" default>OK</Button>
    <Button onclick="#cancel">Cancel</Button>
</HStack>
```

Any visual element accepts these layout modifiers:

| Attribute | Meaning |
|---|---|
| `width`, `height` | Fixed size in pixels (bindable). |
| `minwidth`, `minheight` | Minimum size in pixels. |
| `hstretch`, `vstretch` | Mark the element as expanding on that axis (bare flag). |
| `fixed-align` | `center` to centre a fixed-size child in its cell. |
| `id` | A stable name for the generated node. |
| `focus` | Bare flag / `bool`: focus this widget when its window or dialog appears. |

An element with `hstretch`/`vstretch` absorbs leftover space on that axis, and
when the window is smaller than the content's natural size those expanding
tracks also absorb the deficit down to their `minwidth`/`minheight` floors.
There are no numeric stretch weights. A self-drawn widget's preferred size
comes from `SelfDrawn::size()`, not from its last allocated canvas. `<Spacer/>`
is an empty, horizontally-expanding element — perfect for pushing a toolbar's
buttons to the right:

```xml
<HStack spacing="8">
    <Spacer/>
    <Button onclick="#ok" default>OK</Button>
    <Button onclick="#cancel">Cancel</Button>
</HStack>
```

`<HLine/>` and `<VLine/>` are static dividers. `<GroupBox>` lays its children out
vertically inside a titled frame (`label` or `title`, plus `spacing`), and
`<Splitter>` places them in resizable panes (`horizontal`).

## Grid

`<Grid>` lays its children out on a row/column grid, with `spacing` between
cells. Children may specify their cell:

| Attribute | Meaning |
|---|---|
| `row`, `column` | A non-negative integer (bindable). |
| `colspan` | Number of columns to span (default `1`). |

A child with no `row` is auto-placed. Window `margin` (on
`<MainWindow>`/`<Dialog>`) insets the whole content from the window edge.

On mobile ports (iOS/Android), compact stacks keep their natural size on the
phone viewport while expanding widgets (tables, text areas, splitters, spacers)
fill the available space.

---

# Widget reference

This is the exhaustive lookup for the XML vocabulary: each tag, its
attributes, and the native widget the ports create. Visual tags open with
their native counterpart on Windows, macOS, Linux/Qt5, Android, and iOS. The
tutorial sections above explain the reactive model; this part is for finding
the exact spelling.

## Button

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> BUTTON | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSButton | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QPushButton

A push button; the body is its label.

| Attribute | Type | Notes |
|---|---|---|
| `onclick` | `#method` | Called when the button is clicked. |
| `icon` | embedded path | Optional icon. |
| `flat` | `bool` | Frameless until hovered; useful for icon-only toolbar-style buttons. |
| `iconsize` | `int` | Square pixel size for the icon. |
| `down` | `bool` | Draw the button in its pressed/down state. |
| `tooltip` | `string` | Hover help. |
| `default` | `bool` | Marks the dialog's Enter-activated button where the platform supports a native default (Qt5 and Win32); accepted as a no-op on Android, iOS, and AppKit. |

```xml
<Button onclick="#save" icon="icons/save.png" default>Save</Button>
<Button onclick="#cancel">Cancel</Button>
```

## CheckBox

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> BUTTON | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSButton | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QCheckBox

An independent on/off box; the body is its label.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<bool>`) | Checked state, two-way. |
| `icon` | embedded path | Optional icon. |

```xml
<CheckBox model="verbose">Verbose output</CheckBox>
```

## ComboBox

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> COMBOBOX | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSComboBox | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QComboBox

A drop-down; the body of each `<Option>` child is one choice.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<String>`) | The selected option's text, two-way. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |
| `onchange` | `#method` | Runs after the selection changes. |

```xml
<ComboBox model="protocol" onchange="#protocol_changed">
    <Option>SSH</Option>
    <Option>FTP</Option>
</ComboBox>
```

**Option**

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> COMBOBOX item | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSComboBox item | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QComboBox item

One choice inside a `<ComboBox>`. It has no attributes; its text is the label
and may be interpolated. It is not a standalone widget.

## DatePicker

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> SysDateTimePick32 | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSDatePicker | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QDateEdit

A date field. The model is an ISO `yyyy-mm-dd` string.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<String>`) | The date, two-way. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |

On Android, `DatePicker` is a compact button field that opens the native
`DatePickerDialog` when tapped; choosing a date updates the field and the
`yyyy-mm-dd` model.

## Dialog

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> custom modal window | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSWindow | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QDialog

A modal dialog root. It is a view exactly like `<MainWindow>`, but it is opened
from Rust with [`run_dialog`](crate::run_dialog) (or the lower-level
[`dialog`](crate::dialog::dialog)) and usually lives in its own `views/*.xml`
file.

| Attribute | Type | Notes |
|---|---|---|
| `title` | `string` | Dialog title. |
| `width`, `height` | `int` | Initial content size. |
| `minwidth`, `minheight` | `int` | Minimum size. |
| `resizable` | `bool` | Accepted; not applied by the current ports. |
| `margin` | `int` | Content inset. Default is 10. |
| `icon` | embedded path | Accepted; `run_dialog` does not currently apply it. |

On Android, `<Dialog>` opens as a native Android `Dialog` window with a
dedicated content view; see Custom dialogs for clamping, reflow, nested focus
restoration, and shortcut dispatch behavior.

`<Dialog>` does **not** run an `oninit` hook in the current implementation:
[`run_dialog`](crate::run_dialog) calls `prepare` and builds/sizes the dialog
directly. Put dialog setup in its constructor or in the `prepare` method named
by `#[view(path = "…", prepare = "#prepare")]`.

## DoubleSpinBox

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> EDIT + msctls_updown32 | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSTextField + NSStepper | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QDoubleSpinBox

A floating-point spin box.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<f64>`) | The current value, two-way. |
| `min` | `f64` | Minimum value. Binding is allowed. |
| `max` | `f64` | Maximum value. Binding is allowed. |
| `decimals` | `int` | Digits after the decimal point. Binding is allowed. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |

## GroupBox

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> BUTTON | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSBox | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QGroupBox

A titled frame whose children are laid out vertically.

| Attribute | Type | Notes |
|---|---|---|
| `label` | `string` | Frame title. |
| `title` | `string` | Original spelling; same meaning as `label`. |

Both spellings are accepted; use whichever reads better. `spacing` is also
accepted for the vertical gap.

## HLine, VLine

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> STATIC | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSBox / NSView | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QFrame

Static horizontal and vertical dividers. They have no own attributes.

## Hyperlink

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> STATIC | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSTextField | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QLabel

A clickable link. The body is the visible text and may be interpolated.

| Attribute | Type | Notes |
|---|---|---|
| `href` | `string` | Destination URL opened when no `onclick` is given. The current XML frontend takes this as a literal, not a binding. |
| `onclick` | `#method` | Called when the link is clicked, like a button; when set the URL is not opened automatically. |

```xml
<Hyperlink href="https://example.com/docs">Documentation</Hyperlink>
<Hyperlink onclick="#open_model_wizard">Claude Sonnet 4.5</Hyperlink>
```

## Icons

A root-level list of image paths to embed at compile time. It has no attributes
and no native widget; its children are `<Icon>` elements. Declare runtime-chosen
paths here so that `<Image model="…">` can display them.

**Icon**

One embedded image path, inside `<Icons>`.

| Attribute | Type | Notes |
|---|---|---|
| `path` | path (literal) | The file to embed, relative to the crate root. |

## Image

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> custom-painted window | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSImageView | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QLabel

Shows an embedded image or icon by path.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<String>`) | The embedded path to show. |
| `src` | `string` | One-way embedded path, useful inside repeated table rows. |

The view macro embeds every static `icon=`/`leadingicon=`/`<Icon path=…>` path at
compile time. To show a path selected at runtime, declare it in the root-level
`<Icons>` block first:

```xml
<MainWindow title="Images">
    <Image model="picture"/>
    <Icons>
        <Icon path="icons/dot.png"/>
        <Icon path="icons/star.png"/>
    </Icons>
</MainWindow>
```

```rust,ignore
self.picture.set("icons/dot.png".into());
```

## ListBox

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> LISTBOX | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSTableView | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QListWidget

A list of selectable rows.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Collection<String>` or `Scalar<Vec<String>>`) | The rows. |
| `selection` | `field` (`Scalar<Vec<usize>>`) | Selected row indexes, two-way. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |

## MainWindow

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> custom top-level window | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSWindow | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QMainWindow

The root of an ordinary application window. A template has exactly one root
window and exactly one visual child (plus any root-level non-visual
declarations).

```xml
<MainWindow title="Editor" icon="icons/app.png" margin="12" oninit="#ready">
    <VStack spacing="8">
        <!-- the one visual child -->
    </VStack>

    <Shortcut key="Q" mods="Ctrl" onpressed="#quit"/>
</MainWindow>
```

| Attribute | Type | Notes |
|---|---|---|
| `title` | `string` | Window title. Interpolations are live. |
| `width`, `height` | `int` | Initial content size. Omit to let the natural size decide. |
| `minwidth`, `minheight` | `int` | Minimum window size. |
| `resizable` | `bool` | Accepted; current ports do not consult it (see note below). |
| `margin` | `int` | Content inset on all sides. Default is 10. |
| `icon` | embedded path | Window and taskbar icon. |
| `oninit` | `#method` | Runs once, after the window is on screen and before the event loop starts. |

> **Sizing note.** The framework deliberately does not require a declared
> `width`/`height`; natural and minimum sizes are propagated automatically. The
> `resizable` attribute is parsed into the window configuration but no port
> currently changes the native style from it, so native window styles decide
> resizability.

## Menu

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> HMENU popup | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSMenu | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QMenu

One menu or submenu.

| Attribute | Type | Notes |
|---|---|---|
| `label` | `string` | Menu title. |
| `title` | `string` | Original spelling; same meaning as `label`. |
| `icon` | embedded path | Optional menu icon. |
| `tooltip` | `string` | Hover help where the platform supports it. |
| `shortcut` | `string` | Portable shortcut text for the menu entry. |

Children are `<MenuItem>`, `<Separator>`, or a nested `<Menu>` for a submenu.

## MenuBar

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> HMENU | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSMenu | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QMenuBar

`<MenuBar>`, `<ToolBar>` and `<TrayIcon>` are root-level, non-visual
declarations. A leaf entry can name its handler with `onpressed="#method"`,
matching `<Shortcut>`. A plain `onpressed="name"` is passed to
`handle_menu_action(action)`, which a view only needs when at least one such
entry exists.

On Android and iOS there is no native application menu bar; `<MenuBar>` is
accepted as a documented no-op. On desktop ports, it is a native menu bar. It
has no attributes; its children are `<Menu>` entries.

```xml
<MenuBar>
    <Menu label="File">
        <MenuItem label="Open" onpressed="#open" shortcut="Ctrl+O"/>
        <MenuItem label="Quit" onpressed="#quit" shortcut="Ctrl+Q"/>
    </Menu>
    <Menu label="Help">
        <MenuItem label="About" onpressed="#about"/>
    </Menu>
</MenuBar>
```

## MenuItem

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> MENUITEM / toolbar BUTTON | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSMenuItem / NSToolbarItem | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QAction

One leaf action in a menu, toolbar or tray menu.

| Attribute | Type | Notes |
|---|---|---|
| `label` | `string` | Item text (required by the XML frontend). |
| `action` | `#method` or `string` | `#method` calls that nullary controller method and uses its name as the routing key, like `<Shortcut>`. A plain string is passed to `handle_menu_action`. |
| `icon` | embedded path | Optional icon. |
| `tooltip` | `string` | Hover help for toolbar/tray entries. |
| `shortcut` | `string` | Display/activation shortcut text, for example `Ctrl+O`. |
| `checked` | `bool` | Make the entry checkable with this initial state. |
| `context` | `row` \| `empty` | Context-menu filter (only valid inside `<ContextMenu>`): show only on a row hit or on empty area. |

## ContextMenu

A root-level `<ContextMenu id="…">` defines a reusable popup menu. It must be a
direct child of the view root (not nested in a layout container or compound
widget), and its children are a flat list of `<MenuItem>` and `<Separator>`
entries; `<MenuItem>` inside `<ContextMenu>` accepts only `label`, `onpressed`,
and `context`. Nested `<Menu>` elements and the
`icon`/`shortcut`/`tooltip`/`checked` metadata attributes are rejected inside
`<ContextMenu>` because native context popups do not render them consistently.
Attach a definition to any visual element with the generic `contextmenu="id"`
attribute (tables and trees are the built-in triggers today):

```xml
<Table model="rows" contextmenu="session_menu">
    <Column name="Name"/>
</Table>

<ContextMenu id="session_menu">
    <MenuItem label="Create session" onpressed="#create_session"/>
    <MenuItem label="Delete session" onpressed="#delete_session" context="row"/>
    <MenuItem label="New project" onpressed="#new_project" context="empty"/>
</ContextMenu>
```

A `#method` action in a `<ContextMenu>` is wired to a controller method that
receives a [`MenuContext`](crate::menu::MenuContext):

```rust,ignore
fn create_session(&mut self, ctx: rsfusion::menu::MenuContext) {
    // ctx.row is Some(index) on a table/tree row, None on empty area.
}
```

`MenuContext` carries `row: Option<usize>` plus optional `x`/`y` pointer hints.
Those coordinates are backend-specific and not normalized across ports: Qt
reports widget-relative coordinates from `customContextMenuRequested`, Win32
reports logical client-area coordinates, AppKit reports view-local points rounded
to integers, and other backends may omit them. Use `row` for portable context
selection and treat `x`/`y` only as hints. Items with `context="row"` appear only
when `row` is `Some`; items with `context="empty"` appear only when `row` is `None`.
Hidden items are removed before the popup is shown, and separators are collapsed
so no leading, trailing or doubled separator remains. Plain `onpressed="name"`
context actions fall back to `handle_menu_action(name)`.

On mobile ports (Android/iOS), context menus are flat pickers: Android uses a
native `AlertDialog` list and iOS uses a native `UIAlertController` action
sheet. Separators are skipped, checked items get a `✓ ` text prefix, and
submenu parents are shown as disabled rows marked `›`; nested submenu children
are not navigable. Row/empty filtering and separator collapsing still run
before the list is shown.

Context-menu ids and `contextmenu` references are trimmed of surrounding
whitespace; empty ids, interior whitespace, and `{{ … }}` interpolation are
compile-time errors. An element may set either `contextmenu` or the legacy
`rowmenu` alias, not both. The legacy `rowmenu="id"` attribute on
`<Table>`/`<Tree>` remains accepted as a compatibility alias for `contextmenu`
and shares the same row/coordinate context.

Tables and trees emit one unified `Event::ContextMenuRequest { row, x, y }` per
right-click. When `row` is `Some(index)`, the runner first invokes the existing
`onrowrightclick` callback with that index and then opens the node's context
menu with the same `MenuContext`. If the callback removes the widget (for
example by clearing the collection behind an enclosing repeat), the stale menu
is skipped safely instead of panicking. Empty-area right-clicks send
`row: None` and skip the row callback. `Event::RowRightClicked` remains available
for direct callers and still invokes the row callback, but ports no longer emit a
separate row event.

## ProgressBar

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> custom-painted window | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSProgressIndicator | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QProgressBar

A progress indicator over a fixed 0–100 range. It is one-way: use
`progress="{{ field }}"`, not `model=`.

| Attribute | Type | Notes |
|---|---|---|
| `progress` | `int` or pure binding | Current percentage. |
| `textvisible` | `bool` | Draw the percentage inside the bar. |

```xml
<ProgressBar progress="{{ loaded }}"/>
```

## RadioButton

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> BUTTON | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSButton | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QRadioButton

One member of a radio group. All radios sharing a `model=` belong to the same
group; each must have a distinct `value=`.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<String>`) | The selected value of the whole group. |
| `value` | `string` (literal) | The value this button stands for. |

```xml
<RadioButton model="protocol" value="ssh">SSH</RadioButton>
<RadioButton model="protocol" value="ftp">FTP</RadioButton>
```

The group is the model field, not a native parent widget. Clicking a radio
writes its `value` into the shared field and the update pass checks or unchecks
every radio that shares it.

## RichTextArea / Editor

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> RICHEDIT50W / EDIT | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSTextView | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QTextEdit

A rich-text editor. Its model contains HTML rather than plain text.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<String>`) | The HTML value, two-way. |
| `placeholder` | `string` | Hint text. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |
| `onchange` | `#method` | Runs after each edit is written into the model. |

`<Editor>` is an alias for `<RichTextArea>`.

## ScrollBar

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> SCROLLBAR | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSScroller | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QScrollBar

A standalone scroll bar.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<i64>`) | The current position, two-way. |
| `min` | `int` | Minimum value. Binding is allowed. |
| `max` | `int` | Maximum value. Binding is allowed. |
| `pagestep` | `int` | Page step. Binding is allowed. |
| `page-step` | `int` | Kebab-case spelling of `pagestep`. |
| `horizontal` | `bool` | `true` for a horizontal bar; default vertical. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |

On iOS and Android, `ScrollBar` is a custom native view supporting thumb drag
and track-tap paging.

## Separator

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> menu separator / STATIC | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSMenuItem separator / NSToolbarSpaceItemIdentifier | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QMenu / QToolBar separator

A divider between menu, toolbar or tray entries. It has no attributes.

## Shortcut

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> ACCEL | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSEvent monitor | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QShortcut

A keyboard shortcut declaration. A `<Shortcut>` that is a direct child of the
view root is window-scoped. A `<Shortcut>` that is a direct child of a focusable
native/custom widget is scoped to that widget (and stored on its tree node, with
its own handler) and only active while focus is on the widget or one of its
native descendants (for example a `TextArea`'s internal editor). Layout-only or
non-focusable hosts such as `VStack`, `HStack`, `Grid`, `Splitter`, `GroupBox`,
`TabBox`, `TabPanel`, `Spacer`, `HLine`, `VLine`, `Text`, `Image`,
`ProgressBar`, and `Hyperlink` reject nested `<Shortcut>` children at macro
expansion time.

| Attribute | Type | Notes |
|---|---|---|
| `key` | `string` | A single character, or one of `Delete`, `Escape`/`Esc`, `Enter`/`Return`, `Tab`, `Backspace`, `Insert`, `Home`, `End`, `PageUp`/`PgUp`, `PageDown`/`PgDown`, `Left`, `Right`, `Up`, `Down`, `F1`–`F12`. |
| `mods` | `string` | Empty, or a pipe-separated combination of `Ctrl`, `Shift`, and `Alt`. Unknown/typo tokens and empty tokens are compile-time errors; duplicate valid tokens are idempotent. Matching is exact: omitted/empty means no Ctrl/Alt/Shift/Meta; keypad and lock modifiers are ignored. |
| `onpressed` | `#method` | The handler to call; the leading `#` is required in XML. |

```xml
<Shortcut key="Q" mods="Ctrl" onpressed="#quit"/>
<Shortcut key="S" mods="Ctrl|Shift" onpressed="#save_as"/>

<TextArea model="composer">
    <Shortcut key="Enter" onpressed="#send"/>
</TextArea>
```

The programmatic form is `ui.text_area().widget_shortcut("Enter", "", "#send",
App::send)`. Widget-scoped shortcuts are not added to the window shortcut list;
they are stored per tree node with a per-node handler and installed on the
focused native target, so two widgets/components (including repeated instances)
using the same action name dispatch independently. Root/window shortcuts keep
their separate dispatch path. Both `Return`/`Enter` (main and keypad) map to
`Key::Enter`; `Shift+Enter` does not match a plain `mods=""` shortcut and passes
through to insert a newline. Key-down interception happens before the native
text control handles the key, and active IME composition/marked text takes
precedence so Enter does not submit while text is being composed. Printable
character shortcuts are mapped through the active keyboard layout on Windows
(including punctuation and shifted punctuation). Unsupported keys, attributes,
and invalid modifier tokens are rejected at macro expansion time and by the
programmatic builders.

On macOS, `Ctrl` means the Command key (the same translation Qt applies).
On Android, shortcuts require a hardware keyboard; `Ctrl` is the physical Ctrl
key, active IME composition/marked text takes precedence over matching, and
`Escape` maps to the Android Back key (Back cancels native/modal dialogs when no
shortcut consumes it). The handler takes `&mut self` and no arguments.
Window-scoped shortcuts use the view's shortcut handler registry
(`handle_shortcut`); widget-scoped shortcuts use their target node's own
handler.

## Slider

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> msctls_trackbar32 | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSSlider | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QSlider

A horizontal slider.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<i64>`) | The current value, two-way. |
| `min` | `int` | Minimum value. Binding is allowed. |
| `max` | `int` | Maximum value. Binding is allowed. |

## Spacer

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> no native window | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSView | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QWidget

Empty space that absorbs layout room. It has no own attributes. Its default
horizontal policy is expanding, so a `<Spacer/>` in an `<HStack>` pushes the
following children to the right. Add `vstretch` when you also want it to absorb
vertical space.

## SpinBox

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> EDIT + msctls_updown32 | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSTextField + NSStepper | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QSpinBox

An integer spin box.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<i64>`) | The current value, two-way. |
| `min` | `int` | Minimum value. Binding is allowed. |
| `max` | `int` | Maximum value. Binding is allowed. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |

## Splitter

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> custom child window | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSSplitView | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QSplitter

Resizable panes.

| Attribute | Type | Notes |
|---|---|---|
| `horizontal` | `bool` | `true` = side-by-side panes; `false`/omitted = stacked top-to-bottom. |

The direct visual children are the panes.

On iOS and Android, `Splitter` is a custom native view: dragging a divider
resizes panes immediately and clips each pane's content to its bounds, with the
authoritative layout refreshed on the next geometry pass.

## TabBar

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> SysTabControl32 | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSSegmentedControl | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QTabBar

A bare tab strip without pages.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (integer `Scalar`, e.g. `Scalar<i64>` or `Scalar<usize>`) | Selected tab index. |

Its `<Tab>` children supply the labels. A tab can put its label in the element
body or in `label=`:

```xml
<TabBar model="tab">
    <Tab>General</Tab>
    <Tab label="Advanced"/>
</TabBar>
```

## TabBox

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> SysTabControl32 host | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSSegmentedControl host | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QTabBar host

A tabbed page container. It is assembled from a `<TabBar>` plus one page
container per tab; it is not a single native tab widget.

```xml
<TabBox model="active">
    <Tab label="General">
        <VStack spacing="6">
            <TextField model="name" placeholder="Name"/>
        </VStack>
    </Tab>
    <Tab label="Advanced">
        <VStack spacing="6">
            <CheckBox model="debug">Debug mode</CheckBox>
        </VStack>
    </Tab>
</TabBox>
```

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (integer `Scalar`, e.g. `Scalar<i64>` or `Scalar<usize>`) | Two-way selected page index. |
| `selectedIndex` | `int` (literal) | Initial selected page when no `model` is used. |
| `selected-index` | `int` (literal) | Kebab-case spelling of the same attribute. |

`model` and either literal spelling are mutually exclusive. The children must
be `<Tab>` pages; each page requires `label=` and may contain ordinary visual
children. Each page also accepts the common layout attributes.

## Table

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> owner-painted grid | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSTableView | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QTableWidget

A multi-column, selectable table. The columns are declared in a `<Header>`;
rows are built from `<Row>` elements, and every `<Cell>` holds either text or
one ordinary widget. `repeat="row in field"` on a `<Row>` rebuilds the rows when
the collection changes, exactly like any other repeat.

| Attribute | Type | Notes |
|---|---|---|
| `selection` | `field` (`Scalar<Vec<usize>>`) | Selected row indexes, two-way. Optional. |
| `onrowclick` | `#method` | Receives the clicked row index. |
| `onrowdoubleclick` | `#method` | Receives the double-clicked row index. |
| `onrowrightclick` | `#method` | Receives the right-clicked row index. |
| `onheaderclick` | `#method` | Receives the clicked column index. |
| `header` | `bool` | Show the column header. |
| `showgrid` | `bool` | Draw grid lines. |
| `wordwrap` | `bool` | Wrap cell text. |
| `noselection` | `bool` | Disable selection highlighting. |
| `scrollbar` | `bool` | Show the vertical scrollbar. |
| `rowheight` | `int` | Default row height in pixels. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |
| `contextmenu` | `string` (literal) | Id of a root-level `<ContextMenu>` definition to show on right-click. |
| `rowmenu` | `string` (literal) | Legacy alias for `contextmenu`. |

```xml
<Table selection="picked" onrowclick="#row_clicked">
    <Header>
        <Column weight="3">Name</Column>
        <Column weight="1">Size</Column>
        <Column weight="2">Load</Column>
        <Column weight="2">Action</Column>
    </Header>
    <Row repeat="row in rows">
        <Cell>{{ row.name }}</Cell>
        <Cell>{{ row.size }}</Cell>
        <Cell><ProgressBar progress="{{ row.load }}"/></Cell>
        <Cell><Button onclick="#open">Open</Button></Cell>
    </Row>
</Table>
```

Cells are real native widgets, not markup in a string. A text cell becomes a
`Text` widget; any other built-in or custom widget can be placed in the cell
instead. The ports position those children inside their native table, so a
progress bar, button, combo box or custom self-drawn widget behaves normally.

**Header**

The `<Header>` lists the columns. It is optional, but a table with no header has
no columns for its cells to occupy.

**Column**

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> grid column spec | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSTableColumn | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QTableWidget / QTreeWidget column

One column inside `<Table><Header>` or `<Tree>`.

| Attribute | Type | Notes |
|---|---|---|
| `name` | `string` | The header text. Interpolations are allowed. |
| `weight` | `int` (literal) | Share of the free width; default 1. |
| `width` | `int` (literal) | Fixed pixel width. If any column is fixed, all columns are sized explicitly. |
| `align` | `left` \| `right` \| `center` | Alignment for the header and its cells. |

Inside a `<Header>`, the column label is normally the element body:
`<Column>Name</Column>`. The older `name="Name"` spelling is accepted too.
`weight` and `width` are read at template expansion time, so they are literals,
not bindings. `name` is a string rope and can contain `{{ field }}`.

**Row**

One table row. Without `repeat`, it is a static row. With
`repeat="item in field"`, the row is rebuilt from the collection. The loop
variable is available to text and attributes of the cells, including field
access such as `{{ item.name }}` and `progress="{{ item.load }}"`.

**Cell**

One cell inside a `<Row>`. The body is either interpolated text or exactly one
widget:

```xml
<Row repeat="row in rows">
    <Cell>{{ row.name }}</Cell>
    <Cell><ProgressBar progress="{{ row.load }}"/></Cell>
</Row>
```

The cell widget is an ordinary native widget (for example a progress bar or a
button) that the table moves with its row. It is not a separate logical child
in the layout pass.

> **Mobile note (iOS/Android):** a cell must contain one leaf or native composite
> control (for example `Text`, `Button`, `ProgressBar`, `SpinBox`, or a custom
> single-widget control). Logical container or `Splitter` subtrees inside a
> cell are unsupported because the shared table layout does not emit
> rectangles for descendants of a cell widget; Android logs a warning and
> hides such descendants instead of laying them out.

## Text

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> STATIC | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSTextField | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QLabel

A static label; its body is the text to display and may contain interpolations.

| Attribute | Type | Notes |
|---|---|---|
| `align` | `left` \| `right` \| `center` | Text alignment. Binding is allowed. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. Binding is allowed. |

```xml
<Text align="center">{{ heading }}</Text>
<Text fgcolor="#2da44e" bgcolor="{{ row.tint }}">coloured</Text>
```

## TextArea

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> EDIT | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSTextView | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QPlainTextEdit

A multi-line plain-text editor.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<String>`) | The text value, two-way. |
| `placeholder` | `string` | Hint text. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |
| `onchange` | `#method` | Runs after each edit is written into the model. |

The whole buffer is synchronised on every keystroke. Keep megabyte-scale
documents out of a bound `TextArea`.

## TextField

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> EDIT | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSTextField / NSSecureTextField | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QLineEdit

A single-line text field.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<String>`) | The text value, two-way. |
| `placeholder` | `string` | Hint text shown when empty. |
| `leadingicon` | embedded path | A search/filter icon at the leading edge. |
| `password` | `bool` | Mask the text. |
| `selrange` | `all` \| `none` \| `start..end` | Which part of the text is shown selected. |
| `fgcolor`, `bgcolor` | `color` | Foreground/background override. |
| `focus` | `bool` | Bare flag / `true` focuses this field when its window appears; accepts `{{ field }}`. |
| `onchange` | `#method` | Runs after the edited text has been written into the model. |

```xml
<TextField model="name" placeholder="Your name" onchange="#validate"/>
<TextField model="password" password/>
<TextField model="search" focus/>
```

## TimePicker

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> SysDateTimePick32 | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSDatePicker | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QTimeEdit

A time field. The model is an `hh:mm:ss` string.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<String>`) | The time, two-way. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |

On Android, `TimePicker` is a compact button field that opens the native
`TimePickerDialog`; choosing an hour/minute updates the field and the
`hh:mm:ss` model while preserving the seconds component.

## ToolBar

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> custom child window | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSToolbar | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QToolBar

A native toolbar at the root of a view.

| Attribute | Type | Notes |
|---|---|---|
| `label` | `string` | Toolbar title. Default `Toolbar`. |
| `title` | `string` | Original spelling; same meaning as `label`. |
| `icon` | embedded path | Optional toolbar icon. |
| `position` | `top` \| `bottom` \| `left` \| `right` | Qt5 toolbar area. Win32 and AppKit always place it at the top; Android supports `top`/`bottom` and treats other positions as `top`. |
| `hidden` | `bool` | Start hidden. |

Children are `<MenuItem>` and `<Separator>` entries. Actions use
`onpressed="#method"` on the leaf, or fall back to `handle_menu_action`.

On Android, `<ToolBar>` is supported for the main window only and renders as a
native `android.widget.Toolbar` above or below the content. The toolbar is
installed once for the window: the content area reflows when the bar is
installed or removed (including teardown), but there is no runtime show/hide
path. `hidden="true"` omits the bar at installation (and does not install its
shortcuts). As the window width changes, the action strip reflows and moves
overflowing actions into a native `PopupMenu`; separators are shown in the bar
but omitted from the overflow popup, and checked styling reflects the initial
`checked=` configuration. Inline item tooltips use native tooltip support on
Android 8.0+ with a long-press toast fallback below Android 8.0; overflow popup
entries only have native tooltips on Android 8.0+ and no fallback below that.
The `label` is exposed as the bar's accessibility description. Dialog windows
have their own key dispatcher and do not inherit the main toolbar or its
shortcuts.

## TrayIcon

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> Shell_NotifyIconW | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSStatusItem | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QSystemTrayIcon

A system-tray/status-bar icon at the root of a view.

On Android and iOS, `<TrayIcon>` is accepted as a documented no-op because
mobile platforms provide no application system-tray API; its entries are
validated but not displayed.

| Attribute | Type | Notes |
|---|---|---|
| `icon` | embedded path | Tray icon. |
| `tooltip` | `string` | Hover tooltip. |
| `visible` | `bool` | Start visible; default true. |

Children are `<MenuItem>` and `<Separator>` entries. Actions use
`onpressed="#method"` on the leaf, or fall back to `handle_menu_action`.

## Tree

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> owner-painted grid | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSOutlineView | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QTreeWidget

A hierarchical table. Each row is `[depth, cell, cell, …]`: the first string is
the zero-based nesting level, and the remaining strings are the column cells.
The root rows have depth 0; a row at depth `n + 1` becomes a child of the most
recent row at depth `n`.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Collection<Vec<String>>` or `Scalar<Vec<Vec<String>>>`) | The rows, each starting with its depth. |
| `selection` | `field` (`Scalar<Vec<usize>>`) | Selected top-level row indexes, two-way. |
| `onrowclick` | `#method` | Receives the top-level row index. |
| `onrowdoubleclick` | `#method` | Receives the top-level row index. |
| `onrowrightclick` | `#method` | Receives the top-level row index. |
| `onheaderclick` | `#method` | Receives the clicked column index. |
| `header` | `bool` | Show the column header. |
| `showgrid` | `bool` | Draw grid lines. |
| `rowheight` | `int` | Default row height in pixels. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |
| `contextmenu` | `string` (literal) | Id of a root-level `<ContextMenu>` definition to show on right-click. |
| `rowmenu` | `string` (literal) | Legacy alias for `contextmenu`. |

On mobile ports (iOS/Android), `Tree` uses one uniform row height configured by
`rowheight` in logical pixels: the default is 44dp on Android and 44pt on iOS.
Per-cell markup `rowheight=` overrides are ignored (they apply only to
`Table`).

```xml
<Tree model="rows" selection="picked" onrowclick="#row_clicked">
    <Column name="Name" weight="2"/>
    <Column name="Value" weight="1"/>
</Tree>
```

The `<Column>` child is declared exactly as under `<Table>`.

> `contextmenu=` (or the legacy `rowmenu=` spelling) on `<Table>` and `<Tree>`
> names a root-level `<ContextMenu id="…">` definition. Right-click works both on
> a row and on empty/outside-row area; the action receives the triggering row in
> `MenuContext`.
