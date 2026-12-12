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
piece of it and everything else the toolkit offers. The widget reference below
also lists every tag's attributes and the native widget each port creates.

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
source is a bare field name, not an expression. Loop variables are for text and
string interpolation; typed/numeric attributes continue to bind view fields.
The generated repeat container is a `VStack`, so repeat a container element when
the items need a different arrangement. The relation-level `Ui::repeat` API
remains available for lists built directly in Rust; see
`examples/repeat_no_macro.rs`.

A `<Table>` or `<ListBox>` bound to a collection is the usual choice when the
rows are homogeneous widgets.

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

This is the exhaustive lookup for the XML vocabulary: each tag, its
attributes, and the native widget the Qt5, Win32 and AppKit ports create.
The tutorial sections above explain the reactive model; this part is for
finding the exact spelling.

### Tag and attribute conventions

**Platforms.** The three ports are named after the toolkit they use:

| Port | Platform | Native toolkit |
|---|---|---|
| Qt5 | Linux | A minimal FFI subset of Qt 5 (`QWidget` and friends) |
| Win32 | Windows | User32, GDI and the common controls |
| AppKit | macOS | `NSView` and the rest of AppKit |

**Attribute types.** The tables use the following shorthand:

| Type | Meaning |
|---|---|
| `string` | Text. A string attribute may contain `{{ field }}` interpolations. |
| `int` | A decimal integer. Some accept the typed form `attr="{{ field }}"`. |
| `bool` | A bare attribute (`<Button default>`), `true`/`false`, or `1`/`0`. |
| `color` | `inherit` (the default), `black`, `white`, `red`, `green`, `blue`, or `#rrggbb`. Accepts the pure binding form. |
| `field` | A bare Rust field name (for example `name`), not a `{{ … }}` expression. |
| `#method` | A method on the view/component controller, written with a leading `#`. |

Most `bool` attributes accept the pure binding form as well; the bare layout
flags (`hstretch`, `vstretch`) and the root chrome switches (`resizable`,
`hidden`, `visible`, `checked`) are literals.

**String ropes vs. typed bindings.** A string attribute accepts interpolations
anywhere in its text:

```xml
<Text>Hello, {{ name }}! You have {{ count }} messages.</Text>
```

A non-string attribute accepts a binding only in the *pure* form, with nothing
around the interpolation:

```xml
<Slider model="volume" min="0" max="{{ max_volume }}"/>
```

`min="0–{{ max_volume }}"` is a compile error, not a value with surrounding
text.

**`model=` is always a field name.** The model field's Rust type is chosen by
the widget (for example `Scalar<String>` for a text field). `if=` is likewise a
field name holding a `bool`. Neither takes an expression.

**Common layout attributes.** Unless a tag says otherwise, every visual element
accepts these attributes in addition to its own:

| Attribute | Type | Meaning |
|---|---|---|
| `id` | `string` (literal) | A stable name for the generated node. |
| `if` | `field` (`Scalar<bool>`) | Show the element only while the field is true. |
| `width`, `height` | `int` or pure binding | Fixed size in logical pixels. On a window root, the initial window size. |
| `minwidth`, `minheight` | `int` | Minimum size in logical pixels. |
| `hstretch`, `vstretch` | bare flag | Let the element absorb leftover space on that axis. |
| `row`, `column` | `usize` or pure binding | Grid cell position; meaningful under `<Grid>`. |
| `colspan` | `usize` (literal) | Number of grid columns to span; default 1. |
| `fixed-align` | `center` or `fill` (literal) | Centre fixed/minimum-sized children in their cells. |

**Root-level declarations.** `<MenuBar>`, `<ToolBar>`, `<TrayIcon>`,
`<Shortcuts>`, `<mpsc>` and `<Icons>` are read from the **direct children of
the root window element**. They are not visual nodes and are ignored if nested
inside a layout container. This is how a template can have one visual child and
still declare window chrome. These declarations are expanded into configuration
at compile time, so their labels, tooltips, actions and shortcuts are literals,
not `{{ }}` bindings.

**Text content.** Tags that take a label or text use their element body, not a
`text=` attribute:

