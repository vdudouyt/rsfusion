//! The relation-level API the XML frontend lowers to.
//!
//! XML is a convenient notation, not the runtime model. Before a macro can
//! translate a template, the library has to be able to say the same things
//! directly in Rust: which node is whose child, which attribute is a literal and
//! which is a `{{ … }}` binding, which element is conditional, which one repeats,
//! which field a `model=` names, and which view method an `on*=` calls. This
//! module is that vocabulary.
//!
//! The mapping is deliberately one-to-one:
//!
//! | XML | API |
//! |---|---|
//! | `<VStack spacing="30"> … </VStack>` | `ui.vstack().spacing(30).with(\|ui\| …)` |
//! | `{{ count }}` | `.expr(&[COUNT], \|s\| format!(…))` |
//! | `if="show"` | `.when(&[SHOW], \|s\| *s.show.get())` |
//! | `ng-repeat="row in rows"` | `ui.repeat(ROWS, \|s\| s.rows.get().to_vec(), \|ui, row\| …)` |
//! | `model="name"` | `.model(NAME)` |
//! | `selection="picked"` | `.selection(PICKED)` |
//! | `onclick="#increment"` | `.on_click(App::increment)` |
//! | `<Option>one</Option>` | `.option("one")` |
//! | `<Column name="Name" weight="2"/>` | `.column("Name", Some(2))` |
//!
//! The state lives behind an `Rc<RefCell<_>>` owned by [`Declarative`]. Callbacks
//! and bindings receive a normal `&S` / `&mut S`, so the examples need no raw
//! pointers and the crate can keep `unsafe_code = "deny"` outside `ports`.
//!
//! Field indices are the view's own business: a derive macro will assign them in
//! declaration order, while these examples declare them as `const`s beside the
//! struct.

use crate::canvas::{mount_self_drawn, SelfDrawn};
use crate::core::attr::ToPropValue;
use crate::core::collection::Collection;
use crate::core::scalar::{sync_selection, ApplyPropChange, FromPropValue, Scalar, SyncModel};
use crate::core::view::View;
use crate::tree::{ConditionInfo, EltId, WidgetKind, WidgetTree};
use crate::types::{
    BindingInfo, Bound, Color, Policy, Prop, PropKind, PropValue, SelRange, WindowConfig,
};
use std::cell::{Ref, RefCell, RefMut};
use std::marker::PhantomData;
use std::rc::Rc;

// ── Field plumbing ────────────────────────────────────────────────────────

/// A view field the runtime can inspect without knowing its concrete type.
///
/// `Scalar` and `Collection` implement this. A derive macro would generate the
/// same three pieces of information from the field declaration: how to test and
/// clear its dirty bit, how to write a user edit back, and how to push it to a
/// widget that named it with `model=` or `selection=`.
pub trait FieldValue {
    fn is_dirty(&self) -> bool;
    fn clear_dirty(&mut self);
    fn apply(&mut self, value: &PropValue);
    fn sync_model(&mut self, tree: &mut WidgetTree, id: EltId);
    fn sync_selection(&mut self, _tree: &mut WidgetTree, _id: EltId) {}
}

impl<T> FieldValue for Scalar<T>
where
    T: FromPropValue + ToPropValue + 'static,
{
    fn is_dirty(&self) -> bool {
        Scalar::is_dirty(self)
    }

    fn clear_dirty(&mut self) {
        Scalar::clear_dirty(self);
    }

    fn apply(&mut self, value: &PropValue) {
        ApplyPropChange::apply_prop_change(self, value);
    }

    fn sync_model(&mut self, tree: &mut WidgetTree, id: EltId) {
        SyncModel::sync_model(self, tree, id);
    }

    fn sync_selection(&mut self, tree: &mut WidgetTree, id: EltId) {
        sync_selection(self, tree, id);
    }
}

impl<T> FieldValue for Collection<T>
where
    T: Clone + 'static,
    Vec<T>: ToPropValue,
{
    fn is_dirty(&self) -> bool {
        Collection::is_dirty(self)
    }

    fn clear_dirty(&mut self) {
        Collection::clear_dirty(self);
    }

    fn apply(&mut self, _value: &PropValue) {
        // A collection is filled by the program, never by a widget edit.
    }

    fn sync_model(&mut self, tree: &mut WidgetTree, id: EltId) {
        SyncModel::sync_model(self, tree, id);
    }
}

struct FieldEntry<S: 'static> {
    index: usize,
    is_dirty: Box<dyn Fn(&S) -> bool>,
    clear: Box<dyn Fn(&mut S)>,
    apply: Box<dyn Fn(&mut S, &PropValue)>,
    sync_model: Box<dyn Fn(&mut S, &mut WidgetTree, EltId)>,
    sync_selection: Box<dyn Fn(&mut S, &mut WidgetTree, EltId)>,
}

// ── Bindings and conditions ───────────────────────────────────────────────

struct BindingEntry<S: 'static> {
    eval: Box<dyn Fn(&S) -> Bound>,
}

struct ConditionEntry<S: 'static> {
    eval: Box<dyn Fn(&S) -> bool>,
}

/// A value written into an attribute. `Literal` is an ordinary XML attribute;
/// `expr` is the `{{ … }}` form whose dependencies decide when to re-evaluate it.
pub enum PropSource<S: 'static> {
    Literal(PropValue),
    Bound {
        deps: Vec<usize>,
        eval: Rc<dyn Fn(&S) -> PropValue>,
    },
}

impl<S: 'static> PropSource<S> {
    pub fn expr(deps: &[usize], f: impl Fn(&S) -> PropValue + 'static) -> Self {
        Self::Bound {
            deps: deps.to_vec(),
            eval: Rc::new(f),
        }
    }
}

