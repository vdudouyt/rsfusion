use crate::shortcut::Shortcut;
use crate::types::*;
use indextree::{Arena, NodeId};
use std::fmt;

/// Identifies an element by its node within a tree *and* the tree it belongs
/// to. Node numbering restarts per tree, so without the tree tag a dialog's
/// elements would collide with the main window's in the backend's widget
/// tables — creating a dialog would overwrite the main window's widget
/// handles, and closing it would drop them.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct EltId(NodeId, u32);

impl EltId {
    pub fn raw(self) -> usize {
        self.0.into()
    }

    /// Which tree this element belongs to.
    pub fn tree(self) -> u32 {
        self.1
    }
}

impl fmt::Debug for EltId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Elt#{}.{}", self.1, self.raw())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WidgetKind {
    Window,
    Container,
    Button,
    Text,
    TextField,
    TextArea,
    Table,
    ComboBox,
    CheckBox,
    ProgressBar,
    TabBar,
    Image,
    Slider,
    RadioButton,
    SpinBox,
    Hyperlink,
    DatePicker,
    ListBox,
    GroupBox,
    HLine,
    VLine,
    Spacer,
    SelfDrawn,
    Splitter,
    Tree,
    RichTextArea,
    DoubleSpinBox,
    ScrollBar,
    TimePicker,
}

impl WidgetKind {
    /// What a widget of this kind wants when the template says nothing, mirroring
    /// the policies the equivalent Qt classes carry. `Container` is the exception:
    /// a container takes whatever its children take, so this is only the fallback
    /// for one with no visible children (see `layout::expands`).
    pub fn default_hor_policy(self) -> Policy {
        match self {
            WidgetKind::Button
            | WidgetKind::Text
            | WidgetKind::CheckBox
            | WidgetKind::RadioButton
            | WidgetKind::Hyperlink
            | WidgetKind::Image
            | WidgetKind::VLine
            | WidgetKind::Container
            | WidgetKind::Splitter
            | WidgetKind::ScrollBar => Policy::Minimum,
            _ => Policy::Expanding,
        }
    }
    pub fn default_vert_policy(self) -> Policy {
        match self {
            WidgetKind::Button
            | WidgetKind::Text
            | WidgetKind::CheckBox
            | WidgetKind::RadioButton
            | WidgetKind::TextField
            | WidgetKind::TextArea
            | WidgetKind::ComboBox
            | WidgetKind::SpinBox
            | WidgetKind::Slider
            | WidgetKind::ProgressBar
            | WidgetKind::TabBar
            | WidgetKind::Hyperlink
            | WidgetKind::HLine
            | WidgetKind::VLine
            | WidgetKind::DatePicker
            | WidgetKind::GroupBox
            | WidgetKind::SelfDrawn
            | WidgetKind::DoubleSpinBox
            | WidgetKind::TimePicker
            | WidgetKind::ScrollBar
            | WidgetKind::Image
            | WidgetKind::Container => Policy::Minimum,
            _ => Policy::Expanding,
        }
    }
}