```xml
<Text>Save changes</Text>
<Button>Save</Button>
```

Only `Text`, `Button`, `CheckBox`, `RadioButton`, `Hyperlink`, `Option` and the
two `Tab` forms accept body text; putting text inside a container or table is a
compile error.

**Unknown names are compile-time errors.** A misspelled tag, an unsupported
attribute, or a malformed interpolation fails the build while the template is
expanded. A custom widget tag must be a qualified Rust path such as
`<crate::MyWidget>`; an unqualified name resolves against the built-in
vocabulary.

**Accepted is not always implemented everywhere.** The tables describe the XML
vocabulary; the ports occasionally lag behind. In particular, the current
AppKit port does not apply the generic `fgcolor`/`bgcolor`, `leadingicon` or
`selrange` properties, while Qt5 and Win32 implement them where their native
controls allow. Platform-specific gaps that change the meaning of a tag are
called out in the tag's section.

---

### Windows

#### `<MainWindow>`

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

Native widgets: Qt5 `QMainWindow` (with its central widget); Win32 a custom
top-level window class (`WS_OVERLAPPEDWINDOW`, `WS_EX_COMPOSITED`) with a content
host; AppKit `NSWindow`.

> **Sizing note.** The framework deliberately does not require a declared
> `width`/`height`; natural and minimum sizes are propagated automatically. The
> `resizable` attribute is parsed into the window configuration but no port
> currently changes the native style from it, so native window styles decide
> resizability.

#### `<Dialog>`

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

Native widgets: Qt5 `QDialog`; Win32 a custom modal top-level window
(`WS_EX_DLGMODALFRAME`) with its own nested message loop; AppKit an `NSWindow`
run with `runModalForWindow:`.

`<Dialog>` does **not** run an `oninit` hook in the current implementation:
[`run_dialog`](crate::run_dialog) calls `prepare` and builds/sizes the dialog
directly. Put dialog setup in its constructor or in the `prepare` method named
by `#[view(path = "…", prepare = "#prepare")]`.

---

### Layout and containers

#### `<VStack>`, `<HStack>`, `<Grid>`

Plain layout containers. They create no native layout manager of their own:
rsfusion computes the child rectangles and sends low-level geometry updates.

| Attribute | Type | Notes |
|---|---|---|
| `spacing` | `int` (literal) | Gap between children, in logical pixels. Default 0. |

`<VStack>` lays children out vertically, `<HStack>` horizontally, and `<Grid>`
on a row/column grid. A grid child places itself with `row`, `column` and
`colspan`; a child with no `row` is auto-placed.

Native widgets: Qt5 `QWidget`; Win32 no native window (logical container only);
AppKit a plain `NSView` used as a layout rectangle.

#### `<GroupBox>`

A titled frame whose children are laid out vertically.

| Attribute | Type | Notes |
|---|---|---|
| `label` | `string` | Frame title. |
| `title` | `string` | Original spelling; same meaning as `label`. |

Both spellings are accepted; use whichever reads better. `spacing` is also
accepted for the vertical gap.

Native widgets: Qt5 `QGroupBox`; Win32 `BUTTON` with `BS_GROUPBOX`; AppKit
`NSBox` in its primary framed style.

#### `<Splitter>`

Resizable panes.

| Attribute | Type | Notes |
|---|---|---|
| `horizontal` | `bool` | `true` = side-by-side panes; `false`/omitted = stacked top-to-bottom. |

The direct visual children are the panes.

Native widgets: Qt5 `QSplitter`; Win32 a custom child window that owns and
positions its panes and paints the divider; AppKit `NSSplitView`.

#### `<Spacer>`

Empty space that absorbs layout room. It has no own attributes. Its default
horizontal policy is expanding, so a `<Spacer/>` in an `<HStack>` pushes the
following children to the right. Add `vstretch` when you also want it to absorb
vertical space.

Native widgets: Qt5 `QWidget`; Win32 no native window (logical only); AppKit a
plain `NSView`.

#### `<HLine>`, `<VLine>`

Static horizontal and vertical dividers. They have no own attributes.

