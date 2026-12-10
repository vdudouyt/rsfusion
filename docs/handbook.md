# The rsfusion Handbook

rsfusion is a **native look-and-feel, reactive GUI framework for Rust**. You
describe your window in a small **XML dialect**, back it with a plain Rust struct
whose fields hold reactive state, and rsfusion renders **real native widgets** —
Qt5 on Linux, Win32 on Windows, AppKit on macOS — keeping them in sync with your
state through fine-grained updates.

The programming model borrows the good parts of several toolkits: an XML-first UI
like JavaFX/XUL and reactive `Scalar`/`Collection` wrappers like SwiftUI. You write
*what the UI is*; rsfusion figures out *what to change* when your data changes.

```rust,ignore
use rsfusion::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "counter.xml")]
struct Counter {
    count: Scalar<u32>,
}

impl Counter {
    fn increment(&mut self) {
        self.count.set(*self.count.get() + 1);
    }
}

fn main() {
    rsfusion::runner::run(Counter::default());
}
```

```xml
<!-- views/counter.xml -->
<MainWindow>
    <VStack spacing="30">
        <Text>Clicked times: {{ count }}</Text>
        <Button onclick="#increment">Click me</Button>
    </VStack>
</MainWindow>
```

That is a complete, running application. The rest of this handbook explains every
piece of it and everything else the toolkit offers.

---

## Getting started

### Add the dependency

rsfusion links your system Qt5 (Linux) or uses the native Win32/AppKit
libraries, so you need the platform's development packages installed
(`qtbase5-dev` on Debian/Ubuntu, MinGW-w64 for the Windows GNU toolchain).
Then add the crate to your `Cargo.toml`:

```toml
[dependencies]
rsfusion = "0.1"
```

### The `views/` convention

Every template lives in a **`views/` directory at your crate root** (next to
`Cargo.toml`). A struct is paired with its template by path:

```text
my-app/
├── Cargo.toml
├── src/
│   └── main.rs        // #[view(path = "counter.xml")]
└── views/
    └── counter.xml    // resolved as <crate root>/views/counter.xml
```

The `#[view(path = "…")]` value is always resolved relative to `views/`.

### Write the app

A view is three things that travel together:

1. a **struct** deriving [`View`](crate::core::View), with an attribute pointing at
   its template;
2. an **XML template** in `views/`;
3. an `impl` block with the **handler methods** the template refers to.

```rust,ignore
use rsfusion::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "counter.xml")]
struct Counter {
    count: Scalar<u32>,   // reactive: the UI re-renders when this changes
}

impl Counter {
    // Handlers take `&mut self`. Mutate fields directly.
    fn increment(&mut self) {
        self.count.set(*self.count.get() + 1);
    }
}

fn main() {
    rsfusion::runner::run(Counter::default());
}
```

[`rsfusion::runner::run`](crate::runner::run) creates the platform backend, builds
the window, and enters the event loop. Run it like any binary:

```console
$ cargo run
```

A view attribute can also name a one-shot `prepare` hook:
`#[view(path = "app.xml", prepare = "#prepare")]`. It runs before the template is
mounted, which is the place to size style-dependent state.

---

## How rsfusion works

Understanding three ideas makes everything else fall into place.

**1. A view is a struct plus a template.** The struct holds your data; the XML
template describes the widget tree and refers back to struct fields (`{{ count }}`)
and methods (`onclick="#increment"`). `#[derive(View)]` reads the XML at *compile
time* and generates the code that builds the widget tree.

**2. `view()` runs once.** When the app starts, rsfusion builds the native widget
tree a single time. It does **not** re-run your view or diff a virtual DOM on every
event. Instead, the tree is *retained* and mutated in place.

**3. Updates are fine-grained and reactive.** Reading a `Scalar` inside a `{{ }}`
binding records a dependency; replacing it with `set` marks it changed. After a
handler returns, rsfusion re-evaluates exactly the bindings and regions whose
dependencies changed — nothing else. A `<Text>{{ count }}</Text>` updates its
label; a collection bound to a table resends only the rows the widget needs.

