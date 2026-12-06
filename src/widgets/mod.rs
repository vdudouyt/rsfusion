//! The built-in widget vocabulary.
//!
//! Each element the XML templates can name is a struct here, and its fields *are*
//! its accepted attributes — there is no second table to keep in sync. A tag with
//! no struct fails to resolve (`cannot find type `Buton` in module
//! `widgetlab::widgets``), and an attribute with no field fails the const assertion
//! the view macro emits against [`Widget::PROP_NAMES`].
//!
//! Field roles:
//! - `#[prop(message = K)]` — pushed to the backend as `PropKind::K`, but only when
//!   the template actually specified it.
//! - `#[prop(text, …)]` / `#[items(…)]` / `#[model(…)]` — always pushed, since they
//!   carry the widget's content rather than an optional adjustment. A `text` prop
//!   takes its value from the element's text content, so it declares no attribute of
//!   its own: `<Text text="x">` is an error, `<Text>x</Text>` is how you write it.
//! - `#[model]` names the attribute whose value is a *view* field; the view macro
//!   wires the binding in both directions, so the field here is purely declarative.
//!   A `#[model]` *without* a `message` is one-way: a user edit still reaches the
//!   view field, but nothing pushes the field back to the widget, because there is
//!   no message to send it under. No widget is in that position today: `Slider`
//!   and `SpinBox` send `Value`, and `TabBar` sends `SelectedIndex`, so all of
//!   them can be driven both ways.
//! - `#[callback]` / `#[children]` — `on*=` attributes and the child slot.
//!
//! `width`, `height`, `if`, `id`, the size policies and the grid placement
//! attributes are accepted by every `LAYOUTED` widget without being declared; see
//! [`LAYOUT_ATTRS`](crate::core::LAYOUT_ATTRS).
//!
//! `fgcolor=`/`bgcolor=` are declared, one pair per widget, and each is
//! independent: `Color::Inherit` — the default, and what an unnamed attribute
//! leaves behind — keeps the theme's own color for that half. Only widgets whose
//! native control fills its own background carry them, since the rest stay
//! transparent until Qt is told otherwise and would take a background that never
//! appeared.
//!
//! `selrange=` on `TextField` is state, not an act of selecting: it says which part
//! of the text the field is showing selected, so the port restores it whenever the
//! text underneath changes. `selrange="all"` is how a dialog whose field is seeded
//! with a previous value comes up ready to be typed over. `TextArea` does not carry
//! it — a `QPlainTextEdit` selection needs a `QTextCursor` rather than the one call
//! a `QLineEdit` takes.

use crate::core::{Callback, Children, RowCallback, Scalar, Widget};
use crate::types::{Color, SelRange};

// ── Containers ────────────────────────────────────────────────────────────

#[derive(Default, Widget)]
#[widget(kind = Container)]
pub struct VStack {
    #[prop(message = Spacing)]
    pub spacing: Scalar<i32>,
    #[children]
    pub children: Children,
}

#[derive(Default, Widget)]
#[widget(kind = Container)]
pub struct HStack {
    #[prop(message = Spacing)]
    pub spacing: Scalar<i32>,
    #[children]
    pub children: Children,
}

#[derive(Default, Widget)]
#[widget(kind = Container)]
pub struct Grid {
    #[prop(message = Spacing)]
    pub spacing: Scalar<i32>,
    #[children]
    pub children: Children,
}

/// A resizable group of panes. `horizontal="true"` lays the panes out side by
/// side (the Qt default); otherwise they are stacked top to bottom.
#[derive(Default, Widget)]
#[widget(kind = Splitter)]
pub struct Splitter {
    #[prop(message = Orientation)]
    pub horizontal: Scalar<bool>,
    #[children]
    pub children: Children,
}

#[derive(Default, Widget)]
#[widget(kind = GroupBox)]
pub struct GroupBox {
    /// `label=` is the documented spelling; `title=` was the original and still works.
    #[prop(message = Title)]
    pub label: Scalar<String>,
    #[prop(message = Title)]
    pub title: Scalar<String>,
    #[prop(message = Spacing)]
    pub spacing: Scalar<i32>,
    #[children]
    pub children: Children,
}

// ── Static content ────────────────────────────────────────────────────────

#[derive(Default, Widget)]
#[widget(kind = Text)]
pub struct Text {
    #[prop(text, message = Text)]
    pub text: Scalar<String>,
    /// `left`, `right` or `center`.
    #[prop(message = Align)]
    pub align: Scalar<String>,
}