Native widgets: Qt5 `QFrame` with the `HLine`/`VLine` shape; Win32 `STATIC`
with `SS_ETCHEDHORZ`/`SS_ETCHEDVERT`; AppKit `NSBox` separator for `<HLine>` and
a small custom `NSView` that paints the separator for `<VLine>`.

---

### Tabs

#### `<TabBox>`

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

Native widgets: Qt5 a `QWidget` host containing a `QTabBar` and page
`QWidget`s; Win32 a logical host with a `SysTabControl32` strip and pages with
no native window of their own; AppKit an `NSView` host with an
`NSSegmentedControl` strip and `NSView` pages.

#### `<TabBar>`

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

Native widgets: Qt5 `QTabBar`; Win32 `SysTabControl32`; AppKit
`NSSegmentedControl`.

#### `<Tab>`

The meaning depends on the parent:

* **Inside `<TabBar>`:** a tab label. Body text or `label=` is accepted.
* **Inside `<TabBox>`:** a page. `label=` is required, body text must be empty,
  and the children are the page contents. Page children accept the common
  layout attributes.

Native widgets: a tab label becomes a `QTabBar` tab, a `SysTabControl32` item,
or an `NSSegmentedControl` segment. A `<TabBox>` page is a plain container
(`QWidget`, logical container, or `NSView`).

`<TabPanel>` is the generated page-container tag produced by `<TabBox>`; it is
not normally written by hand. It is a plain container: `QWidget` on Qt5, a
logical container with no native window on Win32, and `NSView` on AppKit.

---

### Static content

#### `<Text>`

A static label; its body is the text to display and may contain interpolations.

| Attribute | Type | Notes |
|---|---|---|
| `align` | `left` \| `right` \| `center` | Text alignment. Binding is allowed. |

```xml
<Text align="center">{{ heading }}</Text>
```

Native widgets: Qt5 `QLabel`; Win32 `STATIC` (`SS_LEFT`/`SS_CENTER`/`SS_RIGHT`);
AppKit `NSTextField` created as a label.

#### `<Hyperlink>`

A clickable link. The body is the visible text and may be interpolated.

| Attribute | Type | Notes |
|---|---|---|
| `href` | `string` | Destination URL. The current XML frontend takes this as a literal, not a binding. |

```xml
<Hyperlink href="https://example.com/docs">Documentation</Hyperlink>
```

Native widgets: Qt5 `QLabel` in rich-text mode with external links enabled;
Win32 `STATIC` with `SS_NOTIFY` and link colour, opening the URL with
`ShellExecuteW`; AppKit `NSTextField` with an attributed link, opening it through
`NSWorkspace`.

#### `<Image>`

Shows an embedded image or icon by path.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<String>`) | The embedded path to show. |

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

Native widgets: Qt5 `QLabel` with a pixmap; Win32 a custom-painted child window
that draws the decoded PNG; AppKit `NSImageView`.

---

### Buttons and toggles

#### `<Button>`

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

Native widgets: Qt5 `QPushButton`; Win32 `BUTTON` with `BS_PUSHBUTTON`
(`BS_FLAT`, `BS_ICON`, `BS_DEFPUSHBUTTON` as needed); AppKit `NSButton`.

#### `<CheckBox>`

An independent on/off box; the body is its label.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<bool>`) | Checked state, two-way. |
| `icon` | embedded path | Optional icon. |

```xml
<CheckBox model="verbose">Verbose output</CheckBox>
```

Native widgets: Qt5 `QCheckBox`; Win32 `BUTTON` with `BS_AUTOCHECKBOX`; AppKit
`NSButton` with the switch button type.

#### `<RadioButton>`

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

Native widgets: Qt5 `QRadioButton` with native auto-exclusivity disabled;
Win32 `BUTTON` with `BS_RADIOBUTTON` (manual grouping); AppKit `NSButton` with
the radio button type and a generated per-button action selector, so AppKit's
native radio grouping does not fight the model-driven group.

---

### Text entry

#### `<TextField>`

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

Native widgets: Qt5 `QLineEdit` (a leading icon becomes a `QAction`); Win32 an
`EDIT` control with a subclass that vertically centres its text; AppKit
`NSTextField`, or `NSSecureTextField` when `password` is set.

#### `<TextArea>`