pub struct Node {
    pub kind: WidgetKind,
    pub props: Vec<(PropKind, PropValue)>,
    /// Every `{{ … }}` on this element — one per interpolated attribute, plus one
    /// for interpolated element text.
    pub bindings: Vec<BindingInfo>,
    pub model_field: Option<usize>,
    /// The field named by `selection=`, which is a different field from the one
    /// `model=` names: a `<Table>` models its rows and reports its selected rows,
    /// and the two are not the same shape. Without this the selection write-back
    /// would aim at [`model_field`](Node::model_field) and be dropped for having
    /// the wrong shape — see [`write_back`](crate::runner::write_back_public).
    pub selection_field: Option<usize>,
    /// Which message this element's `model=` value travels under, copied from the
    /// widget's [`MODEL_PROP`](crate::core::Widget::MODEL_PROP). The update pass
    /// needs it to push a changed model field, and a widget declaring no message
    /// leaves it `None` — see the `#[model]` fields of `Slider` and friends.
    pub model_prop: Option<PropKind>,
    /// Set when the *widget* has reported a value that was never sent to the backend
    /// — a user edit, recorded by [`note_prop`](WidgetTree::note_prop). A backend
    /// keeps its own no-op filter keyed on what it last *received*, so while this is
    /// set that filter is out of date and [`push_model_prop`](WidgetTree::push_model_prop)
    /// has to bust it before a real update can land.
    pub model_noted: bool,
    /// Which alternative of its model this element stands for — a `<RadioButton>`'s
    /// `value=`. Set when the widget declares a `#[model_value]` field. A node that
    /// has one reports *whether it is the chosen alternative* rather than the model's
    /// own value, which is what makes a set of radios sharing one field a group.
    pub model_value: Option<String>,
    pub placement: Placement,
    pub hor_policy: Policy,
    pub vert_policy: Policy,
    /// Whether the template said so. A policy the template did not name is a
    /// default the layout pass is free to derive from the children instead.
    pub hor_policy_explicit: bool,
    pub vert_policy_explicit: bool,
    pub fixed_width: Option<i32>,
    pub fixed_height: Option<i32>,
    /// Floors for the measured natural size. They do not fix an axis by
    /// themselves, so a plain fill layout can still grow the child to its track.
    /// A centred layout may align the child at this measured (floored) size.
    pub min_width: Option<i32>,
    pub min_height: Option<i32>,
    /// `fixed-align="center"` on the containing layout: centre fixed-size and
    /// minimum-constrained children in their cells instead of stretching them
    /// over the whole cell.
    pub fixed_align_center: bool,
    pub tag: Option<String>,
    /// Set when this node is a native widget placed into a table cell. The
    /// table viewport owns its geometry, so our layout skips it.
    pub table_cell: Option<(usize, usize)>,
    pub callback: Option<Box<dyn Fn()>>,
    /// `onchange=` — runs after the edited value has been written to the model.
    pub change_callback: Option<Box<dyn Fn()>>,
    pub row_click_callback: Option<Box<dyn Fn(usize)>>,
    pub row_dbl_click_callback: Option<Box<dyn Fn(usize)>>,
    pub row_right_click_callback: Option<Box<dyn Fn(usize)>>,
    pub header_click_callback: Option<Box<dyn Fn(usize)>>,
    /// Context-menu definition id attached to a visual element.
    pub contextmenu: Option<String>,
    /// Legacy alias of [`contextmenu`](Self::contextmenu), kept in sync.
    pub rowmenu: Option<String>,
    /// Widget-scoped keyboard shortcuts declared as direct `<Shortcut>` children
    /// of this node (or via [`Element::widget_shortcut`](crate::decl::Element::widget_shortcut)).
    pub widget_shortcuts: Vec<Shortcut>,
    /// Per-node shortcut handlers keyed by action name. Kept on the node so two
    /// widgets/components sharing an action name dispatch independently and
    /// handlers are dropped automatically when the node is removed.
    pub widget_shortcut_handlers: Vec<(String, Box<dyn Fn()>)>,
    pub condition: Option<ConditionInfo>,
    pub custom_instance: Option<Box<dyn crate::core::widget::WidgetInstance>>,
    pub self_drawn: Option<Box<dyn crate::canvas::SelfDrawnInstance>>,
}

#[derive(Clone, Debug)]
pub struct ConditionInfo {
    pub id: usize,
    pub deps: Vec<usize>,
}

impl Node {
    fn new(kind: WidgetKind) -> Self {
        let hor_policy = kind.default_hor_policy();
        let vert_policy = kind.default_vert_policy();
        Self {
            kind,
            props: Vec::new(),
            bindings: Vec::new(),
            model_field: None,
            selection_field: None,
            model_prop: None,
            model_noted: false,
            model_value: None,
            placement: Placement::default(),
            hor_policy,
            vert_policy,
            hor_policy_explicit: false,
            vert_policy_explicit: false,
            fixed_width: None,
            fixed_height: None,
            min_width: None,
            min_height: None,
            fixed_align_center: false,
            tag: None,
            table_cell: None,
            callback: None,
            change_callback: None,
            row_click_callback: None,
            row_dbl_click_callback: None,
            row_right_click_callback: None,
            header_click_callback: None,
            contextmenu: None,
            rowmenu: None,
            widget_shortcuts: Vec::new(),
            widget_shortcut_handlers: Vec::new(),
            condition: None,
            custom_instance: None,
            self_drawn: None,
        }
    }

    pub fn get_prop(&self, kind: PropKind) -> Option<&PropValue> {
        self.props.iter().find(|(k, _)| *k == kind).map(|(_, v)| v)
    }
}