#[derive(Default, Widget)]
#[widget(kind = Hyperlink)]
pub struct Hyperlink {
    #[prop(text, message = Text)]
    pub text: Scalar<String>,
    #[prop(message = Href)]
    pub href: Scalar<String>,
}

#[derive(Default, Widget)]
#[widget(kind = Image)]
pub struct Image {
    #[model(message = Text)]
    pub source: Scalar<String>,
}

#[derive(Default, Widget)]
#[widget(kind = HLine)]
pub struct HLine {}

#[derive(Default, Widget)]
#[widget(kind = VLine)]
pub struct VLine {}

#[derive(Default, Widget)]
#[widget(kind = Spacer)]
pub struct Spacer {}

// ── Buttons ───────────────────────────────────────────────────────────────

#[derive(Default, Widget)]
#[widget(kind = Button)]
pub struct Button {
    #[prop(text, message = Text)]
    pub label: Scalar<String>,
    #[prop(message = Icon)]
    pub icon: Scalar<String>,
    /// Icon-only buttons look frameless until hovered.
    #[prop(message = Flat)]
    pub flat: Scalar<bool>,
    /// Square pixel size the icon is drawn at.
    #[prop(message = IconSize)]
    pub iconsize: Scalar<i32>,
    /// Show the button pressed, as a detail tab that is currently open does.
    #[prop(message = Down)]
    pub down: Scalar<bool>,
    #[prop(message = Tooltip)]
    pub tooltip: Scalar<String>,
    /// The dialog's accept button — the one Enter activates.
    #[prop(message = Default)]
    pub default: Scalar<bool>,
    #[callback]
    pub onclick: Callback,
}

#[derive(Default, Widget)]
#[widget(kind = CheckBox)]
pub struct CheckBox {
    #[prop(text, message = Text)]
    pub label: Scalar<String>,
    #[model(message = Checked)]
    pub checked: Scalar<bool>,
    #[prop(message = Icon)]
    pub icon: Scalar<String>,
}

#[derive(Default, Widget)]
#[widget(kind = RadioButton)]
pub struct RadioButton {
    #[prop(text, message = Text)]
    pub label: Scalar<String>,
    #[model(message = Checked)]
    pub checked: Scalar<bool>,
    /// Which value of the shared model this button stands for. Every `<RadioButton>`
    /// naming the same `model=` is one group, and the view field behind it is a
    /// `Scalar<String>` holding the selected value — so the group is the field, and
    /// exactly one member is checked at a time.
    #[model_value]
    pub value: Scalar<String>,
}

// ── Text entry ────────────────────────────────────────────────────────────

#[derive(Default, Widget)]
#[widget(kind = TextField)]
pub struct TextField {
    #[model(message = Text)]
    pub value: Scalar<String>,
    #[prop(message = Placeholder)]
    pub placeholder: Scalar<String>,
    /// A search/filter magnifier shown at the field's leading edge.
    #[prop(message = LeadingIcon)]
    pub leadingicon: Scalar<String>,
    #[prop(message = Password)]
    pub password: Scalar<bool>,
    #[prop(message = SelRange)]
    pub selrange: Scalar<SelRange>,
    #[prop(message = FgColor)]
    pub fgcolor: Scalar<Color>,
    #[prop(message = BgColor)]
    pub bgcolor: Scalar<Color>,
    #[callback(change)]
    pub onchange: Callback,
}

#[derive(Default, Widget)]
#[widget(kind = TextArea)]
pub struct TextArea {
    #[model(message = Text)]
    pub value: Scalar<String>,
    #[prop(message = Placeholder)]
    pub placeholder: Scalar<String>,
    #[prop(message = FgColor)]
    pub fgcolor: Scalar<Color>,
    #[prop(message = BgColor)]
    pub bgcolor: Scalar<Color>,
    #[callback(change)]
    pub onchange: Callback,
}

/// A rich-text editor. Unlike [`TextArea`] (which is plain text), its contents
/// are HTML, so it can carry formatting, links and embedded images.
#[derive(Default, Widget)]
#[widget(kind = RichTextArea)]
pub struct RichTextArea {
    #[model(message = Text)]
    pub value: Scalar<String>,
    #[prop(message = Placeholder)]
    pub placeholder: Scalar<String>,
    #[prop(message = FgColor)]
    pub fgcolor: Scalar<Color>,
    #[prop(message = BgColor)]
    pub bgcolor: Scalar<Color>,
    #[callback(change)]
    pub onchange: Callback,
}

/// XUL's name for a rich-text editor; the same widget as [`RichTextArea`].
pub type Editor = RichTextArea;