```text
   your struct (data)                 native widgets (Qt5 / Win32 / AppKit)
   ┌───────────────┐   view() once   ┌───────────────────────────┐
   │ count: Scalar │ ──────────────► │  label  "Clicked times: 0" │
   └──────┬────────┘                 │  button "Click me"         │
          │ handler: count.set(…)    └───────────────┬────────────┘
          │  (marks `count` changed)                 │ fine-grained update
          └──────────────────────────────────────────┘ (only the label)
```

The payoff: native performance and appearance, with a declarative,
reactive authoring model and no manual widget wiring.

---

## Views and templates

Each template file has **exactly one root window** — `<MainWindow>` or
`<Dialog>` — containing **exactly one visual child** (usually a layout container)
plus any number of *non-visual* children (`<MenuBar>`, `<ToolBar>`,
`<TrayIcon>`, `<Shortcuts>`, `<mpsc>`, `<Icons>`):

```xml
<MainWindow title="My App" width="640" height="480">
    <VStack spacing="8">
        <!-- ...your UI... -->
    </VStack>

    <Shortcuts>
        <Shortcut key="Q" mods="Ctrl" action="#quit"/>
    </Shortcuts>
</MainWindow>
```

XML comments are ignored. Unknown tags, wrong child types, unsupported attributes
and malformed bindings are **compile errors** — the template is validated when your
crate builds.