A multi-line plain-text editor.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<String>`) | The text value, two-way. |
| `placeholder` | `string` | Hint text. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |
| `onchange` | `#method` | Runs after each edit is written into the model. |

The whole buffer is synchronised on every keystroke. Keep megabyte-scale
documents out of a bound `TextArea`.

Native widgets: Qt5 `QPlainTextEdit`; Win32 a multi-line `EDIT` control; AppKit
an `NSTextView` inside an `NSScrollView`.

#### `<RichTextArea>` / `<Editor>`

A rich-text editor. Its model contains HTML rather than plain text.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<String>`) | The HTML value, two-way. |
| `placeholder` | `string` | Hint text. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |
| `onchange` | `#method` | Runs after each edit is written into the model. |

`<Editor>` is an alias for `<RichTextArea>`.

Native widgets: Qt5 `QTextEdit`; Win32 `RICHEDIT50W` when the RichEdit library is
available, otherwise a plain `EDIT` control. The Win32 adapter strips HTML to
its text content and reports plain text back as paragraphs; full HTML formatting
is preserved by Qt5 and AppKit. AppKit uses an `NSTextView` inside an
`NSScrollView` and imports/exports HTML.

---

### Numeric and date/time

#### `<Slider>`

A horizontal slider.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<i64>`) | The current value, two-way. |
| `min` | `int` | Minimum value. Binding is allowed. |
| `max` | `int` | Maximum value. Binding is allowed. |

Native widgets: Qt5 `QSlider`; Win32 `msctls_trackbar32` (`TRACKBAR_CLASSW`)
with `TBS_HORZ`; AppKit `NSSlider`.

#### `<SpinBox>`

An integer spin box.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<i64>`) | The current value, two-way. |
| `min` | `int` | Minimum value. Binding is allowed. |
| `max` | `int` | Maximum value. Binding is allowed. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |

Native widgets: Qt5 `QSpinBox`; Win32 a custom composite window containing an
`EDIT` control and a `msctls_updown32` (`UPDOWN_CLASSW`) buddy; AppKit a plain
`NSView` containing an `NSTextField` and an `NSStepper`.

#### `<DoubleSpinBox>`

A floating-point spin box.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<f64>`) | The current value, two-way. |
| `min` | `f64` | Minimum value. Binding is allowed. |
| `max` | `f64` | Maximum value. Binding is allowed. |
| `decimals` | `int` | Digits after the decimal point. Binding is allowed. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |

Native widgets: Qt5 `QDoubleSpinBox`; Win32 the same composite as `<SpinBox>`,
formatted with fractional digits; AppKit an `NSTextField` plus `NSStepper` in an
`NSView`.

#### `<ScrollBar>`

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

Native widgets: Qt5 `QScrollBar`; Win32 the `SCROLLBAR` (`WC_SCROLLBAR`) class;
AppKit `NSScroller`.

#### `<ProgressBar>`

A progress indicator over a fixed 0–100 range. It is one-way: use
`progress="{{ field }}"`, not `model=`.

| Attribute | Type | Notes |
|---|---|---|
| `progress` | `int` or pure binding | Current percentage. |
| `textvisible` | `bool` | Draw the percentage inside the bar. |

```xml
<ProgressBar progress="{{ loaded }}"/>
```

Native widgets: Qt5 `QProgressBar`; Win32 a custom-painted child window (so the
percentage text is available); AppKit `NSProgressIndicator` in bar style.

#### `<DatePicker>`

A date field. The model is an ISO `yyyy-mm-dd` string.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<String>`) | The date, two-way. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |

Native widgets: Qt5 `QDateEdit` with a calendar popup; Win32
`SysDateTimePick32` (`DATETIMEPICK_CLASSW`) with a `yyyy-MM-dd` format; AppKit
`NSDatePicker` with year/month/day elements.

#### `<TimePicker>`

