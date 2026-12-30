use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Color {
    /// No color of its own: whatever the widget's palette/theme supplies. The
    /// default, because that is what naming no color at all means — and the only
    /// honest answer under a theme whose foreground is not black.
    #[default]
    Inherit,
    Black,
    White,
    Red,
    Green,
    Blue,
    Custom(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Policy {
    #[default]
    Minimum,
    Expanding,
}

/// What part of a text widget's contents is shown selected.
///
/// `All` is its own variant rather than a range standing in for one, because the
/// text a widget will hold is not known where the selection is declared — a
/// `rs-model=` field fills it afterwards. Positions are characters, and a range
/// reaching past the end of the text is clamped to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelRange {
    /// Nothing selected: the caret alone.
    #[default]
    None,
    All,
    Range(usize, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryKind {
    SizeHint,
    MinSizeHint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Placement {
    pub row: usize,
    pub column: usize,
    pub colspan: usize,
}

#[derive(Clone, Debug)]
pub enum PropValue {
    Text(String),
    Bool(bool),
    Int(i64),
    Float(f64),
    Rect(Rect),
    Color(Color),
    Options(Vec<String>),
    Rows(Vec<Vec<String>>),
    Selection(Vec<usize>),
    SelRange(SelRange),
    Canvas(i32, i32, Vec<crate::canvas::DrawCommand>),
}

impl PartialEq for PropValue {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (PropValue::Text(a), PropValue::Text(b)) => a == b,
            (PropValue::Bool(a), PropValue::Bool(b)) => a == b,
            (PropValue::Int(a), PropValue::Int(b)) => a == b,
            (PropValue::Float(a), PropValue::Float(b)) => a == b,
            (PropValue::Rect(a), PropValue::Rect(b)) => a == b,
            (PropValue::Color(a), PropValue::Color(b)) => a == b,
            (PropValue::Options(a), PropValue::Options(b)) => a == b,
            (PropValue::Rows(a), PropValue::Rows(b)) => a == b,
            (PropValue::Selection(a), PropValue::Selection(b)) => a == b,
            // Compared, not left to fall through: an unequal-to-itself selection
            // would be re-sent every update pass, reselecting the field under a
            // user who is typing in it.
            (PropValue::SelRange(a), PropValue::SelRange(b)) => a == b,
            (PropValue::Canvas(aw, ah, ac), PropValue::Canvas(bw, bh, bc)) => {
                aw == bw && ah == bh && ac == bc
            }
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PropKind {
    Text,
    Title,
    Placeholder,
    Enabled,
    Visible,
    Checked,
    Geometry,
    /// The smallest client area a window may have. Sent as a `Rect`; the port
    /// applies it to the native window so content cannot be clipped.
    MinimumSize,
    FgColor,
    BgColor,
    Min,
    Max,
    Rows,
    Spacing,
    Progress,
    /// Whether a table draws grid lines (Qt default: on).
    ShowGrid,
    /// Whether table cells wrap text (Qt default: on).
    WordWrap,
    /// Whether a table shows its horizontal header.
    Header,
    /// Default height of each table row, in pixels.
    RowHeight,
    /// Turn off Qt's highlight selection so the view can paint selected rows
    /// itself (the filters sidebar does this).
    NoSelection,
    /// Whether a table shows its vertical scrollbar (default: on).
    ScrollBar,
    Options,
    Tabs,
    /// The selected tab index of a `TabBar` or `TabBox` page host.
    SelectedIndex,
    Icon,
    /// Draw the button without a frame — icon-only toolbar buttons.
    Flat,
    /// Square icon edge length in pixels.
    IconSize,
    /// Force the button into its pressed/checked-down look.
    Down,
    /// An icon shown inside a text field, at its leading edge.
    LeadingIcon,
    Password,
    /// Accept button of a dialog — the one Enter activates.
    Default,
    SortCol,
    SortAsc,
    /// The rows a table or list shows as selected.
    Selection,
    /// The stretch of its own text a text widget shows as selected.
    SelRange,
    /// Label text alignment (`left`, `right`, `center`).
    Align,
    /// Whether a progress bar draws its percentage inside itself.
    TextVisible,
    /// Hover help text.
    Tooltip,
    Tag,
    Canvas,
    /// The current numeric value of a range widget (scroll bar, slider).
    Value,
    /// How many fractional digits a `DoubleSpinBox` shows.
    Decimals,
    /// `true` for a horizontal `Splitter`/`ScrollBar`, `false` for vertical.
    Orientation,
    /// The page step of a scroll bar, in the same units as its value.
    PageStep,
    /// The URL a `<Hyperlink>` opens.
    Href,
    /// `true` asks the native backend to give this widget keyboard focus when
    /// its window appears.
    Focus,
}

/// A font chosen through `FontDialog`. Only the portable subset that maps onto
/// both `QFont` and the widget-level font attributes is carried.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Font {
    pub family: String,
    pub point_size: i32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
}

pub type Prop = (PropKind, PropValue);

#[derive(Clone, Debug, Default)]
pub struct WindowConfig {
    pub title: String,
    pub width: i32,
    pub height: i32,
    pub min_width: i32,
    pub min_height: i32,
    pub resizable: bool,
    pub modal: bool,
    pub margin: i32,
    pub icon: Option<String>,
}

/// A native window handle, stored as an address rather than a raw pointer so the
/// type is `Send`/`Sync` without an `unsafe impl`. The backend is the only place
/// that turns it back into a pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowHandle(pub usize);

impl WindowHandle {
    pub const NULL: WindowHandle = WindowHandle(0);
}

impl Default for WindowHandle {
    fn default() -> Self {
        Self::NULL
    }
}

impl fmt::Display for WindowHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:#x}", self.0)
    }
}

/// A registered `{{ … }}` in a template: which arm of the view's `eval_binding`
/// computes it, and which view fields it reads. The runner re-evaluates it when
/// one of `deps` goes dirty.
#[derive(Clone, Debug)]
pub struct BindingInfo {
    pub id: usize,
    pub deps: Vec<usize>,
}

/// A re-evaluated `{{ … }}` value together with where it lands. `Prop` is a
/// message to the backend; the rest are node fields the layout pass reads and no
/// backend ever sees.
#[derive(Clone, Debug)]
pub enum Bound {
    Prop(PropKind, PropValue),
    Width(i32),
    Height(i32),
    Row(usize),
    Column(usize),
}