A struct field is bound to a widget by the widget's `model` (or a `{{ }}`
expression, or a handler). Fields that the template never references can be plain
Rust values (see [Reactive state](#reactive-state)).

---

## Reactive state

Two wrapper types make a field reactive. Everything the UI *reads* lives in one of
them; everything else can be a plain field.

### `Scalar<T>` — a single reactive value

[`Scalar<T>`](crate::core::Scalar) holds one value plus a dirty flag. `get`
returns a reference, and `set` replaces the value and marks the field changed.

| Method | Purpose |
|---|---|
| `Scalar::new(v)` | Create with an initial value. |
| `scalar.get()` | Read — returns `&T` and records a dependency. |
| `scalar.set(v)` | Replace the value and mark it changed. |
| `scalar.is_dirty()` | Whether the field changed since the last update pass. |
| `scalar.clear_dirty()` | Mark the field clean. |

```rust,ignore
let n = Scalar::new(0u32);

let cur: u32 = *n.get();       // read (deref)
n.set(42);                     // replace
n.set(*n.get() + 1);           // in-place arithmetic
```

`Scalar<T>` implements `Default` when `T: Default` (so `#[derive(Default)]` works).
A `{{ field }}` interpolation formats the inner value with `Display`.

### `Collection<T>` — a reactive list

[`Collection<T>`](crate::core::Collection) is the sequence counterpart of `Scalar`.
It journals per-item changes so a list widget can update only the affected rows
instead of rebuilding the whole list.

| Method | Purpose |
|---|---|
| `Collection::new(vec)` | Create from a `Vec<T>`. |
| `push` / `insert(i, x)` / `remove(i)` | Add/remove items. |
| `update(i, x)` | Replace one item. |
| `set(vec)` / `clear()` | Replace or empty the whole list. |
| `get()` / `len()` / `is_empty()` | Read (records a dependency). |

```rust,ignore
let items = Collection::new(vec!["a".to_string()]);
items.push("b".to_string());
items.update(0, "first".to_string());
let n = items.len();
```

### Plain vs. reactive fields

Handlers receive the **real `&mut self`**, so a field only needs a wrapper if the
UI observes it:

- **Bound to the UI** (shown in `{{ }}`, an `if=`, or a widget's `model`) → use
  `Scalar<T>` or `Collection<T>`.
- **Internal, non-reactive data** the UI never reads directly (a database handle, a
  cache, a counter used only by logic) → a **plain field**. Mutate it normally in
  handlers.

```rust,ignore
#[derive(View)]
#[view(path = "app.xml")]
struct App {
    rows:   Collection<Vec<String>>,  // shown in a <Table> → reactive
    filter: Scalar<String>,           // bound to a <TextField> → reactive
    db:     Database,                 // internal only → plain
    last_query: String,               // internal only → plain
}
```

> **Rule:** a plain field must **not** appear in a `{{ }}`, `if=`, or other
> binding. Bindings track changes through the reactive wrapper's dirty flag; a plain
> field has none, so a binding on it could never update. Anything the template
> reads must be `Scalar`/`Collection`.

### Interpolation and two-way binding

- **`{{ field }}`** interpolates a field into text. Only a bare field name is
  accepted — write `{{ count }}`, not `{{ items.len() }}`. The field's inner value
  must implement `Display`. Literal text around one or more interpolations is
  allowed in string attributes and element text.
- **`model="field"`** two-way-binds an input widget to a `Scalar`/`Collection`
  field: the widget shows the field, and user edits flow back into it.
- **Handlers** are `fn name(&mut self)` methods, referenced as `#name`, invoked on
  the live view. Callback arguments (a row index, an `onchange` value) are supplied
  by the widget, not written in the template.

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

The XML frontend currently has no `repeat=` attribute. Lists can be built with the
relation-level API, which owns a container and rebuilds its children whenever the
collection changes:

```rust,ignore
ui.repeat(
    ITEMS,
    |app| app.items.get().to_vec(),
    |ui, item| {
        ui.text().text(item.clone());
    },
);
```

See `examples/repeat_no_macro.rs` for the complete program. A `<Table>` or
`<ListBox>` bound to a collection is the usual choice when the rows are homogeneous
widgets.

---

## Layout

rsfusion ships its own stacks and grid (no native layout managers are used).

### Containers

| Tag | Lays children out… | Attributes |
|---|---|---|
| `<VStack>` | vertically | `spacing` |
| `<HStack>` | horizontally | `spacing` |
| `<Grid>` | on a row/column grid | `spacing` |
| `<GroupBox>` | vertically, inside a titled frame | `label` (or `title`), `spacing` |
| `<Splitter>` | in resizable panes | `horizontal` |

### Sizing and stretching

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

`<HLine/>` and `<VLine/>` are static dividers.

### Grid placement

Children of a `<Grid>` may specify their cell:

| Attribute | Meaning |
|---|---|
| `row`, `column` | A non-negative integer (bindable). |
| `colspan` | Number of columns to span (default `1`). |

A child with no `row` is auto-placed. Window `margin` (on
`<MainWindow>`/`<Dialog>`) insets the whole content from the window edge.

---

## Widget reference

Each widget is an XML tag. Widgets that hold editable/selected state bind it with
`model="field"`; the bound field's type is noted below. Unless stated, the tag's
text content is its label.

### Text

Static or interpolated label.

```xml
<Text align="center">{{ heading }}</Text>
```

| Attribute | Type | Notes |
|---|---|---|
| `align` | `left` \| `right` \| `center` | Text alignment (bindable). |

### Button

```xml
<Button onclick="#save" icon="icons/save.png" default>Save</Button>
```

| Attribute | Type | Notes |
|---|---|---|
| `onclick` | `#method` | Handler to invoke. |
| `icon` | embedded icon path | `icons/save.png` or another embedded file. |
| `flat` | flag / bindable bool | Frameless until hovered. |
| `iconsize` | int (bindable) | Square pixel size for the icon. |
| `down` | flag / bindable bool | Show pressed, as an open tab does. |
| `tooltip` | string (bindable) | Hover help. |
| `default` | flag / bindable bool | The dialog's Enter-fired default button. |

### TextField — bound `Scalar<String>`

Single-line text input.

| Attribute | Type | Notes |
|---|---|---|
| `model` | field | The bound `Scalar<String>`. |
| `placeholder` | string (bindable) | Hint text. |
| `leadingicon` | embedded icon path (bindable) | Search/filter magnifier. |
| `password` | flag / bindable bool | Masked echo. |
| `selrange` | `all` \| `none` \| `start..end` (bindable) | Text shown selected. |
| `fgcolor`, `bgcolor` | colour (bindable) | Named colour (see below) or `#rrggbb`. |
| `onchange` | `#method` | Called as the user types. |

```xml
<TextField model="name" placeholder="Your name" onchange="#validate"/>
```

### TextArea — bound `Scalar<String>`

Multi-line plain-text input. `model`, `placeholder` (bindable), `fgcolor`,
`bgcolor`, `onchange`. The whole buffer is synced on every keystroke; keep
megabyte-scale documents out of a bound `TextArea`.

### RichTextArea / Editor — bound `Scalar<String>`

A rich-text editor. Unlike `TextArea` (plain text), its contents are HTML, so it
can carry formatting, links and embedded images. Same attributes as `TextArea`.
`<Editor>` is an alias.

### ComboBox — bound `Scalar<String>`

Drop-down. `model`; options are `<Option>` children (label = text). Also accepts
`fgcolor`/`bgcolor` and `onchange`.

```xml
<ComboBox model="protocol">
    <Option>SSH</Option>
    <Option>FTP</Option>
</ComboBox>
```

### CheckBox — bound `Scalar<bool>`

`model`; label = text content. Optional `icon`.

```xml
<CheckBox model="verbose">Verbose output</CheckBox>
```

### RadioButton — bound `Scalar<String>`

Exclusive group: several radios share one `model`; each has a distinct `value`.

```xml
<RadioButton model="proto" value="ssh">SSH</RadioButton>
<RadioButton model="proto" value="ftp">FTP</RadioButton>
```

### Slider / SpinBox — bound `Scalar<i64>`

`model`, `min` / `max` (bindable `i64`, default `0` / `100`). `SpinBox` also
accepts `fgcolor`/`bgcolor`.

```xml
<Slider  model="volume" min="0" max="100"/>
<SpinBox model="count"  min="0" max="99"/>
```

### DoubleSpinBox — bound `Scalar<f64>`

Floating-point spin box: `model`, `min` / `max` (bindable `f64`), `decimals`
(bindable), `fgcolor`/`bgcolor`, `onchange`.

```xml
<DoubleSpinBox model="ratio" min="0.5" max="2.5" decimals="3"/>
```

### ScrollBar — bound `Scalar<i64>`

A standalone scroll bar: `model`, `min`, `max`, `pagestep`, `horizontal`,
`fgcolor`/`bgcolor`, `onchange`.

### ProgressBar

A progress indicator, 0–100. It is one-way: use `progress="{{ field }}"`, not
`model=`.

```xml
<ProgressBar progress="{{ load }}"/>
```

`textvisible` (bindable bool) controls the percentage text.

### DatePicker / TimePicker — bound `Scalar<String>`

Date fields holding an ISO `yyyy-mm-dd` (DatePicker) or `hh:mm:ss` (TimePicker)
string. `model`, `fgcolor`/`bgcolor`; TimePicker also accepts `onchange`.

### TabBar and TabBox

`<TabBar model="tab">` is a bare tab strip; its `<Tab>` children are labels:

```xml
<TabBar model="tab">
    <Tab>General</Tab>
    <Tab>Advanced</Tab>
</TabBar>
```

`<TabBox model="active">` is the usual page container. Each `<Tab label="…">`
holds the page's child widgets:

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

The bound field is an integer index (`Scalar<usize>` is typical).

### ListBox — bound to a list

`model` names the item list (`Collection<String>` or `Scalar<Vec<String>>`).
Optional `selection=` names a separate field that receives the selected row(s).
`fgcolor`/`bgcolor` are accepted.

### Table — bound `Collection<Vec<String>>`

A multi-column, sortable, selectable table. Rows are `Vec<String>` (one string per
column); columns are declared with `<Column>` children.

| Attribute | Notes |
|---|---|
| `model` | `Collection<Vec<String>>` of rows. |
| `onrowclick` / `onrowdoubleclick` / `onrowrightclick` | Handlers; receive the row index. |
| `onheaderclick` | Handler for column-header clicks (sorting). |
| `selection` | Field for the current multi-selection (`Scalar<Vec<usize>>`). |
| `header`, `showgrid`, `wordwrap`, `noselection` | Bindable booleans. |
| `scrollbar` | Bindable boolean; `false` hides the vertical scrollbar. Omit for the default (shown). |
| `rowheight` | Bindable row height. |
| `fgcolor`, `bgcolor` | Colours. |

`<Column name="…" weight="…" width="…" align="…"/>` — `name` is the header;
`weight` shares the table's width; `width` pins pixels. `align` applies to the
header and cells.

Individual cells can contain native widgets with `<Cell>`; the cell's content is
built like any other subtree:

```xml
<Table model="rows" selection="picked" onrowclick="#row_clicked">
    <Column name="Name" weight="3"/>
    <Column name="Size" weight="1"/>
    <Column name="Load" weight="2"/>
    <Cell row="0" column="2"><ProgressBar progress="{{ load0 }}"/></Cell>
    <Cell row="1" column="2"><ProgressBar progress="{{ load1 }}"/></Cell>
</Table>
```

### Tree — bound to a list

A hierarchical table. Each row is `[depth, cell, cell, …]`: `depth` is the
zero-based nesting level, and the remaining cells are the columns' text. The root
rows are depth 0; a row at depth `n + 1` becomes a child of the most recent row at
depth `n`. Same selection/callback attributes as `<Table>`.

```xml
<Tree model="rows" selection="picked" onrowclick="#row_clicked">
    <Column name="Name" weight="2"/>
    <Column name="Value" weight="1"/>
</Tree>
```

### Image — bound `Scalar<String>`

Shows a file icon by path: `model` names a `Scalar<String>` holding the path. The
path must be embedded by the view macro (see [Icons and images](#icons-and-images)).

```xml
<Image model="picture"/>
```

### Hyperlink

```xml
<Hyperlink href="https://example.com">Documentation</Hyperlink>
```

`href` is the destination; the link text is the element's content and may be
interpolated.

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

## Dialogs

A dialog is just another view (a struct + a `<Dialog>` template). Open it modally
with [`run_dialog`](crate::run_dialog); it runs a nested event loop and returns the
dialog's **state** by value on accept, or `None` on cancel:

```rust,ignore
fn edit(&mut self) {
    if let Some(done) = rsfusion::run_dialog(EditDialog::for_record(&rec)) {
        let updated = done.to_record();   // read state off the returned controller
        self.db.save(&updated);
        self.refresh();
    }
    // else: the user cancelled
}
```

Inside the dialog's own handlers, call `rsfusion::dialog_accept()` or
`rsfusion::dialog_cancel()` (typically from OK / Cancel buttons):

```rust,ignore
use rsfusion::dialog::{dialog_accept, dialog_cancel};

impl EditDialog {
    fn save(&mut self)   { dialog_accept(); }
    fn cancel(&mut self) { dialog_cancel(); }
}
```

**Seeding** a dialog with initial values is just a constructor that builds it with
non-default `Scalar`s (e.g. `EditDialog::for_record(&rec)`); the bound inputs show
those values. `rsfusion::current_window_handle()` returns the active window handle
when a native API needs it.

The crate also ships ready-made native dialogs:

- `rsfusion::inputdialog::{text, int, double, item}` — `QInputDialog` modes.
- `rsfusion::colordialog::pick(initial)` — native colour chooser.
- `rsfusion::fontdialog::pick(initial)` — native font chooser.
- `rsfusion::ProgressDialog` — a cancellable progress dialog.

---

## Windows

`<MainWindow>` and `<Dialog>` are identical except a `<Dialog>` is modal and
defaults to non-resizable.

| Attribute | Type | Notes |
|---|---|---|
| `title` | string (bindable) | Window title; live-updates if it contains `{{ }}`. |
| `width`, `height` | int | Initial size. |
| `minwidth`, `minheight` | int | Minimum size. |
| `resizable` | flag | Default: true for `MainWindow`, false for `Dialog`. |
| `margin` | int | Content inset on all sides. |
| `icon` | embedded icon path | Window/taskbar icon. |
| `oninit` | `#method` | Runs once, after the window is on screen. |

```xml
<MainWindow title="Editing {{ filename }}" width="800" height="600" margin="12"
            oninit="#ready">
    …
</MainWindow>
```

---

## Background work (mpsc)

To update the UI from a worker thread, use [`rsfusion::mpsc`](crate::mpsc). Store a
`Receiver<T>` on your view and bind it with a non-visual `<mpsc>` element; the
runner drains messages on the UI thread and calls your handler for each.

```xml
<mpsc name="progress" onmessage="#on_progress"/>
```

```rust,ignore
use rsfusion::mpsc::{self, Receiver};

#[derive(View)]
#[view(path = "app.xml")]
struct App {
    percent: Scalar<i32>,
    progress: Receiver<i32>,   // bound by <mpsc name="progress" …>
}

impl App {
    fn on_progress(&mut self, value: i32) {
        self.percent.set(value);
    }
}

fn main() {
    let (tx, rx) = mpsc::channel::<i32>();
    std::thread::spawn(move || {
        for p in (0..=100).step_by(10) {
            tx.send(p).ok();                  // wakes the UI loop
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    });
    rsfusion::runner::run(App { percent: Scalar::new(0), progress: rx });
}
```

`Sender<T>` is `Send + Clone` — hand clones to threads. `Receiver<T>` stays on the
UI thread as a view field. `onmessage` takes exactly one argument (the message).

---

## Custom widgets

A self-drawn widget implements the `SelfDrawn` trait and is used in XML by its
qualified Rust path:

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
    fn size(&self) -> (i32, i32) { (200, 30) }

    fn draw(&mut self, c: &mut Canvas) {
        c.clear(Color::White);
        c.set_fill(self.color);
        c.fill_rect(2, 2, c.width() - 4, c.height() - 4);
    }
}
```

```xml
<crate::BarWidget color="red" width="200" height="30"/>
```

A compound widget has its own template and `#[prop]` / `#[children]` fields:

```rust,ignore
#[derive(Default, Widget)]
#[widget(path = "labeled.xml")]
struct Labeled {
    #[prop] title: Scalar<String>,
    #[children] children: Children,
}
```

Its template uses `<Children/>` where the caller's children should land, and the
parent view uses `<crate::Labeled title="First"><Text>Child A</Text></crate::Labeled>`.

---

## Other UI services

### File dialogs — `rsfusion::filedialog`

```rust,ignore
use rsfusion::filedialog;

if let Some(path) = filedialog::open_file(
    "Open a file",
    "Text files (*.txt);;All files (*)",   // Qt-style filter
) {
    // …
}
```

Also `filedialog::save_file(title, filter)` and
`filedialog::pick_directory(title)`.

### Message boxes — `rsfusion::msgbox`

```rust,ignore
rsfusion::msgbox::show(rsfusion::MsgBoxKind::Error, "Failed", "Could not connect");
if rsfusion::msgbox::confirm("Delete?", "This cannot be undone.") {
    // user chose Yes
}
```

`format!`-style macros are also available: `msgbox_error!`, `msgbox_warning!`,
`msgbox_info!`, `msgbox_confirm!`.

### Clipboard — `rsfusion::clipboard`

```rust,ignore
rsfusion::clipboard::set_text("copied!");
```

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

## Testing

There is no Selenium-style driver. Headless tests use the dummy backend and the
public update helpers, which drive the same tree the native ports receive:

```rust,ignore
use rsfusion::core::View;
use rsfusion::decl::Declarative;
use rsfusion::ports::dummy::DummyBackend;
use rsfusion::runner::{click_public, run_update_pass_public, write_back_public};
use rsfusion::runner::IntoView;
use rsfusion::types::{PropKind, PropValue};

let mut view = IntoView::into_view(App::default());
let mut tree = view.view();
run_update_pass_public(&mut view, &mut tree);

// Report a selection the way a backend would:
let table = /* the EltId of the <Table> */;
write_back_public(
    &mut view,
    &mut tree,
    table,
    PropKind::Selection,
    PropValue::Selection(vec![1]),
);
```

`DummyBackend` records nodes and properties, and can fire events into the tree.
See the `tests/` directory for complete examples.

---

## Platform notes

- **Native widgets.** rsfusion renders real `QWidget`s (Qt5, Linux), `HWND`s
  (Win32, Windows) and AppKit views (macOS), including native theming, fonts and
  dialogs.
- **Dynamic linking.** The platform toolkit (Qt5) is linked dynamically against the
  system libraries — rsfusion never vendors or bundles Qt.
- **Windows build.** The Win32 port targets the GNU toolchain; `build.rs` archives
  `rsfusion.manifest` with `windres` and links it into every binary that uses
  rsfusion, activating Common Controls 6.0 and PerMonitorV2 DPI awareness without
  client code having to embed a manifest.
- **One `view()`, fine-grained updates.** The widget tree is built once and mutated
  in place; there is no per-event re-render. This keeps updates cheap and the UI
  responsive even for large windows.

---

## Appendix

### All tags

**Windows:** `MainWindow`, `Dialog`.
**Containers:** `VStack`, `HStack`, `Grid`, `GroupBox`, `Splitter`, `Spacer`,
`HLine`, `VLine`.
**Widgets:** `Text`, `Button`, `TextField`, `TextArea`, `RichTextArea` /
`Editor`, `Table` (+`Column`, `Cell`), `Tree` (+`Column`, `Cell`), `ComboBox`
(+`Option`), `CheckBox`, `RadioButton`, `Slider`, `SpinBox`, `DoubleSpinBox`,
`ScrollBar`, `DatePicker`, `TimePicker`, `ProgressBar`, `TabBar` (+`Tab`),
`TabBox` (+`Tab`), `ListBox`, `Image`, `Hyperlink`.
**Non-visual:** `MenuBar` (+`Menu`, `MenuItem`, `Separator`), `ToolBar`,
`TrayIcon`, `Shortcuts` (+`Shortcut`), `mpsc`, `Icons` (+`Icon`), `Children`.

The built-in tag structs are also listed in the [`widgets`](crate::widgets) module.

### Which attributes accept `{{ }}`

- **String ropes** (surrounding text + multiple `{{ }}` allowed): `title`, `label`,
  `placeholder`, `tooltip`, `icon`, `leadingicon`, `align`, and element text.
- **Typed** (must be the pure form `attr="{{ field }}"`, nothing around it):
  `width`, `height`, `min`, `max`, `progress`, `password`, `selrange`, `fgcolor`,
  `bgcolor`, `flat`, `iconsize`, `down`, `showgrid`, `wordwrap`, `header`,
  `noselection`, `scrollbar`, `textvisible`, `rowheight`, `decimals`, `horizontal`,
  `pagestep`,
  `row`, `column`.
- Everything else (including `model`, `selection`, `if`, `spacing`, `colspan`,
  `fixed-align`, `hstretch`, `vstretch`, `resizable`, `margin`, `minwidth`,
  `minheight`, `href`, and handler names) is **not** bindable.

### `Scalar` & `Collection` cheat sheet

```rust,ignore
// Scalar<T>
let s = Scalar::new(v);
s.get();  s.set(v);  s.is_dirty();  s.clear_dirty();

// Collection<T>
let c = Collection::new(vec![]);
c.push(x); c.insert(i, x); c.remove(i);
c.update(i, x); c.set(vec![]); c.clear();
c.get(); c.len(); c.is_empty();
```

### XML gotchas

- A literal `&` in an attribute must be `&amp;` (and `<`/`>` are `&lt;`/`&gt;`).
- Typed bindings must be the *pure* form: `min="{{ lo }}"` is valid;
  `min=" {{ x }} "` or `min="x {{ y }}"` is a compile error.
- Bare boolean attributes are allowed: `<Button default>`,
  `<TextField password>`, `<HStack hstretch>`.
- `if=` names a boolean field; it is not an expression.
- There is no `repeat=` in XML; build lists with the `Ui::repeat` Rust API.
- Every template has one root window with exactly one visual child.