A time field. The model is an `hh:mm:ss` string.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Scalar<String>`) | The time, two-way. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |

Native widgets: Qt5 `QTimeEdit` with an `HH:mm:ss` display format; Win32
`SysDateTimePick32` with `DTS_TIMEFORMAT` and `HH:mm:ss`; AppKit `NSDatePicker`
with hour/minute/second elements.

---

### Choices and lists

#### `<ComboBox>`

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

Native widgets: Qt5 `QComboBox`; Win32 `COMBOBOX` with `CBS_DROPDOWNLIST`;
AppKit `NSComboBox`.

#### `<Option>`

One choice inside a `<ComboBox>`. It has no attributes; its text is the label
and may be interpolated. It is not a standalone widget.

Native representation: a `QComboBox` item, a `COMBOBOX` `CB_ADDSTRING` entry, or
an `NSComboBox` item.

#### `<ListBox>`

A list of selectable rows.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Collection<String>` or `Scalar<Vec<String>>`) | The rows. |
| `selection` | `field` (`Scalar<Vec<usize>>`) | Selected row indexes, two-way. |
| `fgcolor`, `bgcolor` | `color` | Colour overrides. |

Native widgets: Qt5 `QListWidget`; Win32 `LISTBOX` with `LBS_NOTIFY`; AppKit an
`NSTableView` inside an `NSScrollView`.

#### `<Table>`

A multi-column, selectable table. Rows are `Vec<String>`, one string per
column; the columns are declared with `<Column>` children. Header clicks are
reported to `onheaderclick`; sorting is application logic, not automatic.

| Attribute | Type | Notes |
|---|---|---|
| `model` | `field` (`Collection<Vec<String>>` or `Scalar<Vec<Vec<String>>>`) | The rows. |
| `selection` | `field` (`Scalar<Vec<usize>>`) | Selected row indexes, two-way. |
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
<Table model="rows" selection="picked" onrowclick="#row_clicked">
    <Column name="Name" weight="3"/>
    <Column name="Size" weight="1"/>
    <Column name="Load" weight="2"/>
    <Cell row="0" column="2"><ProgressBar progress="{{ load0 }}"/></Cell>
    <Cell row="1" column="2"><ProgressBar progress="{{ load1 }}"/></Cell>
</Table>
```

Native widgets: Qt5 `QTableWidget` (with a native `QHeaderView`); Win32 a
double-buffered, owner-painted grid window with native child widgets reparented
into cells; AppKit an `NSTableView` inside an `NSScrollView`, with native cell
views and cell widget subviews.

#### `<Tree>`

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

Native widgets: Qt5 `QTreeWidget`; Win32 a double-buffered, owner-painted grid
with an outline column; AppKit an `NSOutlineView` inside an `NSScrollView`.

> `rowmenu=` on `<Table>` and `<Tree>` names a menu by id. The menu definition
> itself is supplied by the application; the XML frontend does not synthesize
> context menus from it.

#### `<Column>`

One column inside `<Table>` or `<Tree>`.

| Attribute | Type | Notes |
|---|---|---|
| `name` | `string` | The header text. Interpolations are allowed. |
| `weight` | `int` (literal) | Share of the free width; default 1. |
| `width` | `int` (literal) | Fixed pixel width. If any column is fixed, all columns are sized explicitly. |
| `align` | `left` \| `right` \| `center` | Alignment for the header and its cells. |

`weight` and `width` are read at template expansion time, so they are literals,
not bindings. `name` is a string rope and can contain `{{ field }}`.

Native representation: a `QTableWidget`/`QTreeWidget` column; a column spec in
the Win32 owner-painted grid; an `NSTableColumn` on AppKit.

#### `<Cell>`

A native widget placed into one table cell. It is valid only inside `<Table>`
and must contain exactly one visual child.

| Attribute | Type | Notes |
|---|---|---|
| `row` | `usize` (literal) | Zero-based row index. |
| `column` | `usize` (literal) | Zero-based column index. |
| `col` | `usize` (literal) | Alias for `column`. |

```xml
<Table model="rows">
    <Column name="Name" weight="1"/>
    <Column name="Progress" weight="1"/>
    <Cell row="0" column="1"><ProgressBar progress="{{ done }}"/></Cell>