/// The text content of an element, or one item of a repeating list.
pub enum TextSource<S: 'static> {
    Literal(String),
    Bound {
        deps: Vec<usize>,
        eval: Rc<dyn Fn(&S) -> String>,
    },
}

impl<S: 'static> TextSource<S> {
    pub fn literal(text: impl Into<String>) -> Self {
        Self::Literal(text.into())
    }

    pub fn expr(deps: &[usize], f: impl Fn(&S) -> String + 'static) -> Self {
        Self::Bound {
            deps: deps.to_vec(),
            eval: Rc::new(f),
        }
    }

    fn eval(&self, state: &S) -> String {
        match self {
            Self::Literal(text) => text.clone(),
            Self::Bound { eval, .. } => eval(state),
        }
    }

    fn deps(&self) -> &[usize] {
        match self {
            Self::Literal(_) => &[],
            Self::Bound { deps, .. } => deps,
        }
    }
}

// Manual `Clone`: the derived bound would incorrectly require `S: Clone`, while
// only the `Rc`/`Vec` payload is cloned.
impl<S: 'static> Clone for TextSource<S> {
    fn clone(&self) -> Self {
        match self {
            Self::Literal(text) => Self::Literal(text.clone()),
            Self::Bound { deps, eval } => Self::Bound {
                deps: deps.clone(),
                eval: Rc::clone(eval),
            },
        }
    }
}

impl<S: 'static> Clone for PropSource<S> {
    fn clone(&self) -> Self {
        match self {
            Self::Literal(value) => Self::Literal(value.clone()),
            Self::Bound { deps, eval } => Self::Bound {
                deps: deps.clone(),
                eval: Rc::clone(eval),
            },
        }
    }
}

impl<S: 'static> From<&str> for TextSource<S> {
    fn from(value: &str) -> Self {
        Self::Literal(value.to_string())
    }
}

impl<S: 'static> From<String> for TextSource<S> {
    fn from(value: String) -> Self {
        Self::Literal(value)
    }
}

impl<S: 'static> From<&String> for TextSource<S> {
    fn from(value: &String) -> Self {
        Self::Literal(value.clone())
    }
}

impl<S: 'static> From<PropValue> for PropSource<S> {
    fn from(value: PropValue) -> Self {
        Self::Literal(value)
    }
}

impl<S: 'static> From<&str> for PropSource<S> {
    fn from(value: &str) -> Self {
        Self::Literal(PropValue::Text(value.to_string()))
    }
}

impl<S: 'static> From<String> for PropSource<S> {
    fn from(value: String) -> Self {
        Self::Literal(PropValue::Text(value))
    }
}

impl<S: 'static> From<&String> for PropSource<S> {
    fn from(value: &String) -> Self {
        Self::Literal(PropValue::Text(value.clone()))
    }
}

impl<S: 'static> From<i32> for PropSource<S> {
    fn from(value: i32) -> Self {
        Self::Literal(PropValue::Int(value as i64))
    }
}

impl<S: 'static> From<i64> for PropSource<S> {
    fn from(value: i64) -> Self {
        Self::Literal(PropValue::Int(value))
    }
}

impl<S: 'static> From<bool> for PropSource<S> {
    fn from(value: bool) -> Self {
        Self::Literal(PropValue::Bool(value))
    }
}

impl<S: 'static> From<Color> for PropSource<S> {
    fn from(value: Color) -> Self {
        Self::Literal(PropValue::Color(value))
    }
}

impl<S: 'static> From<SelRange> for PropSource<S> {
    fn from(value: SelRange) -> Self {
        Self::Literal(PropValue::SelRange(value))
    }
}

impl<S: 'static> From<Vec<String>> for PropSource<S> {
    fn from(value: Vec<String>) -> Self {
        Self::Literal(PropValue::Options(value))
    }
}

impl<S: 'static> From<Vec<Vec<String>>> for PropSource<S> {
    fn from(value: Vec<Vec<String>>) -> Self {
        Self::Literal(PropValue::Rows(value))
    }
}

impl<S: 'static> From<Vec<usize>> for PropSource<S> {
    fn from(value: Vec<usize>) -> Self {
        Self::Literal(PropValue::Selection(value))
    }
}

// ── Repeat plumbing ───────────────────────────────────────────────────────

trait Rebuild<S: 'static> {
    fn rebuild(&self, state: &S, ui: &mut Ui<'_, S>);
}

struct RepeatImpl<S: 'static, T: 'static, I, B> {
    items: I,
    body: B,
    marker: PhantomData<(fn() -> S, fn() -> T)>,
}

impl<S, T, I, B> Rebuild<S> for RepeatImpl<S, T, I, B>
where
    S: 'static,
    T: 'static,
    I: Fn(&S) -> Vec<T>,
    B: for<'a> Fn(&mut Ui<'a, S>, &T),
{
    fn rebuild(&self, state: &S, ui: &mut Ui<'_, S>) {
        for item in (self.items)(state) {
            (self.body)(ui, &item);
        }
    }
}

struct RepeatEntry<S: 'static> {
    container: EltId,
    field: usize,
    rebuild: Box<dyn Rebuild<S>>,
}

// ── Declarative view ──────────────────────────────────────────────────────

/// A view built from relations instead of an XML file.
pub struct Declarative<S: 'static> {
    state: Rc<RefCell<S>>,
    build: Box<dyn for<'a> Fn(&mut Ui<'a, S>)>,
    fields: Vec<FieldEntry<S>>,
    bindings: Vec<BindingEntry<S>>,
    conditions: Vec<ConditionEntry<S>>,
    repeats: Vec<RepeatEntry<S>>,
    config: Option<WindowConfig>,
    on_init: Option<Box<dyn Fn(&mut S)>>,
}

