# The RSFusion handbook

RSFusion is a **native look-and-feel** reactive GUI framework for Rust.
For defining the views, it puts an emphasis on the compact XUL-inspired XML dialect - so think of it like a statically-typed compiled dialect of XUL with Angular-like data binding capabilities.

When rendering the widgets, it **actually** uses the underlying OS libraries instead of mocking them: [WinAPI](https://crates.io/crates/winapi) on Windows, [AppKit](https://crates.io/crates/objc2-app-kit) on macOS, and a minimal subset of Qt5 on Linux (which we consider a **lingua franca** tookit of the Linux world UIs, among with GTK).

## Getting started

Let's write a simple greeter app to evaluate the essential rsfusion concepts.
Start a new project with ``cargo new``, create ``./views/mainwindow.xml`` and add one button and one textfield for asking person's name, stacked into a VStack:

```xml
<MainWindow>
   <HStack>
       <TextField model="name" placeholder="Enter name"/>
       <Button onclick="#greet">Greet</Button>
   </HStack>
</MainWindow>
```

In ``./src/main.rs``, tie the view to ``struct GreeterApp``, define ``fn greet()`` that actually greets a person and start the runner. If this resembles you the [Askama](https://crates.io/crates/askama) templates engine - then yes, you're pretty close.

```rust,ignore
use rsfusion::core::{Scalar, View};
use rsfusion::msgbox_info;

#[derive(Default, View)]
#[view(path = "mainwindow.xml")]
struct GreeterApp {
    name: Scalar<String>,
}

impl GreeterApp {
    fn greet(&mut self) {
        msgbox_info!("Hello, {}!", self.name.get());
    }
}

fn main() {
    rsfusion::runner::run(GreeterApp::default());
}
```
Now, just start the app with ``cargo run`` (don't forget about ``cargo add rsfusion``, of course) - and you'll see the main screen.

## Propagating updates

In the previous example, we created a simple static GUI that greets a user with specified username. Now, let's see how the updates can be propagated back from the model into an UI by implementing a counter app.
Define a MainWindow containing a label (pay attention to string interpolation) and a button:

```xml
<MainWindow>
    <VStack>
        <Text>Clicked times: {{ count }}</Text>
        <Button onclick="#increment">Click me</Button>
    </VStack>
</MainWindow>
```

When onclick callback is fired, update the model by using ``counter.set()``:

```rust,ignore
#[derive(Default, View)]
#[view(path = "mainwindow.xml")]
struct CounterApp {
    count: Scalar<u32>,
}

impl CounterApp {
    fn increment(&mut self) {
        self.count.set(*self.count.get() + 1); // or simply self.count.update(|x| x + 1)
    }
}

fn main() {
    rsfusion::runner::run(CounterApp::default());
}
```

Now, start that example with ``cargo run`` and try clicking the button - you'll see how the label automatically updated.

**RSFusion** also can do interpolation for the most of supported XML attributes provided the following conditions are met:

* Ropes (e.g. ``myarg="{{ first_name }} {{ last_name }}"``) are only supported for String attributes
* For non-String attributes, interpolated args should look exactly like ``myarg="{{ my_value }}"``
* Attribute type should match exactly

Failure to comply with any of this rules results in a compilation error.

### Dealing with collections

For collections, the things are also pretty straightforward:

```xml
<MainWindow>
<Table>
    <Header>
        <Column>Name</Column>
        <Column>Age</Column>
    </Header>
    <Row repeat="row in rows">
        <Cell>{{ row.name }}</Cell>
        <Cell>{{ row.age }}</Cell>
    </Row>
</Table>
</MainWindow>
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

---

## Dynamic UI

### `if="field"` — conditional

Renders the element only when a boolean field is true. When that field changes, the
element is shown or hidden in place.

```xml
<Text if="logged_in">Welcome back!</Text>
<Button if="busy" onclick="#cancel">Cancel</Button>
```

`if=` takes a **field name**, not an arbitrary expression. To negate or combine
conditions, keep a boolean field up to date in Rust.

### Lists

Any visual element accepts `repeat="item in field"`. The element is rendered
once per item in a supported `Collection<T>` or `Scalar<Vec<T>>` field — for
example `Collection<String>`:

```xml
<VStack>
    <Text repeat="item in items">{{ item }}</Text>
</VStack>
```

The loop variable is visible in `{{ … }}` text, string attributes, and nested
repeats (an inner variable may shadow an outer one):

```xml
<HStack repeat="row in rows" spacing="4">
    <Text repeat="col in cols">{{ row }}:{{ col }}</Text>
</HStack>
```

A repeated element may also be a compound widget. Interpolated loop values in
its attributes are evaluated for each item at mount time:

```xml
<crate::Labeled repeat="item in items" title="{{ item }}"/>
```

In a compound widget's attributes, only loop variables are interpolated this
way; other `{{ field }}` values remain literal as before.

Changing the source field rebuilds the repeated subtree: old nodes are destroyed
and new ones created, using the same backend messages as any other relation. The
source is a bare field name, not an expression. A loop variable may also name a
field of the item, as in `{{ row.name }}`; table rows use the same spelling for
typed attributes such as `progress="{{ row.load }}"`. The generated repeat
container is a `VStack`, so repeat a container element when the items need a
different arrangement. The relation-level `Ui::repeat` API
remains available for lists built directly in Rust; see
`examples/repeat_no_macro.rs`.

A `<Table>` whose `<Row>` repeats over a collection is the usual choice when
each row is a small set of cells; a `<ListBox>` suits a flat list of strings.

---

## Events and input

### Handlers

Handlers are methods on your view struct, referenced from the XML with a leading
`#`. They take `&mut self` and mutate fields directly:

```xml
<Button onclick="#save">Save</Button>
<Button onclick="#remove_first">Remove first</Button>
```

`TextField`/`TextArea`/`RichTextArea`/`ComboBox` and the numeric editors fire
`onchange` as the user edits. Table row callbacks receive the row index;
`onheaderclick` receives the column index.

### Keyboard shortcuts

Declared as a non-visual `<Shortcuts>` block:

```xml
<Shortcuts>
    <Shortcut key="Q" mods="Ctrl" action="#quit"/>
    <Shortcut key="F"             action="#find"/>
    <Shortcut key="Escape"        action="#cancel"/>
</Shortcuts>
```

`key` is a character or a named key (`Escape`, `Enter`, `F1`…`F12`, arrows, etc.);
`mods` is optional (`Ctrl`, `Shift`, `Alt`, combinable with `|`).

### Menu bars, toolbars and tray icons

A top menu bar uses `<MenuBar>` with nested `<Menu label="…">`:

```xml
<MenuBar>
    <Menu label="File">
        <MenuItem label="Open" action="open"/>
        <MenuItem label="Quit" action="quit"/>
    </Menu>
</MenuBar>
```

A toolbar and a tray icon reuse the same menu-entry vocabulary:

```xml
<ToolBar label="Main" position="top">
    <MenuItem label="Open" action="open" tooltip="Open a file"/>
    <Separator/>
    <MenuItem label="Toggle" action="toggle" checked="true"/>
</ToolBar>

<TrayIcon icon="icons/app.png" tooltip="My app">
    <MenuItem label="Show" action="show"/>
    <Separator/>
    <MenuItem label="Quit" action="quit"/>
</TrayIcon>
```

Any view using a `<MenuBar>`, `<ToolBar>` or `<TrayIcon>` must implement the
action handler:

```rust,ignore
impl App {
    fn handle_menu_action(&mut self, action: &str) {
        match action {
            "quit" => rsfusion::runner::request_quit(),
            "open" => self.open(),
            other => eprintln!("unknown action: {other}"),
        }
    }
}
```

`<MenuItem>` accepts `label`, `action`, `icon`, `tooltip`, `shortcut` and
`checked`. `<Separator/>` draws a divider. `<Menu>` nests further submenus.

> **Mnemonics:** a literal `&` in a label is written `&amp;` in XML — e.g.
> `label="&amp;New"` for an Alt-N mnemonic.

---

## Standard dialogs

The toolkit ships ready-made dialogs for common tasks: text and number input,
colour and font pickers, file choosers, message boxes and progress windows.
They are opened by calling a function and use the platform's native dialog
where one exists.

### Native input dialogs — `rsfusion::inputdialog`

These map to `QInputDialog` on Qt5 and have native equivalents on the other
ports. All return `None` when cancelled.

| Function | Returns | Notes |
|---|---|---|
| `text(title, label, initial, password)` | `Option<String>` | One line of text; `password` masks the echo. |
| `int(title, label, initial, min, max, step)` | `Option<i64>` | Integer in the inclusive range. |
| `double(title, label, initial, min, max, decimals)` | `Option<f64>` | Floating-point value. |
| `item(title, label, items, current, editable)` | `Option<usize>` | Index of the chosen item; `editable` allows typing a new value. |

```rust,ignore
if let Some(text) = rsfusion::inputdialog::text("Your name", "Name:", "", false) {
    self.name.set(text);
}

if let Some(index) = rsfusion::inputdialog::item(
    "Pick one", "Choice:", &items, 0, false,
) {
    self.status.set(items[index].clone());
}
```

Platform widgets: Qt5 `QInputDialog`; Win32 a custom modal prompt window with
stock `STATIC`, `EDIT`, `COMBOBOX` and `BUTTON` controls; AppKit an `NSAlert`
with an accessory `NSTextField`, `NSStepper`, `NSPopUpButton` or `NSComboBox`.

### Colour dialog — `rsfusion::colordialog`

```rust,ignore
if let Some(color) = rsfusion::colordialog::pick(rsfusion::types::Color::Inherit) {
    self.color.set(color);
}
```

`pick(initial) -> Option<Color>` opens the native chooser seeded with `initial`.
`show(initial)` is an alias. `Color::Inherit` has no concrete value and is seeded
as black on Qt5 and AppKit.

Platform widgets: Qt5 `QColorDialog`; Win32 `ChooseColorW`; AppKit a modal
`NSAlert` with an `NSColorWell` (which can open the shared `NSColorPanel`).

### Font dialog — `rsfusion::fontdialog`

```rust,ignore
let chosen = rsfusion::fontdialog::pick(rsfusion::types::Font {
    family: "Sans Serif".into(),
    point_size: 12,
    ..Default::default()
});
```

`pick(initial) -> Option<Font>`; `show(initial)` is an alias. The returned
[`Font`](crate::types::Font) carries `family`, `point_size`, `bold`, `italic`,
`underline` and `strikeout`.

Platform widgets: Qt5 `QFontDialog`; Win32 `ChooseFontW`; AppKit a modal
`NSAlert` with a font-family list, size field and style checkboxes backed by
`NSFontManager`.

### File dialogs — `rsfusion::filedialog`

| Function | Returns |
|---|---|
| `open_file(title, filter)` | `Option<PathBuf>` |
| `save_file(title, filter)` | `Option<PathBuf>` |
| `pick_directory(title)` | `Option<PathBuf>` |

```rust,ignore
use rsfusion::filedialog;

if let Some(path) = filedialog::open_file(
    "Open a file",
    "Text files (*.txt);;All files (*)",
) {
    self.load(path);
}
```

The filter is the customary Qt-style string with `;;`-separated groups. Qt5
passes it to `QFileDialog`; Win32 translates it to an `OPENFILENAMEW` filter;
AppKit extracts the `*.ext` patterns and sets the panel's allowed file types.

Platform widgets: Qt5 `QFileDialog`; Win32 `GetOpenFileNameW`/
`GetSaveFileNameW`/`SHBrowseForFolderW`; AppKit `NSOpenPanel`/`NSSavePanel`.

### Message boxes — `rsfusion::msgbox`

```rust,ignore
use rsfusion::ports::MsgBoxKind;

rsfusion::msgbox::show(
    MsgBoxKind::Error,
    "Connection failed",
    "The server did not respond.",
);

if rsfusion::msgbox::confirm("Delete?", "This cannot be undone.") {
    // the user chose Yes
}
```

`MsgBoxKind` has the variants `Info`, `Warning` and `Error`. Convenience
macros are available: `msgbox_error!`, `msgbox_warning!`, `msgbox_info!` and
`msgbox_confirm!`.

Platform widgets: Qt5 `QMessageBox` (`information`/`warning`/`critical`/
`question`); Win32 `MessageBoxW`; AppKit `NSAlert`.

### Progress dialog — `rsfusion::ProgressDialog`

A modeless progress window. Open it, update it, and poll for cancellation; drop
it (or call `close`) to remove it.

```rust,ignore
use rsfusion::ProgressDialog;

let mut progress = ProgressDialog::open("Copying", "Copying files…", 0, 100, true);
for i in 0..=100 {
    if progress.was_cancelled() {
        break;
    }
    progress.set_value(i);
}
let cancelled = progress.close();
```

| Method | Purpose |
|---|---|
| `open(title, label, min, max, cancelable)` | Create and show the dialog. |
| `set_value(value)` | Move the bar. |
| `set_label(label)` | Replace the descriptive label. |
| `was_cancelled()` | Whether the user pressed Cancel or closed the window. |
| `close()` | Close the dialog and return whether it was cancelled. |

Dropping the handle closes the dialog. The operation driving it should yield
regularly: the Qt5 and AppKit implementations pump their native event queues
from `set_value`, while Win32 updates the control directly and handles input
through the normal message loop.

Platform widgets: Qt5 `QProgressDialog`; Win32 a custom modeless window with a
`PROGRESS_CLASSW` bar; AppKit an `NSWindow` with an `NSProgressIndicator`.

### Dialog platform summary

| Dialog | Qt5 | Win32 | AppKit |
|---|---|---|---|
| Text/int/double/item input | `QInputDialog` | custom prompt with stock controls | `NSAlert` + accessory controls |
| Colour | `QColorDialog` | `ChooseColorW` | `NSAlert` + `NSColorWell` |
| Font | `QFontDialog` | `ChooseFontW` | `NSAlert` + `NSFontManager` controls |
| File open/save/directory | `QFileDialog` | `GetOpenFileNameW` / `GetSaveFileNameW` / `SHBrowseForFolderW` | `NSOpenPanel` / `NSSavePanel` |
| Message/confirm | `QMessageBox` | `MessageBoxW` | `NSAlert` |
| Progress | `QProgressDialog` | custom window + `PROGRESS_CLASSW` | `NSWindow` + `NSProgressIndicator` |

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
[`dialog_cancel`](crate::dialog_cancel). Escape and the window manager's close
button cancel the dialog without needing a handler. The `default` attribute on
a button marks it as the Enter-activated button.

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
`NSWindow` + `runModalForWindow:`.

---

## Compound widgets

A **compound widget** has its own XML template and is assembled from ordinary
built-in widgets. Its `#[prop]` fields are the attributes of the custom tag,
and `#[children]` is the slot for caller-provided children.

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

`<Children/>` is where the caller's children are spliced. It has no attributes
and creates no node. It is optional: a compound widget whose template has no
`<Children/>` simply takes no children.
A component template is content, not a window: its root is a container or leaf
widget such as `<VStack>`, not `<MainWindow>`/`<Dialog>`.

> **Current limitation.** The derive and XML frontend accept `#[children]` and
> `<Children/>`, but the generated component build does not yet splice the
> caller's children into the template. Until that is wired, the
> `<Text>Child A</Text>` in the example above is not mounted. Pass child content
> through a prop, or place it as a sibling of the component in the parent
> template.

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
[`SelRange`](crate::types::SelRange) and `Scalar<T>` are supported. Layout
attributes (`width`, `height`, `hstretch`, `if`, …) are consumed by the layout
system, not by the widget's `#[prop]` fields.

The canvas API is deliberately small and portable:

| Method | Draws |
|---|---|
| `clear(color)` | Fill the whole canvas. |
| `set_color(color)` / `set_fill(color)` | Set the stroke/fill colour. |
| `set_stroke_width(w)` | Set the line width. |
| `draw_line(x1, y1, x2, y2)` | A line. |
| `draw_rect(x, y, w, h)` / `fill_rect(…)` | A rectangle outline / filled rectangle. |
| `draw_ellipse(x, y, w, h)` / `fill_ellipse(…)` | An ellipse outline / filled ellipse. |
| `draw_text(x, y, text)` | Text at the given baseline position. |
| `measure_text(text)` | A platform-independent size estimate. |

`Canvas::width()` and `Canvas::height()` are the size the widget is drawn at:
the declared `width`/`height` attributes when present, otherwise the values
from `size()`. The widget is repainted during update passes.

The `SelfDrawn` trait also declares `on_mouse_down`, `on_mouse_up`,
`on_mouse_move`, `on_mouse_enter` and `on_mouse_leave`. They are reserved hooks;
the current native ports do not yet dispatch mouse events into them. Use a
built-in button or a native widget when you need click handling today.

The same widget can be mounted directly in relation-level code:

```rust,ignore
ui.self_drawn(BarWidget { color: Color::Red })
    .width(200)
    .height(30);
```

---

## Other UI services

File and message dialogs are covered under [Standard dialogs](#standard-dialogs).

### Clipboard — `rsfusion::clipboard`

```rust,ignore
rsfusion::clipboard::set_text("copied!");

if let Some(text) = rsfusion::clipboard::get_text() {
    println!("clipboard: {text}");
}
```

`get_text()` returns `None` when the clipboard is unavailable or contains no text.

### Icons and images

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

An element with `hstretch`/`vstretch` absorbs leftover space on that axis. There
are no numeric stretch weights. `<Spacer/>` is an empty, horizontally-expanding
element — perfect for pushing a toolbar's buttons to the right:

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

---

# Widget reference

This is the exhaustive lookup for the XML vocabulary: each tag, its
attributes, and the native widget the Qt5, Win32 and AppKit ports create.
Visual tags open with their native counterpart on Windows, macOS and
Linux/Qt5. The tutorial sections above explain the reactive model; this part
is for finding the exact spelling.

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
| `default` | `bool` | Marks the dialog's Enter-activated button where the platform supports a native default. |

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
| `href` | `string` | Destination URL. The current XML frontend takes this as a literal, not a binding. |

```xml
<Hyperlink href="https://example.com/docs">Documentation</Hyperlink>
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

    <Shortcuts>
        <Shortcut key="Q" mods="Ctrl" action="#quit"/>
    </Shortcuts>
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
declarations. Any view using them must implement:

```rust,ignore
impl App {
    fn handle_menu_action(&mut self, action: &str) {
        match action {
            "quit" => rsfusion::runner::request_quit(),
            other => eprintln!("unknown action: {other}"),
        }
    }
}
```

A native menu bar. It has no attributes; its children are `<Menu>` entries.

```xml
<MenuBar>
    <Menu label="File">
        <MenuItem label="Open" action="open" shortcut="Ctrl+O"/>
        <MenuItem label="Quit" action="quit" shortcut="Ctrl+Q"/>
    </Menu>
    <Menu label="Help">
        <MenuItem label="About" action="about"/>
    </Menu>
</MenuBar>
```

## MenuItem

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> MENUITEM / toolbar BUTTON | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSMenuItem / NSToolbarItem | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QAction

One leaf action in a menu, toolbar or tray menu.

| Attribute | Type | Notes |
|---|---|---|
| `label` | `string` | Item text (required by the XML frontend). |
| `action` | `string` (literal) | Action name passed to `handle_menu_action`. |
| `icon` | embedded path | Optional icon. |
| `tooltip` | `string` | Hover help for toolbar/tray entries. |
| `shortcut` | `string` | Display/activation shortcut text, for example `Ctrl+O`. |
| `checked` | `bool` | Make the entry checkable with this initial state. |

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

## Separator

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> menu separator / STATIC | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSMenuItem separator / NSToolbarSpaceItemIdentifier | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QMenu / QToolBar separator

A divider between menu, toolbar or tray entries. It has no attributes.

## Shortcuts

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> ACCEL | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSEvent monitor | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QShortcut

A root-level container for keyboard shortcuts. It has no attributes; its
children are `<Shortcut>` entries.

**Shortcut**

One keyboard shortcut.

| Attribute | Type | Notes |
|---|---|---|
| `key` | `string` | A single character, or one of `Delete`, `Escape`/`Esc`, `Enter`/`Return`, `Tab`, `Backspace`, `Insert`, `Home`, `End`, `PageUp`/`PgUp`, `PageDown`/`PgDown`, `Left`, `Right`, `Up`, `Down`, `F1`–`F12`. |
| `mods` | `string` | Empty, or `Ctrl`, `Shift`, `Alt`, or a pipe-separated combination. |
| `action` | `#method` | The handler to call; the leading `#` is required in XML. |

```xml
<Shortcuts>
    <Shortcut key="Q" mods="Ctrl" action="#quit"/>
    <Shortcut key="S" mods="Ctrl|Shift" action="#save_as"/>
    <Shortcut key="F" action="#find"/>
    <Shortcut key="Escape" action="#cancel"/>
</Shortcuts>
```

On macOS, `Ctrl` means the Command key (the same translation Qt applies).
The handler takes `&mut self` and no arguments; it is not routed through
`handle_shortcut`.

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
| `rowmenu` | `string` (literal) | Id of a menu to show on a row right-click. |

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
| `onchange` | `#method` | Runs after the edited text has been written into the model. |

```xml
<TextField model="name" placeholder="Your name" onchange="#validate"/>
<TextField model="password" password/>
```

## TimePicker

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> SysDateTimePick32 | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSDatePicker | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QTimeEdit

A time field. The model is an `hh:mm:ss` string.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<String>`) | The time, two-way. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |

## ToolBar

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> custom child window | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSToolbar | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QToolBar

A native toolbar at the root of a view.

| Attribute | Type | Notes |
|---|---|---|
| `label` | `string` | Toolbar title. Default `Toolbar`. |
| `title` | `string` | Original spelling; same meaning as `label`. |
| `icon` | embedded path | Optional toolbar icon. |
| `position` | `top` \| `bottom` \| `left` \| `right` | Qt5 toolbar area. Win32 and AppKit always place it at the top. |
| `hidden` | `bool` | Start hidden. |

Children are `<MenuItem>` and `<Separator>` entries. Actions are routed through
`handle_menu_action`.

## TrayIcon

<img src="https://upload.wikimedia.org/wikipedia/commons/thumb/8/87/Windows_logo_-_2021.svg/40px-Windows_logo_-_2021.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Windows"> Shell_NotifyIconW | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/f/fa/Apple_logo_black.svg/40px-Apple_logo_black.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="macOS"> NSStatusItem | <img src="https://upload.wikimedia.org/wikipedia/commons/thumb/3/35/Tux.svg/40px-Tux.svg.png" height="16" align="absmiddle" style="vertical-align: -2px" alt="Linux"> QSystemTrayIcon

A system-tray/status-bar icon at the root of a view.

| Attribute | Type | Notes |
|---|---|---|
| `icon` | embedded path | Tray icon. |
| `tooltip` | `string` | Hover tooltip. |
| `visible` | `bool` | Start visible; default true. |

Children are `<MenuItem>` and `<Separator>` entries. Actions are routed through
`handle_menu_action`.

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
| `rowmenu` | `string` (literal) | Id of a context menu for row right-clicks. |

```xml
<Tree model="rows" selection="picked" onrowclick="#row_clicked">
    <Column name="Name" weight="2"/>
    <Column name="Value" weight="1"/>
</Tree>
```

The `<Column>` child is declared exactly as under `<Table>`.

> `rowmenu=` on `<Table>` and `<Tree>` names a menu by id. The menu definition
> itself is supplied by the application; the XML frontend does not synthesize
> context menus from it.