// ── Numeric ───────────────────────────────────────────────────────────────

#[derive(Default, Widget)]
#[widget(kind = Slider)]
pub struct Slider {
    #[model(message = Value)]
    pub value: Scalar<i64>,
    #[prop(message = Min)]
    pub min: Scalar<i64>,
    #[prop(message = Max)]
    pub max: Scalar<i64>,
}

#[derive(Default, Widget)]
#[widget(kind = SpinBox)]
pub struct SpinBox {
    #[model(message = Value)]
    pub value: Scalar<i64>,
    #[prop(message = Min)]
    pub min: Scalar<i64>,
    #[prop(message = Max)]
    pub max: Scalar<i64>,
    #[prop(message = FgColor)]
    pub fgcolor: Scalar<Color>,
    #[prop(message = BgColor)]
    pub bgcolor: Scalar<Color>,
}

#[derive(Default, Widget)]
#[widget(kind = DoubleSpinBox)]
pub struct DoubleSpinBox {
    #[model(message = Value)]
    pub value: Scalar<f64>,
    #[prop(message = Min)]
    pub min: Scalar<f64>,
    #[prop(message = Max)]
    pub max: Scalar<f64>,
    /// Number of digits shown after the decimal point (Qt default: 2).
    #[prop(message = Decimals)]
    pub decimals: Scalar<i32>,
    #[prop(message = FgColor)]
    pub fgcolor: Scalar<Color>,
    #[prop(message = BgColor)]
    pub bgcolor: Scalar<Color>,
}

#[derive(Default, Widget)]
#[widget(kind = ProgressBar)]
pub struct ProgressBar {
    #[prop(message = Progress)]
    pub progress: Scalar<i64>,
    #[prop(message = TextVisible)]
    pub textvisible: Scalar<bool>,
}

#[derive(Default, Widget)]
#[widget(kind = DatePicker)]
pub struct DatePicker {
    #[model(message = Text)]
    pub value: Scalar<String>,
    #[prop(message = FgColor)]
    pub fgcolor: Scalar<Color>,
    #[prop(message = BgColor)]
    pub bgcolor: Scalar<Color>,
}

#[derive(Default, Widget)]
#[widget(kind = TimePicker)]
pub struct TimePicker {
    #[model(message = Text)]
    pub value: Scalar<String>,
    #[prop(message = FgColor)]
    pub fgcolor: Scalar<Color>,
    #[prop(message = BgColor)]
    pub bgcolor: Scalar<Color>,
}

/// A standalone scroll bar. `horizontal="true"` makes it run left-to-right;
/// otherwise it is the familiar vertical bar.
#[derive(Default, Widget)]
#[widget(kind = ScrollBar)]
pub struct ScrollBar {
    #[model(message = Value)]
    pub value: Scalar<i64>,
    #[prop(message = Min)]
    pub min: Scalar<i64>,
    #[prop(message = Max)]
    pub max: Scalar<i64>,
    #[prop(message = PageStep)]
    pub pagestep: Scalar<i64>,
    #[prop(message = Orientation)]
    pub horizontal: Scalar<bool>,
    #[prop(message = FgColor)]
    pub fgcolor: Scalar<Color>,
    #[prop(message = BgColor)]
    pub bgcolor: Scalar<Color>,
}

// ── Selection ─────────────────────────────────────────────────────────────

#[derive(Default, Widget)]
#[widget(kind = ComboBox)]
pub struct ComboBox {
    #[model(message = Text)]
    pub value: Scalar<String>,
    #[items(tag = "Option", message = Options)]
    pub options: Vec<String>,
    #[prop(message = FgColor)]
    pub fgcolor: Scalar<Color>,
    #[prop(message = BgColor)]
    pub bgcolor: Scalar<Color>,
    #[callback(change)]
    pub onchange: Callback,
}

#[derive(Default, Widget)]
#[widget(kind = ListBox)]
pub struct ListBox {
    #[model(message = Options)]
    pub items: Scalar<Vec<String>>,
    /// Names the view field holding the selected rows. The name is resolved by the
    /// view macro, not carried in this field — see the `<Table>` note below.
    #[prop]
    pub selection: Scalar<String>,
    #[prop(message = FgColor)]
    pub fgcolor: Scalar<Color>,
    #[prop(message = BgColor)]
    pub bgcolor: Scalar<Color>,
}

#[derive(Default, Widget)]
#[widget(kind = TabBar)]
pub struct TabBar {
    #[model(message = SelectedIndex)]
    pub selected: Scalar<i64>,
    #[items(tag = "Tab", message = Tabs)]
    pub tabs: Vec<String>,
}