impl<S: 'static> Declarative<S> {
    pub fn new(state: S, build: impl for<'a> Fn(&mut Ui<'a, S>) + 'static) -> Self {
        Self {
            state: Rc::new(RefCell::new(state)),
            build: Box::new(build),
            fields: Vec::new(),
            bindings: Vec::new(),
            conditions: Vec::new(),
            repeats: Vec::new(),
            config: None,
            on_init: None,
        }
    }

    /// Register a field under the index bindings will name in their `deps`.
    pub fn field<F>(
        mut self,
        index: usize,
        get: fn(&S) -> &F,
        get_mut: fn(&mut S) -> &mut F,
    ) -> Self
    where
        F: FieldValue + 'static,
    {
        self.fields.push(FieldEntry {
            index,
            is_dirty: Box::new(move |s| get(s).is_dirty()),
            clear: Box::new(move |s| get_mut(s).clear_dirty()),
            apply: Box::new(move |s, value| get_mut(s).apply(value)),
            sync_model: Box::new(move |s, tree, id| get_mut(s).sync_model(tree, id)),
            sync_selection: Box::new(move |s, tree, id| get_mut(s).sync_selection(tree, id)),
        });
        self
    }

    pub fn on_init(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.on_init = Some(Box::new(f));
        self
    }

    pub fn state(&self) -> Ref<'_, S> {
        self.state.borrow()
    }

    /// Mutate the controller from program code. This is the `view.name.set(…)`
    /// half of a model binding: the field's dirty bit makes the next update pass
    /// push it to every widget that named it.
    pub fn state_mut(&mut self) -> RefMut<'_, S> {
        self.state.borrow_mut()
    }

    fn sync_models(&mut self, tree: &mut WidgetTree) {
        let model_nodes = tree.nodes_with_model_field();
        let selection_nodes = tree.nodes_with_selection_field();
        let mut state = self.state.borrow_mut();
        for (id, field) in model_nodes {
            if let Some(entry) = self.fields.iter().find(|entry| entry.index == field) {
                (entry.sync_model)(&mut state, tree, id);
            }
        }
        for (id, field) in selection_nodes {
            if let Some(entry) = self.fields.iter().find(|entry| entry.index == field) {
                (entry.sync_selection)(&mut state, tree, id);
            }
        }
    }

    fn rebuild_repeats(&mut self, tree: &mut WidgetTree) {
        if self.repeats.is_empty() {
            return;
        }

        let mut old = std::mem::take(&mut self.repeats);
        let mut kept = Vec::with_capacity(old.len());
        for entry in old.drain(..) {
            // An enclosing repeat may have destroyed this repeat's container
            // already; its entry has nothing left to drive.
            if !tree.contains(entry.container) {
                continue;
            }

            let dirty = self
                .fields
                .iter()
                .find(|field| field.index == entry.field)
                .is_some_and(|field| (field.is_dirty)(&self.state.borrow()));

            if !dirty {
                kept.push(entry);
                continue;
            }

            tree.remove_children(entry.container);
            let mut ui = Ui {
                tree: &mut *tree,
                bindings: &mut self.bindings,
                conditions: &mut self.conditions,
                repeats: &mut kept,
                state: Rc::clone(&self.state),
                parent: Some(entry.container),
                config: &mut self.config,
            };
            let state = self.state.borrow();
            entry.rebuild.rebuild(&state, &mut ui);
            // The entry describes the container, not the children that were just
            // replaced, so it survives the rebuild and can react to the next
            // collection change.
            kept.push(entry);
        }
        // Nested repeats whose containers an enclosing repeat removed are stale,
        // even if they were processed before their ancestor in this pass.
        kept.retain(|entry| tree.contains(entry.container));
        self.repeats = kept;
    }
}

impl<S: 'static> View for Declarative<S> {
    fn view(&mut self) -> WidgetTree {
        let mut tree = WidgetTree::new();
        self.bindings.clear();
        self.conditions.clear();
        self.repeats.clear();
        self.config = None;

        {
            let mut ui = Ui {
                tree: &mut tree,
                bindings: &mut self.bindings,
                conditions: &mut self.conditions,
                repeats: &mut self.repeats,
                state: Rc::clone(&self.state),
                parent: None,
                config: &mut self.config,
            };
            (self.build)(&mut ui);
        }
        tree
    }

    fn eval_binding(&self, id: usize) -> Bound {
        (self.bindings[id].eval)(&self.state.borrow())
    }

    fn eval_condition(&self, id: usize) -> bool {
        (self.conditions[id].eval)(&self.state.borrow())
    }

    fn dirty_fields(&self) -> Vec<usize> {
        let state = self.state.borrow();
        self.fields
            .iter()
            .filter(|field| (field.is_dirty)(&state))
            .map(|field| field.index)
            .collect()
    }

    fn clear_dirty(&mut self) {
        let mut state = self.state.borrow_mut();
        for field in &self.fields {
            (field.clear)(&mut state);
        }
    }

    fn apply_prop_change(&mut self, field: usize, prop: Prop) {
        let (_, value) = prop;
        if let Some(entry) = self.fields.iter().find(|entry| entry.index == field) {
            let mut state = self.state.borrow_mut();
            (entry.apply)(&mut state, &value);
        }
    }

    fn sync_collections(&mut self, tree: &mut WidgetTree) {
        // Models first, then any repeat that changed, then models again for the
        // children the repeat just created. The second pass is a no-op for the
        // nodes the first one already settled.
        self.sync_models(tree);
        self.rebuild_repeats(tree);
        self.sync_models(tree);
    }

    fn on_init(&mut self) {
        if let Some(on_init) = &self.on_init {
            on_init(&mut self.state.borrow_mut());
        }
    }

    fn window_config(&self) -> Option<WindowConfig> {
        self.config.clone()
    }
}