#[derive(Clone, Debug)]
pub enum InboundUpdate {
    Create {
        id: EltId,
        parent: Option<EltId>,
        kind: WidgetKind,
    },
    Destroy {
        id: EltId,
    },
    SetProp {
        id: EltId,
        prop: Prop,
    },
    /// Place the native widget `child` into `table` at `(row, column)`.
    SetCell {
        table: EltId,
        child: EltId,
        row: usize,
        column: usize,
    },
    /// Replace the widget-scoped shortcut bindings attached to `id`. Ports
    /// install/remove their native hooks for this target node accordingly.
    SetShortcuts {
        id: EltId,
        shortcuts: Vec<Shortcut>,
    },
}

#[derive(Clone, Debug)]
pub enum OutboundUpdate {
    PropChanged { id: EltId, prop: Prop },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventKind {
    Clicked,
    TextChanged,
    SelectionChanged,
    RowClicked,
    RowDoubleClicked,
    RowRightClicked,
    HeaderClicked,
    CheckToggled,
    ValueChanged,
    TabChanged,
}

#[derive(Clone, Debug)]
pub enum Event {
    Clicked,
    TextChanged(String),
    SelectionChanged(Vec<usize>),
    RowClicked(usize),
    RowDoubleClicked(usize),
    RowRightClicked(usize),
    HeaderClicked(usize),
    CheckToggled(bool),
    ValueChanged(i64),
    ValueChangedFloat(f64),
    TabChanged(usize),
    Tick,
    /// A window- or widget-scoped shortcut action. Ports fire this at the root
    /// node for window shortcuts and at the target node for widget-scoped ones;
    /// the runner dispatches the action through the view's shortcut handler.
    Shortcut(String),
    /// A native menu-bar action was triggered. The string is the `onpressed=`
    /// the template gave it (the method name for `onpressed="#method"`), and is
    /// dispatched to the view's action handlers.
    MenuAction(String),
    /// The window's client area changed size; the layout has to be redone.
    Resized,
    /// Keyboard, text-input or pointer input aimed at a focused self-drawn
    /// widget.
    Input(crate::input::InputEvent),
    /// The unified right-click event from a table/tree visual widget. `row` is
    /// `Some` for a row hit and `None` for empty/outside-row area. On a row hit
    /// the runner first invokes the existing `onrowrightclick` callback and
    /// then opens the node's context menu with the same `MenuContext`.
    /// `x`/`y` are optional backend/port-specific hints, not normalized across
    /// ports.
    ContextMenuRequest {
        row: Option<usize>,
        x: Option<i32>,
        y: Option<i32>,
    },
}

pub struct WidgetTree {
    arena: Arena<Node>,
    updates: Vec<InboundUpdate>,
    root: Option<EltId>,
    last_created: Option<EltId>,
    /// Distinguishes this tree's element ids from every other tree's.
    seq: u32,
    /// Deferred custom-widget callbacks emitted for this tree. Owned by the
    /// tree so there is no process-global queue and rebuilding a tree starts
    /// with a fresh one.
    event_queue: crate::core::EventQueue,
}

static NEXT_TREE_SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

impl WidgetTree {
    pub fn new() -> Self {
        Self {
            arena: Arena::new(),
            updates: Vec::new(),
            root: None,
            last_created: None,
            seq: NEXT_TREE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            event_queue: crate::core::EventQueue::new(),
        }
    }

    /// The tag distinguishing this tree's element ids from other open trees.
    pub fn tree_id(&self) -> u32 {
        self.seq
    }

    /// A handle to this tree's deferred-event queue, shared with callbacks
    /// bound while the tree is built.
    pub fn event_queue(&self) -> crate::core::EventQueue {
        self.event_queue.clone()
    }

    pub fn has_pending_events(&self) -> bool {
        !self.event_queue.is_empty()
    }

    pub fn pending_event_count(&self) -> usize {
        self.event_queue.len()
    }

    pub(crate) fn take_pending_events(&self, limit: usize) -> Vec<Box<dyn FnOnce()>> {
        self.event_queue.take(limit)
    }

    pub(crate) fn clear_pending_events(&self) -> usize {
        self.event_queue.clear()
    }