</Table>
```

The cell widget is an ordinary native widget (for example a progress bar or a
button) that the table moves with its row. It is not a separate logical child
in the layout pass.

---

### Window chrome

The tags in this section are root-level, non-visual declarations. Any view using
`<MenuBar>`, `<ToolBar>` or `<TrayIcon>` must implement:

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

#### `<MenuBar>`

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

Native widgets: Qt5 `QMenuBar` installed on the `QMainWindow`; Win32 an `HMENU`
installed with `SetMenu`; AppKit `NSApp.mainMenu` (`NSMenu`), with a synthetic
application menu containing Quit ahead of the declared menus.

#### `<Menu>`

One menu or submenu.

| Attribute | Type | Notes |
|---|---|---|
| `label` | `string` | Menu title. |
| `title` | `string` | Original spelling; same meaning as `label`. |
| `icon` | embedded path | Optional menu icon. |
| `tooltip` | `string` | Hover help where the platform supports it. |
| `shortcut` | `string` | Portable shortcut text for the menu entry. |

Children are `<MenuItem>`, `<Separator>`, or a nested `<Menu>` for a submenu.

Native widgets: Qt5 `QMenu`; Win32 an `HMENU` popup; AppKit `NSMenu`.

#### `<MenuItem>`

One leaf action in a menu, toolbar or tray menu.

| Attribute | Type | Notes |
|---|---|---|
| `label` | `string` | Item text (required by the XML frontend). |
| `action` | `string` (literal) | Action name passed to `handle_menu_action`. |
| `icon` | embedded path | Optional icon. |
| `tooltip` | `string` | Hover help for toolbar/tray entries. |
| `shortcut` | `string` | Display/activation shortcut text, for example `Ctrl+O`. |
| `checked` | `bool` | Make the entry checkable with this initial state. |

Native widgets: Qt5 `QAction`; Win32 a menu item (`AppendMenuW`/`MENUITEMINFO`)
or a toolbar `BUTTON`; AppKit `NSMenuItem` or an `NSToolbarItem`/`NSButton`.

#### `<Separator>`

A divider between menu, toolbar or tray entries. It has no attributes.

Native representation: `QMenu::addSeparator`/`QToolBar::addSeparator`; a Win32
menu separator or etched `STATIC` in the toolbar; an `NSMenuItem` separator or
an `NSToolbarSpaceItemIdentifier`.

#### `<ToolBar>`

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

Native widgets: Qt5 `QToolBar`; Win32 a custom child window containing stock
`BUTTON` children; AppKit `NSToolbar`.

#### `<TrayIcon>`

A system-tray/status-bar icon at the root of a view.

| Attribute | Type | Notes |
|---|---|---|
| `icon` | embedded path | Tray icon. |
| `tooltip` | `string` | Hover tooltip. |
| `visible` | `bool` | Start visible; default true. |

Children are `<MenuItem>` and `<Separator>` entries. Actions are routed through
`handle_menu_action`.

Native widgets: Qt5 `QSystemTrayIcon`; Win32 `Shell_NotifyIconW`; AppKit
`NSStatusBar`/`NSStatusItem`.

#### `<Shortcuts>`

A root-level container for keyboard shortcuts. It has no attributes; its
children are `<Shortcut>` entries.

Native representation: Qt5 installs `QShortcut` objects on the window; Win32
creates an `ACCEL` accelerator table; AppKit installs a local `NSEvent` key
monitor scoped to the active window.

#### `<Shortcut>`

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

---

### Other non-visual tags

#### `<mpsc>`

Declares a cross-thread message channel. The detailed guide is in
[Threads and MPSC](#threads-and-mpsc) below.

| Attribute | Type | Notes |
|---|---|---|
| `name` | identifier | The view field holding the `Receiver<T>`. |
| `onmessage` | `#method` | Handler called on the UI thread for each message. |

#### `<Icons>`

A root-level list of image paths to embed at compile time. It has no attributes
and no native widget; its children are `<Icon>` elements. Declare runtime-chosen
paths here so that `<Image model="…">` can display them.

#### `<Icon>`

One embedded image path, inside `<Icons>`.

| Attribute | Type | Notes |
|---|---|---|
| `path` | path (literal) | The file to embed, relative to the crate root. |

#### `<Children>`