// ── Table ─────────────────────────────────────────────────────────────────

#[derive(Default, Widget)]
#[widget(kind = Table)]
pub struct Table {
    #[model(message = Rows)]
    pub rows: Scalar<Vec<Vec<String>>>,
    /// One `[name, weight]` pair per `<Column>` — the wire payload itself rather than
    /// a shape of its own, since `Tabs` is the message that already carries the names
    /// and the weight rides along with them. The view macro writes this; unlike every
    /// other field here it names no attribute of its own.
    #[items(tag = "Column", message = Tabs)]
    pub columns: Vec<Vec<String>>,
    /// Sorting and selection each name a view field. `sortcol=`/`sortasc=` are still
    /// only carried — no port applies them yet. `selection=` is resolved to the field
    /// itself by the view macro, so the widget's own field stays empty: what travels
    /// is the user's selected rows, written straight into that field, not the name.
    #[prop]
    pub sortcol: Scalar<String>,
    #[prop]
    pub sortasc: Scalar<String>,
    #[prop]
    pub selection: Scalar<String>,
    #[prop(message = Header)]
    pub header: Scalar<bool>,
    /// Omit to keep Qt's default grid.
    #[prop(message = ShowGrid)]
    pub showgrid: Scalar<bool>,
    /// Omit to keep Qt's default word wrapping.
    #[prop(message = WordWrap)]
    pub wordwrap: Scalar<bool>,
    #[prop(message = RowHeight)]
    pub rowheight: Scalar<i32>,
    #[prop(message = NoSelection)]
    pub noselection: Scalar<bool>,
    #[prop(message = FgColor)]
    pub fgcolor: Scalar<Color>,
    #[prop(message = BgColor)]
    pub bgcolor: Scalar<Color>,
    /// `<Menu id="…">` shown on right-click.
    #[rowmenu]
    pub rowmenu: Scalar<String>,
    #[callback(row_click)]
    pub onrowclick: RowCallback,
    #[callback(row_dbl_click)]
    pub onrowdoubleclick: RowCallback,
    #[callback(row_right_click)]
    pub onrowrightclick: RowCallback,
    #[callback(header_click)]
    pub onheaderclick: RowCallback,
}

// ── Tree ──────────────────────────────────────────────────────────────────

/// A hierarchical table. Each row is `[depth, cell, cell, …]`: `depth` is the
/// zero-based nesting level (parsed as an integer), and the remaining cells are
/// the columns' text. The root rows are depth 0; a row at depth `n + 1` becomes
/// a child of the most recent row at depth `n`.
#[derive(Default, Widget)]
#[widget(kind = Tree)]
pub struct Tree {
    #[model(message = Rows)]
    pub rows: Scalar<Vec<Vec<String>>>,
    #[items(tag = "Column", message = Tabs)]
    pub columns: Vec<Vec<String>>,
    #[prop]
    pub selection: Scalar<String>,
    #[prop(message = Header)]
    pub header: Scalar<bool>,
    #[prop(message = ShowGrid)]
    pub showgrid: Scalar<bool>,
    #[prop(message = RowHeight)]
    pub rowheight: Scalar<i32>,
    #[prop(message = FgColor)]
    pub fgcolor: Scalar<Color>,
    #[prop(message = BgColor)]
    pub bgcolor: Scalar<Color>,
    #[rowmenu]
    pub rowmenu: Scalar<String>,
    #[callback(row_click)]
    pub onrowclick: RowCallback,
    #[callback(row_dbl_click)]
    pub onrowdoubleclick: RowCallback,
    #[callback(row_right_click)]
    pub onrowrightclick: RowCallback,
    #[callback(header_click)]
    pub onheaderclick: RowCallback,
}

// ── Structural elements ───────────────────────────────────────────────────
// These create no backend node. They exist so their attributes validate through
// the same const assertion as everything else; the view macro reads their values at
// expansion time, because they configure generated code (the window config, the
// menu bar, a table's columns) rather than a runtime node.

#[derive(Default, Widget)]
#[widget(structural)]
pub struct MainWindow {
    #[prop]
    pub title: Scalar<String>,
    #[prop]
    pub width: Scalar<i32>,
    #[prop]
    pub height: Scalar<i32>,
    #[prop]
    pub minwidth: Scalar<i32>,
    #[prop]
    pub minheight: Scalar<i32>,
    #[prop]
    pub resizable: Scalar<bool>,
    #[prop]
    pub margin: Scalar<i32>,
    #[prop]
    pub icon: Scalar<String>,
    /// Runs once, after the window is on screen and before the event loop starts.
    #[callback]
    pub oninit: Callback,
}