    pub fn add_node(&mut self, kind: WidgetKind, parent: Option<EltId>) -> EltId {
        self.add_node_inner(kind, parent, None)
    }

    /// Insert a node into a parent at `index`, shifting later siblings right.
    /// The component `<Children/>` splice uses this to keep caller children in
    /// the template's own order.
    pub fn add_node_at(&mut self, kind: WidgetKind, parent: EltId, index: usize) -> EltId {
        self.add_node_inner(kind, Some(parent), Some(index))
    }

    fn add_node_inner(
        &mut self,
        kind: WidgetKind,
        parent: Option<EltId>,
        index: Option<usize>,
    ) -> EltId {
        let node = Node::new(kind);
        let id = EltId(self.arena.new_node(node), self.seq);
        if let Some(p) = parent {
            match index {
                Some(index) => {
                    let count = p.0.children(&self.arena).count();
                    if index >= count {
                        p.0.append(id.0, &mut self.arena);
                    } else {
                        let anchor = p.0.children(&self.arena).nth(index).unwrap();
                        anchor.insert_before(id.0, &mut self.arena);
                    }
                }
                None => p.0.append(id.0, &mut self.arena),
            }
        } else if self.root.is_none() {
            self.root = Some(id);
        }
        self.last_created = Some(id);
        self.updates
            .push(InboundUpdate::Create { id, parent, kind });
        id
    }

    pub fn last_created(&self) -> Option<EltId> {
        self.last_created
    }

    pub fn set_prop(&mut self, id: EltId, kind: PropKind, value: PropValue) {
        if self.record_prop(id, kind, &value) {
            self.updates.push(InboundUpdate::SetProp {
                id,
                prop: (kind, value),
            });
        }
    }

    /// Records a value the widget *already* holds — a user edit on its way into the
    /// model. Emits nothing: the value came from the backend, which does not need to
    /// be told about it.
    ///
    /// This is what stops a `model=` write-back from bouncing off the update pass and
    /// landing back on the widget the user is still editing. Qt moves the caret to the
    /// end on every `setText`, including one that changes no text, so an echo that
    /// costs nothing on paper would jump the cursor mid-word.
    ///
    /// The node is flagged as ahead of the backend, because it now is; see
    /// [`push_model_prop`](WidgetTree::push_model_prop) for why that has to be tracked.
    pub fn note_prop(&mut self, id: EltId, kind: PropKind, value: PropValue) {
        self.record_prop(id, kind, &value);
        if let Some(node) = self.arena.get_mut(id.0) {
            node.get_mut().model_noted = true;
        }
    }

    /// Pushes a `model=` value, reconciling a widget the user has edited since the
    /// last push. Three cases:
    ///
    /// - The value already matches what the widget shows: the change *came from* the
    ///   widget, so sending it back would only move the caret. Nothing to do.
    /// - The widget has drifted from what the backend was last told: state the
    ///   widget's own value out loud first. A backend keeps its own no-op filter keyed
    ///   on what it last received, and while that filter is stale it would drop the
    ///   real update below — a Clear button resetting a field to the value it was born
    ///   with is exactly that shape, and it is invisible from here.
    /// - Otherwise: an ordinary push.
    ///
    /// The extra message costs one redundant `setText` of text the widget already
    /// shows, and only on the first program-driven change after a user edit.
    pub fn push_model_prop(&mut self, id: EltId, kind: PropKind, value: PropValue) {
        // An element standing for one alternative of its model reports whether it is
        // the chosen one, not the model's own value. That is the whole of radio group
        // exclusivity: every button sharing the field re-derives its own state, so
        // selecting one deselects the rest without any native grouping.
        let value = match (self.node(id).model_value.as_deref(), &value) {
            (Some(mine), PropValue::Text(chosen)) => PropValue::Bool(mine == chosen),
            _ => value,
        };
        let current = self.node(id).get_prop(kind).cloned();
        if current.as_ref() == Some(&value) {
            return;
        }
        if self.node(id).model_noted {
            // Not for an alternative-selector: what such a node records is a bool this
            // method *derived*, not a value the model handed over, so there is nothing
            // the backend could be holding a stale copy of. Restating it would push the
            // opposite of the truth for one message — a radio saying it is unchecked
            // immediately before saying it is checked.
            if self.node(id).model_value.is_none() {
                if let Some(current) = current {
                    self.force_prop(id, kind, current);
                }
            }
            self.node_mut(id).model_noted = false;
        }
        self.set_prop(id, kind, value);
    }