The splice point for a compound widget's caller-provided children. It has no
attributes and creates no node. It is only meaningful inside a compound widget's
own template; see [Custom widgets](#custom-widgets).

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

A dialog is just another view: a struct plus a `<Dialog>` template. It can be
opened from an event handler or from `oninit`, and nested dialogs are supported
(a dialog can open another dialog over itself).

### Custom dialogs: `run_dialog`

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
| Custom `<Dialog>` | `QDialog` | custom modal top-level window | `NSWindow` + `runModalForWindow:` |
| Text/int/double/item input | `QInputDialog` | custom prompt with stock controls | `NSAlert` + accessory controls |
| Colour | `QColorDialog` | `ChooseColorW` | `NSAlert` + `NSColorWell` |
| Font | `QFontDialog` | `ChooseFontW` | `NSAlert` + `NSFontManager` controls |
| File open/save/directory | `QFileDialog` | `GetOpenFileNameW` / `GetSaveFileNameW` / `SHBrowseForFolderW` | `NSOpenPanel` / `NSSavePanel` |
| Message/confirm | `QMessageBox` | `MessageBoxW` | `NSAlert` |
| Progress | `QProgressDialog` | custom window + `PROGRESS_CLASSW` | `NSWindow` + `NSProgressIndicator` |

---

## Threads and MPSC

The UI is strictly single-threaded. Worker threads and async runtimes must not
touch widgets, `Scalar`s or `Collection`s. They send a value through
[`rsfusion::mpsc`](crate::mpsc) instead; the port wakes the UI loop, the
`onmessage` handler runs on the UI thread, and the normal update pass pushes the
result to the native widgets.

### The channel API

```rust,ignore
use rsfusion::mpsc::{self, Receiver, Sender};

let (tx, rx) = mpsc::channel::<Message>();
```

| Item | Meaning |
|---|---|
| [`Sender<T>`](crate::mpsc::Sender) | `Send + Clone`. `send(value)` queues the value and wakes the UI. |
| [`Receiver<T>`](crate::mpsc::Receiver) | Stays in the view as a field. The runner drains it on the UI thread. |
| `send_and_wake` | Old spelling of `send`; both always wake. |
| [`Waker`](crate::mpsc::Waker) | The lower-level native wake handle. The runner installs it automatically. |

`send` returns `Result<(), T>`: the value comes back if the receiver has gone
away (for example because the window closed). The channel is unbounded, so
`send` does not block and does not need to be `async`. A burst of sends is
coalesced into one native wake; the resulting `Tick` drains everything queued.

### XML wiring

Put a root-level `<mpsc>` beside the window's visual child:

```xml
<MainWindow title="Worker">
    <VStack spacing="8">
        <ProgressBar progress="{{ percent }}"/>
        <Text>{{ status }}</Text>
    </VStack>

    <mpsc name="progress" onmessage="#on_progress"/>
</MainWindow>
```

The `name` must be the Rust field holding the `Receiver`, and `onmessage` names
a method with exactly one message argument:

```rust,ignore
use rsfusion::core::{Scalar, View};
use rsfusion::mpsc::{self, Receiver};

#[derive(View)]
#[view(path = "worker.xml")]
struct App {
    percent: Scalar<i64>,
    status: Scalar<String>,
    progress: Receiver<i64>,
}

impl App {
    fn on_progress(&mut self, value: i64) {
        self.percent.set(value);
    }
}

fn main() {
    let (tx, rx) = mpsc::channel::<i64>();
    let view = App {
        percent: Scalar::new(0),
        status: Scalar::new("Starting".into()),
        progress: rx,
    };

    std::thread::spawn(move || {
        for percent in (0..=100).step_by(10) {
            if tx.send(percent).is_err() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    });

    rsfusion::runner::run(view);
}
```

The runner installs the port's waker when the view is mounted, drains all
queued messages on a `Tick`, and flushes bindings/layout once after the drain.
Sending before the event loop starts is fine: the queue is drained by the first
tick.

### Async runtimes

An async task can hold a cloned `Sender` and call `send` directly. The call is
non-blocking, so it does not stall the executor:

```rust,ignore
// `tx` is a rsfusion::mpsc::Sender<Message>.
tokio::spawn(async move {
    for percent in (0..=100).step_by(5) {
        let _ = tx.send(Message::Progress(percent));
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let _ = tx.send(Message::Finished("done".into()));
});
```

If the rest of the application already uses a Tokio (or async-std) channel,
forward it into the rsfusion channel from an async task:

```rust,ignore
let (ui_tx, ui_rx) = rsfusion::mpsc::channel::<Message>();
let (work_tx, mut work_rx) = tokio::sync::mpsc::unbounded_channel::<Message>();

tokio::spawn(async move {
    while let Some(message) = work_rx.recv().await {
        if ui_tx.send(message).is_err() {
            break;
        }
    }
});
```

The GUI event loop must still run on the main thread. A portable pattern is to
keep the UI thread free and run the async runtime on a worker thread:

```rust,ignore
fn main() {
    let (tx, rx) = rsfusion::mpsc::channel::<Message>();
    let view = App {
        percent: Scalar::new(0),
        status: Scalar::new("Starting".into()),
        events: rx,
    };

    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("Tokio runtime");
        runtime.block_on(async move {
            // async work; tx.send(...) as above
        });
    });

    rsfusion::runner::run(view);
}
```

This is especially important on macOS and Windows, where AppKit/Win32 expect
the event loop on the thread that created the process window. Do not move the
`Receiver` to a worker; only `Sender` handles are meant to cross threads.

### Relation-level spelling

Without XML, register the same relation with
[`Declarative::mpsc`](crate::decl::Declarative::mpsc):

```rust,ignore
let view = Declarative::new(state, build)
    .mpsc(
        |app: &App| &app.events,
        |app: &mut App, message| app.handle_message(message),
    )
    // Register ordinary Scalar/Collection fields separately with `.field(...)`.
    .field(PERCENT, |app| &app.percent, |app| &mut app.percent);
```

The runner installs the waker automatically. If you drive a `Receiver` outside
the runner, you can install one yourself with `Receiver::set_waker` /
`clear_waker`, or use `Waker::noop()` in a headless test.

---

## Custom widgets

rsfusion has two kinds of custom widget:

* **self-drawn** — one struct paints itself with [`Canvas`](crate::canvas::Canvas)
  commands;
* **compound** — one struct has its own XML template and is assembled from
  ordinary built-in widgets.

Both are declared with `#[derive(Widget)]` and mounted from XML by their
qualified Rust path. The derive emits safe [`rsfusion::decl`](crate::decl)
calls; custom widgets never need `unsafe`.

### Self-drawn widgets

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

### Compound widgets

A compound widget has its own template. Its `#[prop]` fields are the attributes
of the custom tag, and `#[children]` is the slot for caller-provided children.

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

`<Children/>` is where the caller's children are spliced. It is optional: a
compound widget whose template has no `<Children/>` simply takes no children.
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

---

## Other UI services

File and message dialogs are covered under [Dialogs](#dialogs).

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
`Editor`, `Table` (+`Column`, `Cell`), `Tree` (+`Column`), `ComboBox`
(+`Option`), `CheckBox`, `RadioButton`, `Slider`, `SpinBox`, `DoubleSpinBox`,
`ScrollBar`, `DatePicker`, `TimePicker`, `ProgressBar`, `TabBar` (+`Tab`),
`TabBox` (+`Tab`), `ListBox`, `Image`, `Hyperlink`.
**Non-visual:** `MenuBar` (+`Menu`, `MenuItem`, `Separator`), `ToolBar`,
`TrayIcon`, `Shortcuts` (+`Shortcut`), `mpsc`, `Icons` (+`Icon`), `Children`.

`TabPanel` is generated internally by `<TabBox>`; it is not normally written by
hand. The built-in tag structs are also listed in the [`widgets`](crate::widgets)
module.

### Which attributes accept `{{ }}`

These rules apply to visual widget tags. Root-level chrome declarations
(`<MenuBar>`, `<ToolBar>`, `<TrayIcon>`, `<Shortcuts>`) are configured at compile
time and take literals.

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
- `repeat=` takes `item in field`, where `field` is a bare `Collection` or
  `Scalar<Vec<_>>` name; it is not a general expression language.
- Every template has one root window with exactly one visual child.