// ── Builder surface ───────────────────────────────────────────────────────

/// The element factory passed to a [`Declarative`] build function.
pub struct Ui<'a, S: 'static> {
    tree: &'a mut WidgetTree,
    bindings: &'a mut Vec<BindingEntry<S>>,
    conditions: &'a mut Vec<ConditionEntry<S>>,
    repeats: &'a mut Vec<RepeatEntry<S>>,
    state: Rc<RefCell<S>>,
    parent: Option<EltId>,
    config: &'a mut Option<WindowConfig>,
}

impl<'a, S: 'static> Ui<'a, S> {
    fn element(&mut self, kind: WidgetKind) -> Element<'_, 'a, S> {
        let id = self.tree.add_node(kind, self.parent);
        Element {
            ui: self,
            id,
            kind,
            items: Vec::new(),
            item_prop: default_item_prop(kind),
            item_binding: None,
        }
    }

    pub fn state(&self) -> Ref<'_, S> {
        self.state.borrow()
    }

    // ── Windows and containers ───────────────────────────────────────────

    pub fn window(&mut self) -> Element<'_, 'a, S> {
        let id = self.tree.add_node(WidgetKind::Window, None);
        Element {
            ui: self,
            id,
            kind: WidgetKind::Window,
            items: Vec::new(),
            item_prop: None,
            item_binding: None,
        }
    }

    pub fn vstack(&mut self) -> Element<'_, 'a, S> {
        let mut element = self.element(WidgetKind::Container);
        element = element.tag("VStack");
        element
    }

    pub fn hstack(&mut self) -> Element<'_, 'a, S> {
        let mut element = self.element(WidgetKind::Container);
        element = element.tag("HStack");
        element
    }

    pub fn grid(&mut self) -> Element<'_, 'a, S> {
        let mut element = self.element(WidgetKind::Container);
        element = element.tag("Grid");
        element
    }

    pub fn group_box(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::GroupBox)
    }

    // ── Leaves ────────────────────────────────────────────────────────────

    pub fn text(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::Text)
    }

    pub fn button(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::Button)
    }

    pub fn check_box(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::CheckBox)
    }

    pub fn radio_button(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::RadioButton)
    }

    pub fn text_field(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::TextField)
    }

    pub fn text_area(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::TextArea)
    }

    pub fn combo_box(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::ComboBox)
    }

    pub fn list_box(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::ListBox)
    }

    pub fn tab_bar(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::TabBar)
    }

    pub fn slider(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::Slider)
    }

    pub fn spin_box(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::SpinBox)
    }

    pub fn progress_bar(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::ProgressBar)
    }

    pub fn date_picker(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::DatePicker)
    }

    pub fn hyperlink(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::Hyperlink)
    }

    pub fn image(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::Image)
    }

    pub fn hline(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::HLine)
    }

    pub fn spacer(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::Spacer)
    }

    pub fn table(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::Table)
    }

    /// Mount a self-painted widget. Its `size()` supplies the natural size; a
    /// `width=`/`height=` on the returned element overrides it, exactly as in
    /// the template spelling.
    pub fn self_drawn<W: SelfDrawn>(&mut self, widget: W) -> Element<'_, 'a, S> {
        let id = self.tree.add_node(WidgetKind::SelfDrawn, self.parent);
        self.tree.node_mut(id).self_drawn = Some(mount_self_drawn(widget));
        Element {
            ui: self,
            id,
            kind: WidgetKind::SelfDrawn,
            items: Vec::new(),
            item_prop: None,
            item_binding: None,
        }
    }

    /// `ng-repeat`: a container whose children are rebuilt from `field` whenever
    /// that collection changes.
    ///
    /// The container is a plain `VStack`; use a `when` on its children, or a
    /// nested `repeat`, for the usual list-of-widgets shapes. Rebuilding destroys
    /// the old child nodes, so no stale rows survive.
    pub fn repeat<T, I, B>(&mut self, field: usize, items: I, body: B) -> Element<'_, 'a, S>
    where
        T: 'static,
        I: Fn(&S) -> Vec<T> + 'static,
        B: for<'u> Fn(&mut Ui<'u, S>, &T) + 'static,
    {
        let id = self.tree.add_node(WidgetKind::Container, self.parent);
        self.tree.set_tag(id, "VStack".to_string());

        let current = (items)(&self.state.borrow());
        let old_parent = self.parent;
        self.parent = Some(id);
        for item in &current {
            (body)(self, item);
        }
        self.parent = old_parent;

        self.repeats.push(RepeatEntry {
            container: id,
            field,
            rebuild: Box::new(RepeatImpl::<S, T, I, B> {
                items,
                body,
                marker: PhantomData,
            }),
        });

        Element {
            ui: self,
            id,
            kind: WidgetKind::Container,
            items: Vec::new(),
            item_prop: None,
            item_binding: None,
        }
    }
}

/// A handle to one node. Setters configure the node and return it, so a template
/// can be written top-down:
///
/// ```ignore
/// ui.vstack().spacing(10).with(|ui| {
///     ui.text().expr(&[COUNT], |s| format!("Clicked {} times", s.count.get()));
///     ui.button().text("Click").on_click(App::increment);
/// });
/// ```
pub struct Element<'u, 'a, S: 'static> {
    ui: &'u mut Ui<'a, S>,
    id: EltId,
    kind: WidgetKind,
    items: Vec<Vec<TextSource<S>>>,
    item_prop: Option<PropKind>,
    item_binding: Option<usize>,
}