    /// [`set_prop`](WidgetTree::set_prop) without the unchanged-value filter. Only
    /// `push_model_prop` wants it, to restate a value a backend's own filter has gone
    /// stale on.
    fn force_prop(&mut self, id: EltId, kind: PropKind, value: PropValue) {
        self.record_prop(id, kind, &value);
        self.updates.push(InboundUpdate::SetProp {
            id,
            prop: (kind, value),
        });
    }

    /// Writes a value into the node's prop table, reporting whether it differed from
    /// what was there. The single place that knows how props are stored, so the
    /// setters above cannot come to disagree about what "unchanged" is. Takes the
    /// value by reference and clones only when it lands: `set_prop` runs for every
    /// node on every pass, and most calls change nothing.
    fn record_prop(&mut self, id: EltId, kind: PropKind, value: &PropValue) -> bool {
        let Some(node) = self.arena.get_mut(id.0) else {
            return false;
        };
        let node = node.get_mut();
        match node.props.iter_mut().find(|(k, _)| *k == kind) {
            Some(entry) => {
                if entry.1 == *value {
                    return false;
                }
                entry.1 = value.clone();
                true
            }
            None => {
                node.props.push((kind, value.clone()));
                true
            }
        }
    }

    pub fn get_prop(&self, id: EltId, kind: PropKind) -> Option<&PropValue> {
        self.arena
            .get(id.0)
            .map(|n| n.get().get_prop(kind))
            .flatten()
    }

    pub fn add_binding(&mut self, id: EltId, binding: BindingInfo) {
        if let Some(node) = self.arena.get_mut(id.0) {
            node.get_mut().bindings.push(binding);
        }
    }

    /// Lands a re-evaluated `{{ … }}` value. A `Prop` is a message the backend
    /// will see; the layout targets only write node fields, which the layout pass
    /// that follows every update reads.
    pub fn apply_bound(&mut self, id: EltId, bound: Bound) {
        match bound {
            Bound::Prop(kind, value) => self.set_prop(id, kind, value),
            Bound::Width(w) => self.set_fixed_size(id, Some(w), None),
            Bound::Height(h) => self.set_fixed_size(id, None, Some(h)),
            Bound::Row(row) => {
                let mut p = self.node(id).placement;
                p.row = row;
                self.set_placement(id, p);
            }
            Bound::Column(column) => {
                let mut p = self.node(id).placement;
                p.column = column;
                self.set_placement(id, p);
            }
        }
    }

    pub fn set_model_field(&mut self, id: EltId, field: usize) {
        if let Some(node) = self.arena.get_mut(id.0) {
            node.get_mut().model_field = Some(field);
        }
    }

    /// The `selection=` half of [`set_model_field`](WidgetTree::set_model_field).
    pub fn set_selection_field(&mut self, id: EltId, field: usize) {
        if let Some(node) = self.arena.get_mut(id.0) {
            node.get_mut().selection_field = Some(field);
        }
    }

    /// Records which message this element's `model=` value travels under, so the
    /// update pass can push the field without knowing the widget's type.
    pub fn set_model_prop(&mut self, id: EltId, prop: PropKind) {
        if let Some(node) = self.arena.get_mut(id.0) {
            node.get_mut().model_prop = Some(prop);
        }
    }

    /// Records which alternative of its model this element stands for — a
    /// `<RadioButton value="…">`. See [`Node::model_value`].
    pub fn set_model_value(&mut self, id: EltId, value: String) {
        if let Some(node) = self.arena.get_mut(id.0) {
            node.get_mut().model_value = Some(value);
        }
    }

    /// Sets both axes, as `size-policy=` does. Per-axis setters exist because a
    /// template that names one axis must leave the other one to be derived.
    pub fn set_size_policy(&mut self, id: EltId, hor: Policy, vert: Policy) {
        self.set_hor_policy(id, hor);
        self.set_vert_policy(id, vert);
    }

    pub fn set_hor_policy(&mut self, id: EltId, hor: Policy) {
        if let Some(node) = self.arena.get_mut(id.0) {
            let node = node.get_mut();
            node.hor_policy = hor;
            node.hor_policy_explicit = true;
        }
    }