#[derive(Default, Widget)]
#[widget(structural)]
pub struct Dialog {
    #[prop]
    pub title: Scalar<String>,
    #[prop]
    pub width: Scalar<i32>,
    #[prop]
    pub height: Scalar<i32>,
    #[prop]
    pub minwidth: Scalar<i32>,
    #[prop]
    pub minheight: Scalar<i32>,
    #[prop]
    pub resizable: Scalar<bool>,
    #[prop]
    pub margin: Scalar<i32>,
    #[prop]
    pub icon: Scalar<String>,
}

#[derive(Default, Widget)]
#[widget(structural)]
/// A table column. `weight` is its share of the table's width: every column is
/// `weight / sum-of-weights` of the space, so the columns always add up to exactly
/// the width available and never summon a horizontal scrollbar. An unweighted column
/// counts as 1, which makes an undecorated table divide itself evenly.
pub struct Column {
    #[prop]
    pub name: Scalar<String>,
    /// Share of the free width when no column pins a `width=`.
    #[prop]
    pub weight: Scalar<i32>,
    /// A fixed pixel width. When any column has one, all columns are sized
    /// explicitly and the last takes the leftover if the table is wider.
    #[prop]
    pub width: Scalar<i32>,
    /// `left`, `right` or `center` — applied to the header and its cells.
    #[prop]
    pub align: Scalar<String>,
}

#[derive(Default, Widget)]
#[widget(structural)]
pub struct Option_ {}

#[derive(Default, Widget)]
#[widget(structural)]
pub struct Tab {}

#[derive(Default, Widget)]
#[widget(structural)]
pub struct MenuBar {}

#[derive(Default, Widget)]
#[widget(structural)]
pub struct Menu {
    #[prop]
    pub id: Scalar<String>,
}

#[derive(Default, Widget)]
#[widget(structural)]
pub struct MenuItem {
    #[prop]
    pub label: Scalar<String>,
    #[prop]
    pub action: Scalar<String>,
    /// Optional icon name or embedded `.png` path.
    #[prop]
    pub icon: Scalar<String>,
    /// Hover help for a toolbar item; ignored on a menu item.
    #[prop]
    pub tooltip: Scalar<String>,
    /// `Some` makes the item a checkable action with that initial state.
    #[prop]
    pub checked: Scalar<bool>,
}

/// A window toolbar. Placed at the root beside `<MenuBar>`, it becomes a native
/// `QToolBar`; its `<MenuItem>`/`<Separator>` children become actions.
#[derive(Default, Widget)]
#[widget(structural)]
pub struct ToolBar {
    #[prop]
    pub label: Scalar<String>,
    #[prop]
    pub icon: Scalar<String>,
    /// `top`, `bottom`, `left` or `right`.
    #[prop]
    pub position: Scalar<String>,
    /// Hide the toolbar until the user asks for it.
    #[prop]
    pub hidden: Scalar<bool>,
}

/// A system-tray icon. Placed at the root, it installs one native
/// `QSystemTrayIcon`; its `<MenuItem>`/`<Separator>` children form its menu.
#[derive(Default, Widget)]
#[widget(structural)]
pub struct TrayIcon {
    #[prop]
    pub icon: Scalar<String>,
    #[prop]
    pub tooltip: Scalar<String>,
    /// Start hidden (`false`) and show it later from Rust.
    #[prop]
    pub visible: Scalar<bool>,
}

#[derive(Default, Widget)]
#[widget(structural)]
pub struct Separator {}

#[derive(Default, Widget)]
#[widget(structural)]
pub struct Shortcuts {}

#[derive(Default, Widget)]
#[widget(structural)]
pub struct Shortcut {
    #[prop]
    pub key: Scalar<String>,
    #[prop]
    pub mods: Scalar<String>,
    #[prop]
    pub action: Scalar<String>,
}

#[derive(Default, Widget)]
#[widget(structural)]
#[allow(non_camel_case_types)]
pub struct mpsc {
    #[prop]
    pub name: Scalar<String>,
    #[prop]
    pub onmessage: Scalar<String>,
}

/// The splice point for a compound widget's caller-provided children.
#[derive(Default, Widget)]
#[widget(structural)]
pub struct ChildrenSlot {}

/// Kept for templates that wrap non-visual declarations in a `<Widget>` element.
#[derive(Default, Widget)]
#[widget(structural)]
pub struct WidgetMarker {}