impl<'u, 'a, S: 'static> Element<'u, 'a, S> {
    /// Give the element children. The template's nesting is this call.
    pub fn with(self, children: impl FnOnce(&mut Ui<'a, S>)) -> Self {
        let old_parent = self.ui.parent;
        self.ui.parent = Some(self.id);
        children(&mut *self.ui);
        self.ui.parent = old_parent;
        self
    }

    // ── Relations ─────────────────────────────────────────────────────────

    /// `if="…"`: hide/show the node without removing it, re-evaluating when one
    /// of `deps` changes.
    pub fn when(self, deps: &[usize], predicate: impl Fn(&S) -> bool + 'static) -> Self {
        let predicate = Rc::new(predicate);
        let visible = predicate(&self.ui.state.borrow());
        self.ui
            .tree
            .set_prop(self.id, PropKind::Visible, PropValue::Bool(visible));

        let id = self.ui.conditions.len();
        let eval = Rc::clone(&predicate);
        self.ui.conditions.push(ConditionEntry {
            eval: Box::new(move |state| eval(state)),
        });
        self.ui.tree.set_condition(
            self.id,
            ConditionInfo {
                id,
                deps: deps.to_vec(),
            },
        );
        self
    }

    /// `model="field"`: make the widget the two-way view of a field. The message
    /// the field travels under is chosen from the widget kind.
    pub fn model(self, field: usize) -> Self {
        self.ui.tree.set_model_field(self.id, field);
        if let Some(kind) = model_prop(self.kind) {
            self.ui.tree.set_model_prop(self.id, kind);
        }
        self
    }

    /// `selection="field"`: a table/list selection is a different field from its
    /// rows, so it is registered separately from `model`.
    pub fn selection(self, field: usize) -> Self {
        self.ui.tree.set_selection_field(self.id, field);
        self
    }

    /// The alternative a `<RadioButton>` stands for inside its shared model.
    pub fn value(self, value: impl Into<String>) -> Self {
        self.ui.tree.set_model_value(self.id, value.into());
        self
    }

    // ── Text and attributes ───────────────────────────────────────────────

    /// Set the element's text content: `<Text>Hello</Text>` or
    /// `<Button>Click</Button>`.
    pub fn text(mut self, value: impl Into<TextSource<S>>) -> Self {
        self.set_text(value.into());
        self
    }

    /// The `{{ … }}` form of [`text`](Self::text).
    pub fn expr(self, deps: &[usize], f: impl Fn(&S) -> String + 'static) -> Self {
        self.text(TextSource::expr(deps, f))
    }

    /// Set any message-bearing attribute. This is the low-level target the XML
    /// macro will use for typed attributes.
    pub fn attr(mut self, kind: PropKind, value: impl Into<PropSource<S>>) -> Self {
        self.set_prop(kind, value.into());
        self
    }

    /// The `{{ … }}` form of [`attr`](Self::attr).
    pub fn attr_expr(
        mut self,
        kind: PropKind,
        deps: &[usize],
        f: impl Fn(&S) -> PropValue + 'static,
    ) -> Self {
        self.set_prop(kind, PropSource::expr(deps, f));
        self
    }

    pub fn spacing(self, value: i32) -> Self {
        self.attr(PropKind::Spacing, value)
    }

    pub fn placeholder(self, value: impl Into<TextSource<S>>) -> Self {
        self.text_attr(PropKind::Placeholder, value)
    }

    pub fn password(self, value: bool) -> Self {
        self.attr(PropKind::Password, value)
    }

    pub fn selrange(self, value: SelRange) -> Self {
        self.attr(PropKind::SelRange, value)
    }

    pub fn min(self, value: i64) -> Self {
        self.attr(PropKind::Min, value)
    }

    pub fn max(self, value: i64) -> Self {
        self.attr(PropKind::Max, value)
    }

    pub fn fgcolor(self, value: Color) -> Self {
        self.attr(PropKind::FgColor, value)
    }

    pub fn bgcolor(self, value: Color) -> Self {
        self.attr(PropKind::BgColor, value)
    }

    pub fn icon(self, value: impl Into<TextSource<S>>) -> Self {
        self.text_attr(PropKind::Icon, value)
    }

    pub fn default(self, value: bool) -> Self {
        self.attr(PropKind::Default, value)
    }

    pub fn title(mut self, value: impl Into<TextSource<S>>) -> Self {
        let value = value.into();
        if matches!(self.kind, WidgetKind::Window) {
            if let TextSource::Literal(text) = &value {
                self.window_config().title = text.clone();
            }
        }
        self.text_attr(PropKind::Title, value)
    }

    pub fn label(self, value: impl Into<TextSource<S>>) -> Self {
        self.title(value)
    }

    pub fn options(self, values: Vec<String>) -> Self {
        self.attr(PropKind::Options, values)
    }

    pub fn tabs(self, values: Vec<String>) -> Self {
        self.attr(PropKind::Options, values)
    }

    // ── Item children: Option, Tab, Column ────────────────────────────────

    pub fn option(mut self, text: impl Into<TextSource<S>>) -> Self {
        self.items.push(vec![text.into()]);
        self.sync_items();
        self
    }

    pub fn tab(mut self, text: impl Into<TextSource<S>>) -> Self {
        self.items.push(vec![text.into()]);
        self.sync_items();
        self
    }

    pub fn column(mut self, name: impl Into<TextSource<S>>, weight: Option<i32>) -> Self {
        self.items.push(vec![
            name.into(),
            TextSource::literal(weight.unwrap_or(1).to_string()),
        ]);
        self.sync_items();
        self
    }

    // ── Layout attributes ─────────────────────────────────────────────────

    pub fn width(mut self, value: i32) -> Self {
        if matches!(self.kind, WidgetKind::Window) {
            self.window_config().width = value;
        } else {
            let height = self.ui.tree.node(self.id).fixed_height;
            self.ui.tree.set_fixed_size(self.id, Some(value), height);
        }
        self
    }

    pub fn height(mut self, value: i32) -> Self {
        if matches!(self.kind, WidgetKind::Window) {
            self.window_config().height = value;
        } else {
            let width = self.ui.tree.node(self.id).fixed_width;
            self.ui.tree.set_fixed_size(self.id, width, Some(value));
        }
        self
    }

    pub fn minwidth(mut self, value: i32) -> Self {
        self.window_config().min_width = value;
        self
    }

    pub fn minheight(mut self, value: i32) -> Self {
        self.window_config().min_height = value;
        self
    }

    pub fn resizable(mut self, value: bool) -> Self {
        self.window_config().resizable = value;
        self
    }

    pub fn margin(mut self, value: i32) -> Self {
        self.window_config().margin = value;
        self
    }

    pub fn window_icon(mut self, value: impl Into<String>) -> Self {
        self.window_config().icon = Some(value.into());
        self
    }

    pub fn width_expr(self, deps: &[usize], f: impl Fn(&S) -> i32 + 'static) -> Self {
        self.layout_expr(deps, f, Bound::Width)
    }

    pub fn height_expr(self, deps: &[usize], f: impl Fn(&S) -> i32 + 'static) -> Self {
        self.layout_expr(deps, f, Bound::Height)
    }

    pub fn grid_row(self, value: usize) -> Self {
        let mut placement = self.ui.tree.node(self.id).placement;
        placement.row = value;
        self.ui.tree.set_placement(self.id, placement);
        self
    }

    pub fn grid_column(self, value: usize) -> Self {
        let mut placement = self.ui.tree.node(self.id).placement;
        placement.column = value;
        self.ui.tree.set_placement(self.id, placement);
        self
    }

    pub fn colspan(self, value: usize) -> Self {
        let mut placement = self.ui.tree.node(self.id).placement;
        placement.colspan = value;
        self.ui.tree.set_placement(self.id, placement);
        self
    }

    pub fn row_expr(self, deps: &[usize], f: impl Fn(&S) -> usize + 'static) -> Self {
        self.layout_expr_usize(deps, f, Bound::Row)
    }

    pub fn column_expr(self, deps: &[usize], f: impl Fn(&S) -> usize + 'static) -> Self {
        self.layout_expr_usize(deps, f, Bound::Column)
    }

    pub fn hstretch(self) -> Self {
        self.ui.tree.set_hor_policy(self.id, Policy::Expanding);
        self.ui.tree.node_mut(self.id).hor_policy_explicit = true;
        self
    }

    pub fn vstretch(self) -> Self {
        self.ui.tree.set_vert_policy(self.id, Policy::Expanding);
        self.ui.tree.node_mut(self.id).vert_policy_explicit = true;
        self
    }

    /// `id="…"`: a name for the node, used by layout/debugging and templates.
    pub fn id(self, tag: impl Into<String>) -> Self {
        self.tag(tag)
    }

    pub fn tag(self, tag: impl Into<String>) -> Self {
        self.ui.tree.set_tag(self.id, tag.into());
        self
    }

    // ── Callbacks ─────────────────────────────────────────────────────────

    pub fn on_click(self, f: impl Fn(&mut S) + 'static) -> Self {
        let state = Rc::clone(&self.ui.state);
        self.ui
            .tree
            .set_callback(self.id, Box::new(move || f(&mut state.borrow_mut())));
        self
    }

    pub fn on_change(self, f: impl Fn(&mut S) + 'static) -> Self {
        let state = Rc::clone(&self.ui.state);
        self.ui
            .tree
            .set_change_callback(self.id, Box::new(move || f(&mut state.borrow_mut())));
        self
    }

    pub fn on_row_click(self, f: impl Fn(&mut S, usize) + 'static) -> Self {
        let state = Rc::clone(&self.ui.state);
        self.ui.tree.set_row_click_callback(
            self.id,
            Box::new(move |index| f(&mut state.borrow_mut(), index)),
        );
        self
    }

    pub fn on_row_double_click(self, f: impl Fn(&mut S, usize) + 'static) -> Self {
        let state = Rc::clone(&self.ui.state);
        self.ui.tree.set_row_dbl_click_callback(
            self.id,
            Box::new(move |index| f(&mut state.borrow_mut(), index)),
        );
        self
    }

    pub fn on_row_right_click(self, f: impl Fn(&mut S, usize) + 'static) -> Self {
        let state = Rc::clone(&self.ui.state);
        self.ui.tree.set_row_right_click_callback(
            self.id,
            Box::new(move |index| f(&mut state.borrow_mut(), index)),
        );
        self
    }

    pub fn on_header_click(self, f: impl Fn(&mut S, usize) + 'static) -> Self {
        let state = Rc::clone(&self.ui.state);
        self.ui.tree.set_header_click_callback(
            self.id,
            Box::new(move |index| f(&mut state.borrow_mut(), index)),
        );
        self
    }

    // ── Internals ─────────────────────────────────────────────────────────

    fn set_text(&mut self, value: TextSource<S>) {
        match value {
            TextSource::Literal(text) => {
                self.ui
                    .tree
                    .set_prop(self.id, PropKind::Text, PropValue::Text(text));
            }
            TextSource::Bound { deps, eval } => {
                let value = Rc::new(move |state: &S| PropValue::Text(eval(state)));
                self.bind_prop(PropKind::Text, deps, value);
            }
        }
    }

    fn text_attr(mut self, kind: PropKind, value: impl Into<TextSource<S>>) -> Self {
        match value.into() {
            TextSource::Literal(text) => {
                self.ui.tree.set_prop(self.id, kind, PropValue::Text(text));
            }
            TextSource::Bound { deps, eval } => {
                let value = Rc::new(move |state: &S| PropValue::Text(eval(state)));
                self.bind_prop(kind, deps, value);
            }
        }
        self
    }

    fn set_prop(&mut self, kind: PropKind, value: PropSource<S>) {
        match value {
            PropSource::Literal(value) => self.ui.tree.set_prop(self.id, kind, value),
            PropSource::Bound { deps, eval } => self.bind_prop(kind, deps, eval),
        }
    }

    fn bind_prop(&mut self, kind: PropKind, deps: Vec<usize>, eval: Rc<dyn Fn(&S) -> PropValue>) {
        // The first value is written now so a node created by a repeat has its
        // text and attributes before the next update pass, not after it.
        let value = eval(&self.ui.state.borrow());
        self.ui.tree.set_prop(self.id, kind, value);

        let id = self.ui.bindings.len();
        let entry = Rc::clone(&eval);
        self.ui.bindings.push(BindingEntry {
            eval: Box::new(move |state| Bound::Prop(kind, entry(state))),
        });
        self.ui.tree.add_binding(self.id, BindingInfo { id, deps });
    }

    fn layout_expr(
        self,
        deps: &[usize],
        f: impl Fn(&S) -> i32 + 'static,
        make: fn(i32) -> Bound,
    ) -> Self {
        let f = Rc::new(f);
        let initial = make(f(&self.ui.state.borrow()));
        self.ui.tree.apply_bound(self.id, initial);

        let id = self.ui.bindings.len();
        let entry = Rc::clone(&f);
        self.ui.bindings.push(BindingEntry {
            eval: Box::new(move |state| make(entry(state))),
        });
        self.ui.tree.add_binding(
            self.id,
            BindingInfo {
                id,
                deps: deps.to_vec(),
            },
        );
        self
    }

    fn layout_expr_usize(
        self,
        deps: &[usize],
        f: impl Fn(&S) -> usize + 'static,
        make: fn(usize) -> Bound,
    ) -> Self {
        let f = Rc::new(f);
        let initial = make(f(&self.ui.state.borrow()));
        self.ui.tree.apply_bound(self.id, initial);

        let id = self.ui.bindings.len();
        let entry = Rc::clone(&f);
        self.ui.bindings.push(BindingEntry {
            eval: Box::new(move |state| make(entry(state))),
        });
        self.ui.tree.add_binding(
            self.id,
            BindingInfo {
                id,
                deps: deps.to_vec(),
            },
        );
        self
    }

    fn sync_items(&mut self) {
        let Some(kind) = self.item_prop else {
            return;
        };
        if self.items.is_empty() {
            return;
        }

        let mut deps = Vec::new();
        for row in &self.items {
            for cell in row {
                for dep in cell.deps() {
                    if !deps.contains(dep) {
                        deps.push(*dep);
                    }
                }
            }
        }

        let rows = self.items.clone();
        let eval = Rc::new(move |state: &S| item_value(kind, &rows, state));
        let initial = eval(&self.ui.state.borrow());
        self.ui.tree.set_prop(self.id, kind, initial);

        match self.item_binding {
            Some(id) => {
                let entry = Rc::clone(&eval);
                self.ui.bindings[id] = BindingEntry {
                    eval: Box::new(move |state| Bound::Prop(kind, entry(state))),
                };
            }
            None => {
                let id = self.ui.bindings.len();
                let entry = Rc::clone(&eval);
                self.ui.bindings.push(BindingEntry {
                    eval: Box::new(move |state| Bound::Prop(kind, entry(state))),
                });
                self.ui.tree.add_binding(self.id, BindingInfo { id, deps });
                self.item_binding = Some(id);
            }
        }
    }

    fn window_config(&mut self) -> &mut WindowConfig {
        self.ui.config.get_or_insert_with(|| WindowConfig {
            margin: 10,
            ..WindowConfig::default()
        })
    }
}