    pub fn set_vert_policy(&mut self, id: EltId, vert: Policy) {
        if let Some(node) = self.arena.get_mut(id.0) {
            let node = node.get_mut();
            node.vert_policy = vert;
            node.vert_policy_explicit = true;
        }
    }

    pub fn set_fixed_align_center(&mut self, id: EltId, center: bool) {
        if let Some(node) = self.arena.get_mut(id.0) {
            node.get_mut().fixed_align_center = center;
        }
    }

    pub fn set_fixed_size(&mut self, id: EltId, w: Option<i32>, h: Option<i32>) {
        if let Some(node) = self.arena.get_mut(id.0) {
            if let Some(w) = w {
                node.get_mut().fixed_width = Some(w);
            }
            if let Some(h) = h {
                node.get_mut().fixed_height = Some(h);
            }
        }
    }

    /// Set natural-size floors while preserving the other axis.
    pub fn set_min_size(&mut self, id: EltId, w: Option<i32>, h: Option<i32>) {
        if let Some(node) = self.arena.get_mut(id.0) {
            if let Some(w) = w {
                node.get_mut().min_width = Some(w);
            }
            if let Some(h) = h {
                node.get_mut().min_height = Some(h);
            }
        }
    }

    pub fn set_placement(&mut self, id: EltId, p: Placement) {
        if let Some(node) = self.arena.get_mut(id.0) {
            node.get_mut().placement = p;
        }
    }

    /// Mark `child` as a native widget placed in a table cell. The node remains
    /// in the tree (and is destroyed with the table), but layout ignores it.
    pub fn set_table_cell_in(&mut self, table: EltId, child: EltId, row: usize, column: usize) {
        if self.arena.get(child.0).is_none() || self.node(table).kind != WidgetKind::Table {
            return;
        }
        if let Some(node) = self.arena.get_mut(child.0) {
            node.get_mut().table_cell = Some((row, column));
        }
        self.updates.push(InboundUpdate::SetCell {
            table,
            child,
            row,
            column,
        });
    }

    pub fn set_tag(&mut self, id: EltId, tag: String) {
        if let Some(node) = self.arena.get_mut(id.0) {
            node.get_mut().tag = Some(tag.clone());
        }
        self.updates.push(InboundUpdate::SetProp {
            id,
            prop: (PropKind::Tag, PropValue::Text(tag)),
        });
    }

    pub fn set_callback(&mut self, id: EltId, callback: Box<dyn Fn()>) {
        if let Some(node) = self.arena.get_mut(id.0) {
            node.get_mut().callback = Some(callback);
        }
    }

    pub fn set_change_callback(&mut self, id: EltId, callback: Box<dyn Fn()>) {
        if let Some(node) = self.arena.get_mut(id.0) {
            node.get_mut().change_callback = Some(callback);
        }
    }

    pub fn set_row_click_callback(&mut self, id: EltId, callback: Box<dyn Fn(usize)>) {
        if let Some(node) = self.arena.get_mut(id.0) {
            node.get_mut().row_click_callback = Some(callback);
        }
    }

    pub fn set_row_dbl_click_callback(&mut self, id: EltId, callback: Box<dyn Fn(usize)>) {
        if let Some(node) = self.arena.get_mut(id.0) {
            node.get_mut().row_dbl_click_callback = Some(callback);
        }
    }

    pub fn set_row_right_click_callback(&mut self, id: EltId, callback: Box<dyn Fn(usize)>) {
        if let Some(node) = self.arena.get_mut(id.0) {
            node.get_mut().row_right_click_callback = Some(callback);
        }
    }

    pub fn set_header_click_callback(&mut self, id: EltId, callback: Box<dyn Fn(usize)>) {
        if let Some(node) = self.arena.get_mut(id.0) {
            node.get_mut().header_click_callback = Some(callback);
        }
    }

    /// Attach a context-menu definition id to any visual element.
    pub fn set_contextmenu(&mut self, id: EltId, menu_id: String) {
        if let Some(node) = self.arena.get_mut(id.0) {
            let node = node.get_mut();
            node.contextmenu = Some(menu_id.clone());
            // Keep the legacy field in sync as a compatibility alias.
            node.rowmenu = Some(menu_id);
        }
    }

    /// Compatibility spelling for [`set_contextmenu`](Self::set_contextmenu).
    pub fn set_rowmenu(&mut self, id: EltId, menu_id: String) {
        self.set_contextmenu(id, menu_id);
    }

    /// Attach one widget-scoped shortcut binding to `id` and notify the backend.
    pub fn add_widget_shortcut(&mut self, id: EltId, shortcut: Shortcut) {
        if let Some(node) = self.arena.get_mut(id.0) {
            let node = node.get_mut();
            node.widget_shortcuts.push(shortcut);
            let shortcuts = node.widget_shortcuts.clone();
            self.updates
                .push(InboundUpdate::SetShortcuts { id, shortcuts });
        }
    }

    /// The widget-scoped shortcut bindings attached to `id`.
    pub fn widget_shortcuts(&self, id: EltId) -> &[Shortcut] {
        if self.contains(id) {
            self.node(id).widget_shortcuts.as_slice()
        } else {
            &[]
        }
    }

    /// Attach the target-node handler for one widget-shortcut action.
    pub fn set_widget_shortcut_handler(
        &mut self,
        id: EltId,
        action: String,
        handler: Box<dyn Fn()>,
    ) {
        if let Some(node) = self.arena.get_mut(id.0) {
            let handlers = &mut node.get_mut().widget_shortcut_handlers;
            if let Some(existing) = handlers.iter_mut().find(|(name, _)| *name == action) {
                existing.1 = handler;
            } else {
                handlers.push((action, handler));
            }
        }
    }

    /// Whether `id` carries a widget-scoped handler for `action`.
    pub fn has_widget_shortcut_handler(&self, id: EltId, action: &str) -> bool {
        self.contains(id)
            && self
                .node(id)
                .widget_shortcut_handlers
                .iter()
                .any(|(name, _)| name == action)
    }

    /// Invoke the widget-scoped handler attached to `id` for `action`, if any.
    pub fn invoke_widget_shortcut(&self, id: EltId, action: &str) -> bool {
        if !self.contains(id) {
            return false;
        }
        let node = self.node(id);
        if let Some((_, handler)) = node
            .widget_shortcut_handlers
            .iter()
            .find(|(name, _)| name == action)
        {
            handler();
            true
        } else {
            false
        }
    }

    pub fn set_condition(&mut self, id: EltId, cond: ConditionInfo) {
        if let Some(node) = self.arena.get_mut(id.0) {
            node.get_mut().condition = Some(cond);
        }
    }

    pub fn conditions(&self) -> Vec<(EltId, &ConditionInfo)> {
        self.all_nodes()
            .into_iter()
            .filter_map(|id| self.node(id).condition.as_ref().map(|c| (id, c)))
            .collect()
    }

    /// Every node naming a view field through `pick`, paired with the field.
    fn nodes_with_field(&self, pick: fn(&Node) -> Option<usize>) -> Vec<(EltId, usize)> {
        self.all_nodes()
            .into_iter()
            .filter_map(|id| pick(self.node(id)).map(|f| (id, f)))
            .collect()
    }

    pub fn nodes_with_selection_field(&self) -> Vec<(EltId, usize)> {
        self.nodes_with_field(|n| n.selection_field)
    }

    pub fn nodes_with_model_field(&self) -> Vec<(EltId, usize)> {
        self.nodes_with_field(|n| n.model_field)
    }

    pub fn node(&self, id: EltId) -> &Node {
        self.arena
            .get(id.0)
            .map(|n| n.get())
            .expect("invalid EltId")
    }

    pub fn node_mut(&mut self, id: EltId) -> &mut Node {
        self.arena
            .get_mut(id.0)
            .map(|n| n.get_mut())
            .expect("invalid EltId")
    }

    pub fn parent(&self, id: EltId) -> Option<EltId> {
        id.0.parent(&self.arena).map(|n| EltId(n, self.seq))
    }

    pub fn children(&self, id: EltId) -> Vec<EltId> {
        id.0.children(&self.arena)
            .map(|n| EltId(n, self.seq))
            .collect()
    }

    pub fn descendants(&self, id: EltId) -> Vec<EltId> {
        id.0.descendants(&self.arena)
            .map(|n| EltId(n, self.seq))
            .collect()
    }

    pub fn root(&self) -> Option<EltId> {
        self.root
    }