fn item_value<S: 'static>(prop: PropKind, rows: &[Vec<TextSource<S>>], state: &S) -> PropValue {
    let evaluated: Vec<Vec<String>> = rows
        .iter()
        .map(|row| row.iter().map(|cell| cell.eval(state)).collect())
        .collect();

    if prop == PropKind::Tabs {
        PropValue::Rows(evaluated)
    } else {
        PropValue::Options(
            evaluated
                .into_iter()
                .map(|mut row| row.pop().unwrap_or_default())
                .collect(),
        )
    }
}

fn default_item_prop(kind: WidgetKind) -> Option<PropKind> {
    match kind {
        WidgetKind::ComboBox | WidgetKind::TabBar => Some(PropKind::Options),
        WidgetKind::Table => Some(PropKind::Tabs),
        _ => None,
    }
}

fn model_prop(kind: WidgetKind) -> Option<PropKind> {
    match kind {
        WidgetKind::TextField
        | WidgetKind::TextArea
        | WidgetKind::ComboBox
        | WidgetKind::Image
        | WidgetKind::DatePicker => Some(PropKind::Text),
        WidgetKind::CheckBox | WidgetKind::RadioButton => Some(PropKind::Checked),
        WidgetKind::ProgressBar => Some(PropKind::Progress),
        WidgetKind::ListBox => Some(PropKind::Options),
        WidgetKind::Table => Some(PropKind::Rows),
        // No backend message names a "current value" for these; the model is
        // still written back, but nothing pushes it again.
        WidgetKind::Slider | WidgetKind::SpinBox | WidgetKind::TabBar => None,
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::{click_public, run_update_pass_public};

    fn text_value(tree: &WidgetTree, id: EltId) -> String {
        match tree.node(id).get_prop(PropKind::Text) {
            Some(PropValue::Text(text)) => text.clone(),
            other => panic!("expected text, found {other:?}"),
        }
    }

    fn one(tree: &WidgetTree, kind: WidgetKind) -> EltId {
        let nodes: Vec<_> = tree
            .all_nodes()
            .into_iter()
            .filter(|id| tree.node(*id).kind == kind)
            .collect();
        assert_eq!(nodes.len(), 1, "expected exactly one {kind:?}");
        nodes[0]
    }

    // ── binding + callback ────────────────────────────────────────────────

    const COUNT: usize = 0;

    #[derive(Default)]
    struct Counter {
        count: Scalar<u32>,
    }

    impl Counter {
        fn increment(&mut self) {
            let value = *self.count.get();
            self.count.set(value + 1);
        }
    }

    fn build_counter(ui: &mut Ui<Counter>) {
        ui.window().with(|ui| {
            ui.vstack().spacing(30).with(|ui| {
                ui.text().expr(&[COUNT], |counter| {
                    format!("Clicked times: {}", counter.count.get())
                });
                ui.button().text("Click me").on_click(Counter::increment);
            });
        });
    }

    #[test]
    fn a_binding_and_its_callback_round_trip() {
        let mut view = Declarative::new(Counter::default(), build_counter).field(
            COUNT,
            |counter| &counter.count,
            |counter| &mut counter.count,
        );
        let mut tree = view.view();
        run_update_pass_public(&mut view, &mut tree);

        let label = one(&tree, WidgetKind::Text);
        assert_eq!(text_value(&tree, label), "Clicked times: 0");

        let button = one(&tree, WidgetKind::Button);
        click_public(&mut view, &mut tree, button);
        run_update_pass_public(&mut view, &mut tree);

        assert_eq!(text_value(&tree, label), "Clicked times: 1");
    }

    // ── if= ───────────────────────────────────────────────────────────────

    const SHOW: usize = 0;

    #[derive(Default)]
    struct Conditional {
        show: Scalar<bool>,
    }

    fn build_conditional(ui: &mut Ui<Conditional>) {
        ui.window().with(|ui| {
            ui.text()
                .text("conditional")
                .when(&[SHOW], |app| *app.show.get());
        });
    }

    #[test]
    fn a_condition_toggles_visibility() {
        let state = Conditional {
            show: Scalar::new(true),
        };
        let mut view = Declarative::new(state, build_conditional).field(
            SHOW,
            |app| &app.show,
            |app| &mut app.show,
        );
        let mut tree = view.view();
        run_update_pass_public(&mut view, &mut tree);

        let label = one(&tree, WidgetKind::Text);
        assert_eq!(
            tree.node(label).get_prop(PropKind::Visible),
            Some(&PropValue::Bool(true))
        );

        view.state_mut().show.set(false);
        run_update_pass_public(&mut view, &mut tree);
        assert_eq!(
            tree.node(label).get_prop(PropKind::Visible),
            Some(&PropValue::Bool(false))
        );
    }

    // ── model= ────────────────────────────────────────────────────────────

    const NAME: usize = 0;

    #[derive(Default)]
    struct Form {
        name: Scalar<String>,
    }

    fn build_form(ui: &mut Ui<Form>) {
        ui.window().with(|ui| {
            ui.text_field().model(NAME);
        });
    }

    #[test]
    fn a_dirty_model_reaches_its_widget() {
        let mut view = Declarative::new(Form::default(), build_form).field(
            NAME,
            |form| &form.name,
            |form| &mut form.name,
        );
        let mut tree = view.view();
        run_update_pass_public(&mut view, &mut tree);
        let _ = tree.pull_updates();

        view.state_mut().name.set("Bob".into());
        run_update_pass_public(&mut view, &mut tree);

        let field = one(&tree, WidgetKind::TextField);
        let sent = tree
            .pull_updates()
            .into_iter()
            .find_map(|update| match update {
                crate::tree::InboundUpdate::SetProp { id, prop } if id == field => Some(prop),
                _ => None,
            });
        assert_eq!(sent, Some((PropKind::Text, PropValue::Text("Bob".into()))));
    }

    // ── ng-repeat ─────────────────────────────────────────────────────────

    const ITEMS: usize = 0;

    #[derive(Default)]
    struct List {
        items: Collection<String>,
    }

    fn build_list(ui: &mut Ui<List>) {
        ui.window().with(|ui| {
            ui.repeat(
                ITEMS,
                |list| list.items.get().to_vec(),
                |ui, item| {
                    ui.text().text(item.clone());
                },
            );
        });
    }

    #[test]
    fn a_repeat_rebuilds_its_children() {
        let mut view = Declarative::new(List::default(), build_list).field(
            ITEMS,
            |list| &list.items,
            |list| &mut list.items,
        );
        let mut tree = view.view();
        run_update_pass_public(&mut view, &mut tree);

        let text_count = |tree: &WidgetTree| {
            tree.all_nodes()
                .into_iter()
                .filter(|id| tree.node(*id).kind == WidgetKind::Text)
                .count()
        };
        assert_eq!(text_count(&tree), 0);

        view.state_mut().items.push("a".into());
        run_update_pass_public(&mut view, &mut tree);
        assert_eq!(text_count(&tree), 1);

        view.state_mut().items.push("b".into());
        run_update_pass_public(&mut view, &mut tree);
        assert_eq!(text_count(&tree), 2);
    }
}