    pub fn pull_updates(&mut self) -> Vec<InboundUpdate> {
        std::mem::take(&mut self.updates)
    }

    /// Whether `id` still names a live node. A repeat uses this to drop entries
    /// whose containers were removed by an enclosing repeat.
    ///
    /// `Arena::get` ignores removed tombstones and stamps, so check both; a
    /// freed slot can stay in the arena or be reused by a later node.
    pub fn contains(&self, id: EltId) -> bool {
        id.1 == self.seq
            && self.arena.get(id.0).is_some_and(|node| !node.is_removed())
            && self
                .arena
                .get(id.0)
                .is_some_and(|_| !id.0.is_removed(&self.arena))
    }

    /// Remove `id` and its whole subtree, telling the backend to destroy each
    /// node. Used by relations that rebuild their children, such as a repeat.
    pub fn remove_subtree(&mut self, id: EltId) {
        if self.arena.get(id.0).is_none() {
            return;
        }
        let mut ids = Vec::with_capacity(1);
        ids.push(id);
        ids.extend(self.descendants(id).into_iter().filter(|desc| *desc != id));
        for removed in ids {
            self.updates.push(InboundUpdate::Destroy { id: removed });
        }
        if self.root == Some(id) {
            self.root = None;
        }
        if self.last_created == Some(id) {
            self.last_created = None;
        }
        id.0.remove_subtree(&mut self.arena);
    }

    /// Remove every child of `id`, leaving the node itself in place. The
    /// children are destroyed shallow-to-deep as [`remove_subtree`] does.
    ///
    /// [`remove_subtree`]: WidgetTree::remove_subtree
    pub fn remove_children(&mut self, id: EltId) {
        for child in self.children(id) {
            self.remove_subtree(child);
        }
    }

    pub fn all_nodes(&self) -> Vec<EltId> {
        let Some(root) = self.root else {
            return Vec::new();
        };
        let mut ids = vec![root];
        for child in self.descendants(root) {
            if child != root {
                ids.push(child);
            }
        }
        ids
    }

    pub fn bindings_with_deps(&self) -> Vec<(EltId, &BindingInfo)> {
        self.all_nodes()
            .into_iter()
            .flat_map(|id| self.node(id).bindings.iter().map(move |b| (id, b)))
            .collect()
    }

    /// Make each `TabBox` show only its selected page. The tab bar is the first
    /// `TabBar` child; every other child is a page wrapper. Called before layout,
    /// because a page is a normal container whose visibility is driven by the
    /// index, not a native stacked widget.
    pub fn sync_tab_box(&mut self) {
        let hosts: Vec<EltId> = self
            .all_nodes()
            .into_iter()
            .filter(|&id| self.node(id).tag.as_deref() == Some("TabBox"))
            .collect();
        for host in hosts {
            let selected = match self.get_prop(host, PropKind::SelectedIndex) {
                Some(PropValue::Int(index)) if *index >= 0 => *index as usize,
                _ => 0,
            };
            let mut page = 0usize;
            for child in self.children(host) {
                if self.node(child).kind == WidgetKind::TabBar {
                    continue;
                }
                let active = page == selected;
                self.set_prop(child, PropKind::Visible, PropValue::Bool(active));
                if !active {
                    // The native parent is the window, not the logical panel,
                    // so hiding the panel alone would leave its descendants on
                    // screen. Collapse the whole inactive subtree; the next
                    // layout restores it when the page is selected.
                    for descendant in self.descendants(child) {
                        self.set_prop(
                            descendant,
                            PropKind::Geometry,
                            PropValue::Rect(Rect {
                                x: 0,
                                y: 0,
                                width: 0,
                                height: 0,
                            }),
                        );
                    }
                }
                page += 1;
            }
        }
    }

    /// A `TabBar` click updates its parent `TabBox` even when the template did
    /// not bind the selection to a view field.
    pub fn select_tab_box(&mut self, tab_bar: EltId, index: usize) {
        let Some(parent) = self.parent(tab_bar) else {
            return;
        };
        if self.node(parent).tag.as_deref() != Some("TabBox") {
            return;
        }
        self.set_prop(
            parent,
            PropKind::SelectedIndex,
            PropValue::Int(index as i64),
        );
    }
}

impl Default for WidgetTree {
    fn default() -> Self {
        Self::new()
    }
}
