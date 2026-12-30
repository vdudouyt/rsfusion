//! The relation-level API the XML frontend lowers to.
//!
//! XML is a convenient notation, not the runtime model. Before a macro can
//! translate a template, the library has to be able to say the same things
//! directly in Rust: which node is whose child, which attribute is a literal and
//! which is a `{{ … }}` binding, which element is conditional, which one repeats,
//! which field a `rs-model=` names, and which view method an `on*=` calls. This
//! module is that vocabulary.
//!
//! The mapping is deliberately one-to-one:
//!
//! | XML | API |
//! |---|---|
//! | `<VStack spacing="30"> … </VStack>` | `ui.vstack().spacing(30).with(\|ui\| …)` |
//! | `{{ count }}` | `.expr(&[COUNT], \|s\| format!(…))` |
//! | `rs-if="show"` | `.when(&[SHOW], \|s\| *s.show.get())` |
//! | `rs-repeat="row in rows"` | `ui.repeat(ROWS, \|s\| s.rows.get(), \|ui, row\| …)` |
//! | `rs-model="name"` | `.model(NAME)` |
//! | `rs-selection="picked"` | `.selection(PICKED)` |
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
use crate::core::collection::{Collection, Delta};
use crate::core::scalar::{sync_selection, ApplyPropChange, FromPropValue, Scalar, SyncModel};
use crate::core::view::View;
use crate::menu::{Menu, MenuBarEntry, MenuContext};
use crate::mpsc::{Receiver, Waker};
use crate::repeat::{mount_children, RepeatEntry};
use crate::shortcut::{Key, Modifiers, Shortcut};
use crate::toolbar::ToolBarConfig;
use crate::tray::TrayIconConfig;
use crate::tree::{ConditionInfo, EltId, WidgetKind, WidgetTree};
use crate::types::{
    BindingInfo, Bound, Color, Policy, Prop, PropKind, PropValue, SelRange, WindowConfig,
};
use std::cell::{Ref, RefCell, RefMut};
use std::rc::Rc;

// ── Field plumbing ────────────────────────────────────────────────────────

/// A view field the runtime can inspect without knowing its concrete type.
///
/// `Scalar` and `Collection` implement this. A derive macro would generate the
/// same three pieces of information from the field declaration: how to test and
/// clear its dirty bit, how to write a user edit back, and how to push it to a
/// widget that named it with `rs-model=` or `rs-selection=`.
pub trait FieldValue {
    fn is_dirty(&self) -> bool;
    fn clear_dirty(&mut self);
    fn apply(&mut self, value: &PropValue);
    fn sync_model(&mut self, tree: &mut WidgetTree, id: EltId);
    fn sync_selection(&mut self, _tree: &mut WidgetTree, _id: EltId) {}

    /// Per-item changes since the last update pass, if the field tracks them.
    /// `None` means the only safe response is a full resync.
    fn pending_deltas(&self) -> Option<Vec<Delta>> {
        None
    }
}

/// What a repeat source needs from its field: a dirty bit and a way to clear it.
/// Unlike [`FieldValue`] it does not require the collection's item type to know
/// how to become a backend message, which is what lets a `<Row>` repeat over an
/// ordinary `Collection<MyRow>`.
pub trait RepeatField {
    fn repeat_is_dirty(&self) -> bool;
    fn repeat_clear_dirty(&mut self);

    /// Per-item changes since the last update pass, if the source tracks them.
    fn repeat_deltas(&self) -> Option<Vec<Delta>> {
        None
    }
}

impl<T: 'static> RepeatField for Scalar<T> {
    fn repeat_is_dirty(&self) -> bool {
        Scalar::is_dirty(self)
    }

    fn repeat_clear_dirty(&mut self) {
        Scalar::clear_dirty(self);
    }
}

impl<T: 'static> RepeatField for Collection<T> {
    fn repeat_is_dirty(&self) -> bool {
        Collection::is_dirty(self)
    }

    fn repeat_clear_dirty(&mut self) {
        Collection::clear_dirty(self);
    }

    fn repeat_deltas(&self) -> Option<Vec<Delta>> {
        Some(Collection::journal(self).to_vec())
    }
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

    fn pending_deltas(&self) -> Option<Vec<Delta>> {
        Some(Collection::journal(self).to_vec())
    }
}

pub(crate) struct FieldEntry<S: 'static> {
    pub(crate) index: usize,
    pub(crate) is_dirty: Box<dyn Fn(&S) -> bool>,
    clear: Box<dyn Fn(&mut S)>,
    apply: Box<dyn Fn(&mut S, &PropValue)>,
    sync_model: Box<dyn Fn(&mut S, &mut WidgetTree, EltId)>,
    sync_selection: Box<dyn Fn(&mut S, &mut WidgetTree, EltId)>,
    pub(crate) deltas: Box<dyn Fn(&S) -> Option<Vec<Delta>>>,
}

// ── Bindings and conditions ───────────────────────────────────────────────

pub(crate) struct BindingEntry {
    eval: Box<dyn Fn() -> Bound>,
}

pub(crate) struct ConditionEntry {
    eval: Box<dyn Fn() -> bool>,
}

/// Fields belonging to a nested component. They live behind the component's
/// `Rc<RefCell<_>>`, not the top-level view state, so the registry stores
/// closures rather than `&S`-taking functions.
#[derive(Default)]
pub(crate) struct ExternalFields {
    next: usize,
    dirty: Vec<(usize, Box<dyn Fn() -> bool>)>,
    clear: Vec<Box<dyn Fn()>>,
    apply: Vec<(usize, Box<dyn Fn(&PropValue)>)>,
    deltas: Vec<(usize, Box<dyn Fn() -> Option<Vec<Delta>>>)>,
}

impl ExternalFields {
    /// Whether a component field was changed since the last update pass. Repeats
    /// inside a compound widget are driven by these indices, not by the
    /// top-level view's `fields` registry.
    pub(crate) fn is_dirty(&self, index: usize) -> bool {
        self.dirty
            .iter()
            .any(|(field, dirty)| *field == index && dirty())
    }

    pub(crate) fn deltas(&self, index: usize) -> Option<Vec<Delta>> {
        self.deltas
            .iter()
            .find(|(field, _)| *field == index)
            .and_then(|(_, deltas)| deltas())
    }
}

/// A widget whose attributes can be turned into a value by the view macro.
///
/// `#[derive(Widget)]` implements this for both self-drawn widgets and compound
/// widgets, so the macro can construct `<crate::BarWidget color="red"/>` without
/// resolving the struct's fields itself.
///
/// Besides literal attributes parsed through `FromAttr`, a widget field can be
/// declared `#[prop(state)]`. Such a field is populated from a controller field
/// written as `attr="{{ field }}"` on a custom element; the value is cloned out
/// of the view state at mount time. This is how XML custom elements can receive
/// shared handles such as `Rc<RefCell<…>>`.
pub trait FromAttrs: Sized {
    /// Literal attributes declared on a custom element.
    fn from_attrs(attrs: &[(&str, &str)]) -> Self;

    /// Names of fields declared with `#[prop(state)]`.
    const STATE_PROP_NAMES: &'static [&'static str] = &[];

    /// Names of fields declared with `#[event]`. The view macro checks
    /// `on...="#method"` attributes against this list before wiring their
    /// generated typed setters.
    const EVENT_NAMES: &'static [&'static str] = &[];

    /// Populate one `#[prop(state)]` field from a value cloned out of the view
    /// controller. Returns `false` when the name is unknown or the value type
    /// does not match the field's declared type.
    fn set_state_attr(&mut self, _name: &str, _value: &dyn std::any::Any) -> bool {
        false
    }
}

/// A widget that can be mounted from the macro-generated relation tree.
///
/// Self-drawn widgets mount directly; compound widgets mount as a nested
/// component with their own state.
pub trait DeclWidget: Sized + 'static {
    fn mount<'u, 'a, S: 'static>(self, ui: &'u mut Ui<'a, S>) -> Element<'u, 'a, S>;
}

/// A compound widget's template, rendered into a child `Ui<Self>`.
pub trait Component: Sized + 'static {
    fn build(&self, ui: &mut Ui<'_, Self>);
}

struct MpscEntry<S: 'static> {
    register: Box<dyn Fn(&S, &Waker)>,
    unregister: Box<dyn Fn(&S)>,
    drain: Box<dyn Fn(&mut S) -> bool>,
}

/// One shortcut action handler, type-erased so handlers registered by
/// compound widgets or repeated templates share the top-level registry.
pub(crate) struct ShortcutActionEntry {
    action: String,
    handler: Box<dyn Fn()>,
}

fn register_shortcut_action<S: 'static>(
    entries: &mut Vec<ShortcutActionEntry>,
    state: &Rc<RefCell<S>>,
    action: String,
    handler: impl Fn(&mut S) + 'static,
) {
    if entries.iter().any(|entry| entry.action == action) {
        return;
    }
    let state = Rc::clone(state);
    entries.push(ShortcutActionEntry {
        action,
        handler: Box::new(move || handler(&mut state.borrow_mut())),
    });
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

impl<S: 'static> From<f64> for PropSource<S> {
    fn from(value: f64) -> Self {
        Self::Literal(PropValue::Float(value))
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

// ── Declarative view ──────────────────────────────────────────────────────

/// A view built from relations instead of an XML file.
pub struct Declarative<S: 'static> {
    pub(crate) state: Rc<RefCell<S>>,
    build: Box<dyn for<'a> Fn(&mut Ui<'a, S>)>,
    pub(crate) fields: Vec<FieldEntry<S>>,
    pub(crate) bindings: Vec<BindingEntry>,
    pub(crate) conditions: Vec<ConditionEntry>,
    pub(crate) repeats: Vec<RepeatEntry>,
    mpscs: Vec<MpscEntry<S>>,
    /// Window-scoped shortcuts installed on the current top-level window.
    shortcuts: Vec<Shortcut>,
    /// Action -> handler table shared by window and widget-scoped shortcuts.
    pub(crate) shortcut_actions: Vec<ShortcutActionEntry>,
    menu_bar: Vec<MenuBarEntry>,
    tool_bar: Option<ToolBarConfig>,
    tray_icon: Option<TrayIconConfig>,
    /// Handlers for individual native menu actions, keyed by their action name.
    /// The derive macro fills this from `<MenuItem onpressed="#method">`.
    action_handlers: Vec<(String, Box<dyn Fn(&mut S)>)>,
    /// Handlers for typed `<ContextMenu>` actions, which receive the trigger
    /// context (row/coordinates) instead of a nullary callback.
    context_action_handlers: Vec<(String, Box<dyn Fn(&mut S, MenuContext)>)>,
    /// Root-level `<ContextMenu>` definitions registered by the view macro.
    context_menus: Vec<Menu>,
    /// Dispatches an unclaimed native menu action by name. The derive macro wires
    /// this to the controller's own `handle_menu_action` only when an item has
    /// a plain `onpressed="name"`.
    menu_action: Option<Box<dyn Fn(&mut S, &str)>>,
    pub(crate) externals: ExternalFields,
    pub(crate) config: Option<WindowConfig>,
    icon_table: Option<&'static [(&'static str, &'static [u8])]>,
    on_prepare: Option<Box<dyn Fn(&mut S)>>,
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
            mpscs: Vec::new(),
            shortcuts: Vec::new(),
            shortcut_actions: Vec::new(),
            menu_bar: Vec::new(),
            tool_bar: None,
            tray_icon: None,
            action_handlers: Vec::new(),
            context_action_handlers: Vec::new(),
            context_menus: Vec::new(),
            menu_action: None,
            externals: ExternalFields::default(),
            config: None,
            icon_table: None,
            on_prepare: None,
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
            deltas: Box::new(move |s| get(s).pending_deltas()),
        });
        self.externals.next = self.externals.next.max(index + 1);
        self
    }

    /// Register a field that only feeds repeat/template dirtiness. It is not a
    /// model binding, so its value never has to be a backend message.
    pub fn repeat_field<F>(
        mut self,
        index: usize,
        get: fn(&S) -> &F,
        get_mut: fn(&mut S) -> &mut F,
    ) -> Self
    where
        F: RepeatField + 'static,
    {
        self.fields.push(FieldEntry {
            index,
            is_dirty: Box::new(move |s| get(s).repeat_is_dirty()),
            clear: Box::new(move |s| get_mut(s).repeat_clear_dirty()),
            apply: Box::new(|_, _| {}),
            sync_model: Box::new(|_, _, _| {}),
            sync_selection: Box::new(|_, _, _| {}),
            deltas: Box::new(move |s| get(s).repeat_deltas()),
        });
        self.externals.next = self.externals.next.max(index + 1);
        self
    }

    /// Install the RAM icon table discovered in the view XML. The runner calls
    /// this before the controller's own prepare hook.
    pub fn icon_table(mut self, table: &'static [(&'static str, &'static [u8])]) -> Self {
        self.icon_table = Some(table);
        self
    }

    pub fn on_prepare(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.on_prepare = Some(Box::new(f));
        self
    }

    pub fn on_init(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.on_init = Some(Box::new(f));
        self
    }

    /// The native menu bar entries read from `<MenuBar>` at macro expansion.
    pub fn menu_bar(mut self, entries: Vec<MenuBarEntry>) -> Self {
        self.menu_bar = entries;
        self
    }

    /// Replace the view's context-menu definitions (normally called by the
    /// view macro from root-level `<ContextMenu>` elements).
    pub fn context_menus(mut self, menus: Vec<Menu>) -> Self {
        self.context_menus = menus;
        self
    }

    /// Register one context-menu definition programmatically.
    pub fn context_menu(mut self, menu: Menu) -> Self {
        self.context_menus.push(menu);
        self
    }

    /// The native toolbar read from `<ToolBar>` at macro expansion.
    pub fn with_tool_bar(mut self, config: ToolBarConfig) -> Self {
        self.tool_bar = Some(config);
        self
    }

    /// The native system-tray icon read from `<TrayIcon>` at macro expansion.
    pub fn with_tray_icon(mut self, config: TrayIconConfig) -> Self {
        self.tray_icon = Some(config);
        self
    }

    /// Route one native menu action to a controller method.
    ///
    /// This is what `<MenuItem onpressed="#method">` lowers to, matching
    /// `<Shortcut onpressed="#method">`. The method name becomes the action key. A
    /// handler registered here takes precedence over `on_menu_action`.
    pub fn on_action(
        mut self,
        action: impl Into<String>,
        handler: impl Fn(&mut S) + 'static,
    ) -> Self {
        self.action_handlers.push((action.into(), Box::new(handler)));
        self
    }

    /// Route a context-menu action to a handler receiving the trigger
    /// [`MenuContext`]. This is what `<ContextMenu>`'s
    /// `<MenuItem onpressed="#method">` lowers to.
    pub fn on_context_action(
        mut self,
        action: impl Into<String>,
        handler: impl Fn(&mut S, MenuContext) + 'static,
    ) -> Self {
        self.context_action_handlers
            .push((action.into(), Box::new(handler)));
        self
    }

    /// Route every native menu action not claimed by `on_action` to one
    /// controller method. The method receives the plain `onpressed="name"` value.
    pub fn on_menu_action(mut self, handler: fn(&mut S, &str)) -> Self {
        self.menu_action = Some(Box::new(handler));
        self
    }

    /// `<mpsc name="my_mpsc" onmessage="#handle_message"/>`.
    ///
    /// `get` names the controller field holding the [`Receiver`], and `handler`
    /// is the method that receives each value on the UI thread. The runner
    /// installs the port's native wake handle when the view is mounted; a send
    /// from another thread posts that wake, the event loop emits `Tick`, and
    /// `drain_messages` runs the handler for everything queued.
    pub fn mpsc<T, G, H>(mut self, get: G, handler: H) -> Self
    where
        T: Send + 'static,
        G: Fn(&S) -> &Receiver<T> + 'static,
        H: Fn(&mut S, T) + 'static,
    {
        let get = Rc::new(get);
        let register_get = Rc::clone(&get);
        let unregister_get = Rc::clone(&get);
        let drain_get = Rc::clone(&get);

        self.mpscs.push(MpscEntry {
            register: Box::new(move |state, waker| {
                register_get(state).set_waker(waker.clone());
            }),
            unregister: Box::new(move |state| unregister_get(state).clear_waker()),
            drain: Box::new(move |state| {
                let mut changed = false;
                loop {
                    let next = {
                        let receiver = drain_get(state);
                        receiver.try_recv()
                    };
                    match next {
                        Ok(message) => {
                            handler(state, message);
                            changed = true;
                        }
                        Err(_) => break,
                    }
                }
                changed
            }),
        });
        self
    }

    /// `<Shortcut key="Q" mods="Ctrl" onpressed="#quit"/>`.
    ///
    /// `action` is what the backend sends back; the leading `#` is optional.
    /// The handler runs on the UI thread with the controller state.
    pub fn shortcut(
        mut self,
        key: &str,
        mods: &str,
        action: &str,
        handler: impl Fn(&mut S) + 'static,
    ) -> Self {
        let parsed = Key::parse(key).unwrap_or_else(|| panic!("unknown shortcut key `{key}`"));
        let action = action.strip_prefix('#').unwrap_or(action).to_string();
        self.shortcuts
            .push(Shortcut::new(parsed, Modifiers::parse(mods), action.clone()));
        register_shortcut_action(
            &mut self.shortcut_actions,
            &self.state,
            action,
            handler,
        );
        self
    }

    pub fn state(&self) -> Ref<'_, S> {
        self.state.borrow()
    }

    /// Give the controller state back after a modal dialog closes.
    ///
    /// Callbacks and bindings hold `Rc` clones to the state, so all registries are
    /// dropped first; the dialog's widget tree must already be gone for this to
    /// succeed.
    pub fn into_state(self) -> Option<S> {
        let Self {
            state,
            build,
            fields,
            bindings,
            conditions,
            repeats,
            mpscs,
            shortcuts,
            shortcut_actions,
            menu_bar,
            tool_bar,
            tray_icon,
            action_handlers,
            context_action_handlers,
            context_menus,
            menu_action,
            externals,
            config,
            icon_table: _,
            on_prepare,
            on_init,
        } = self;
        drop(build);
        drop(fields);
        drop(bindings);
        drop(conditions);
        drop(repeats);
        drop(mpscs);
        drop(shortcuts);
        drop(shortcut_actions);
        drop(menu_bar);
        drop(tool_bar);
        drop(tray_icon);
        drop(action_handlers);
        drop(context_action_handlers);
        drop(context_menus);
        drop(menu_action);
        drop(externals);
        drop(config);
        drop(on_prepare);
        drop(on_init);
        Rc::try_unwrap(state).ok().map(RefCell::into_inner)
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
}

impl<S: 'static> View for Declarative<S> {
    fn view(&mut self) -> WidgetTree {
        let mut tree = WidgetTree::new();
        self.bindings.clear();
        self.conditions.clear();
        self.repeats.clear();
        self.config = None;
        self.externals.dirty.clear();
        self.externals.clear.clear();
        self.externals.apply.clear();
        self.externals.deltas.clear();
        self.externals.next = self
            .fields
            .iter()
            .map(|field| field.index + 1)
            .max()
            .unwrap_or(0);

        {
            let _queue_guard = crate::core::event::enter_event_queue(tree.event_queue());
            let mut ui = Ui {
                tree: &mut tree,
                bindings: &mut self.bindings,
                conditions: &mut self.conditions,
                repeats: &mut self.repeats,
                state: Rc::clone(&self.state),
                parent: None,
                children_at: None,
                insert_at: None,
                config: &mut self.config,
                externals: &mut self.externals,
            };
            (self.build)(&mut ui);
        }
        // Hidden conditional panels are skipped by the layout, but their native
        // descendants are parented to the window rather than to the hidden
        // container. Collapse those descendants on mount too, the same way a
        // later condition update does, so hidden pages cannot appear at their
        // default geometry before the first transition.
        let hidden_conditions: Vec<crate::tree::EltId> = tree
            .conditions()
            .into_iter()
            .filter(|(_, info)| !(self.conditions[info.id].eval)())
            .map(|(id, _)| id)
            .collect();
        for id in hidden_conditions {
            for descendant in tree.descendants(id) {
                tree.set_prop(
                    descendant,
                    PropKind::Geometry,
                    PropValue::Rect(crate::types::Rect {
                        x: 0,
                        y: 0,
                        width: 0,
                        height: 0,
                    }),
                );
            }
        }
        // `rs-model=` sends its first value at mount, exactly like a literal prop;
        // the update pass then only sends later changes. The mounted tree
        // already reflects current state, so initial dirty bits/journal entries
        // must not be replayed on the first update pass.
        self.sync_models(&mut tree);
        self.clear_dirty();
        tree
    }

    fn eval_binding(&self, id: usize) -> Bound {
        (self.bindings[id].eval)()
    }

    fn eval_condition(&self, id: usize) -> bool {
        (self.conditions[id].eval)()
    }

    fn dirty_fields(&self) -> Vec<usize> {
        // A callback may be inside a native modal dialog while a nested event
        // reaches the runner. There is no state to inspect while the outer
        // callback holds it; report nothing dirty instead of panicking.
        let Ok(state) = self.state.try_borrow() else {
            return Vec::new();
        };
        let mut dirty: Vec<usize> = self
            .fields
            .iter()
            .filter(|field| (field.is_dirty)(&state))
            .map(|field| field.index)
            .collect();
        drop(state);
        for (index, field) in &self.externals.dirty {
            if field() {
                dirty.push(*index);
            }
        }
        dirty
    }

    fn clear_dirty(&mut self) {
        {
            let mut state = self.state.borrow_mut();
            for field in &self.fields {
                (field.clear)(&mut state);
            }
        }
        for clear in &self.externals.clear {
            clear();
        }
    }

    fn apply_prop_change(&mut self, field: usize, prop: Prop) {
        let (_, value) = prop;
        if let Some(entry) = self.fields.iter().find(|entry| entry.index == field) {
            let mut state = self.state.borrow_mut();
            (entry.apply)(&mut state, &value);
            return;
        }
        if let Some((_, apply)) = self
            .externals
            .apply
            .iter()
            .find(|(index, _)| *index == field)
        {
            apply(&value);
        }
    }

    fn sync_collections(&mut self, tree: &mut WidgetTree) {
        // A native modal dialog runs a nested event loop inside a callback that
        // holds the controller state. Nested runner passes must not try to
        // borrow it again; the outer callback will flush when the dialog closes.
        if self.state.try_borrow().is_err() {
            return;
        }
        // Models first, then any repeat that changed, then models again for the
        // children the repeat just created. The second pass is a no-op for the
        // nodes the first one already settled.
        self.sync_models(tree);
        self.rebuild_repeats(tree);
        self.sync_models(tree);
    }

    fn shortcuts(&self) -> Vec<Shortcut> {
        self.shortcuts.clone()
    }

    fn handle_shortcut(&mut self, action: &str) {
        if let Some(entry) = self
            .shortcut_actions
            .iter()
            .find(|entry| entry.action == action)
        {
            (entry.handler)();
        }
    }

    fn menus(&self) -> Vec<Menu> {
        self.context_menus.clone()
    }

    fn menu_bar(&self) -> Vec<MenuBarEntry> {
        self.menu_bar.clone()
    }

    fn tool_bar(&self) -> Option<ToolBarConfig> {
        self.tool_bar.clone()
    }

    fn tray_icon(&self) -> Option<TrayIconConfig> {
        self.tray_icon.clone()
    }

    fn handle_menu_action(&mut self, action: &str) {
        if let Some((_, handler)) = self
            .action_handlers
            .iter()
            .find(|(name, _)| name == action)
        {
            handler(&mut self.state.borrow_mut());
            return;
        }
        if let Some(handler) = &self.menu_action {
            handler(&mut self.state.borrow_mut(), action);
        }
    }

    fn handle_context_menu_action(&mut self, action: &str, context: MenuContext) -> bool {
        if let Some((_, handler)) = self
            .context_action_handlers
            .iter()
            .find(|(name, _)| name == action)
        {
            handler(&mut self.state.borrow_mut(), context);
            return true;
        }
        false
    }

    fn drain_messages(&mut self) -> bool {
        if self.mpscs.is_empty() {
            return false;
        }
        let mut state = self.state.borrow_mut();
        let mut changed = false;
        for entry in &self.mpscs {
            changed |= (entry.drain)(&mut state);
        }
        changed
    }

    fn register_mpsc_wake(&self, waker: Waker) {
        let state = self.state.borrow();
        for entry in &self.mpscs {
            (entry.register)(&state, &waker);
        }
    }

    fn unregister_mpsc_wake(&self) {
        let state = self.state.borrow();
        for entry in &self.mpscs {
            (entry.unregister)(&state);
        }
    }

    fn prepare(&mut self) {
        if let Some(table) = self.icon_table {
            crate::icon::set_icon_table(table);
        }
        if let Some(on_prepare) = &self.on_prepare {
            on_prepare(&mut self.state.borrow_mut());
        }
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
    pub(crate) tree: &'a mut WidgetTree,
    pub(crate) bindings: &'a mut Vec<BindingEntry>,
    pub(crate) conditions: &'a mut Vec<ConditionEntry>,
    pub(crate) repeats: &'a mut Vec<RepeatEntry>,
    pub(crate) state: Rc<RefCell<S>>,
    pub(crate) parent: Option<EltId>,
    /// Where a compound widget's caller children go, recorded by `<Children/>`
    /// while its template is built.
    pub(crate) children_at: Option<(EltId, usize)>,
    /// While mounting caller children, insert each new top-level node at this
    /// index of [`parent`](Self::parent) instead of appending it.
    pub(crate) insert_at: Option<usize>,
    pub(crate) config: &'a mut Option<WindowConfig>,
    pub(crate) externals: &'a mut ExternalFields,
}

impl<'a, S: 'static> Ui<'a, S> {
    fn add_node(&mut self, kind: WidgetKind) -> EltId {
        if let (Some(parent), Some(index)) = (self.parent, self.insert_at) {
            let id = self.tree.add_node_at(kind, parent, index);
            self.insert_at = Some(index + 1);
            id
        } else {
            self.tree.add_node(kind, self.parent)
        }
    }

    fn element(&mut self, kind: WidgetKind) -> Element<'_, 'a, S> {
        let id = self.add_node(kind);
        Element {
            ui: self,
            id,
            kind,
            items: Vec::new(),
            item_prop: default_item_prop(kind),
            item_binding: None,
            is_component: false,
            children_at: None,
        }
    }

    /// Record the splice position of a compound widget's `<Children/>`.
    ///
    /// The caller's children are inserted into this parent at this index once
    /// the template has finished building, so they become ordinary siblings of
    /// the template's own widgets.
    #[doc(hidden)]
    pub fn children_slot(&mut self) {
        let Some(parent) = self.parent else {
            return;
        };
        let index = self.tree.children(parent).len();
        self.children_at = Some((parent, index));
    }

    pub fn state(&self) -> Ref<'_, S> {
        self.state.borrow()
    }

    /// This tree's deferred-event queue. Generated custom-widget binders pass
    /// it to `EventCallback::bind_with_queue`.
    pub fn event_queue(&self) -> crate::core::EventQueue {
        self.tree.event_queue()
    }

    /// Clone of the controller state handle used by generated event setters.
    #[doc(hidden)]
    pub fn state_handle(&self) -> Rc<RefCell<S>> {
        Rc::clone(&self.state)
    }

    /// Register a field of a nested component and return its global field index.
    /// The index is unique across the top-level view and every component, so a
    /// component binding's `deps` still works through the normal dirty pass.
    pub fn external_field<F>(&mut self, get: fn(&S) -> &F, get_mut: fn(&mut S) -> &mut F) -> usize
    where
        F: FieldValue + 'static,
    {
        let index = self.externals.next;
        self.externals.next += 1;

        let state = Rc::clone(&self.state);
        let dirty_state = Rc::clone(&state);
        self.externals.dirty.push((
            index,
            Box::new(move || get(&dirty_state.borrow()).is_dirty()),
        ));

        let clear_state = Rc::clone(&state);
        self.externals.clear.push(Box::new(move || {
            get_mut(&mut clear_state.borrow_mut()).clear_dirty()
        }));

        let apply_state = Rc::clone(&state);
        self.externals.apply.push((
            index,
            Box::new(move |value| get_mut(&mut apply_state.borrow_mut()).apply(value)),
        ));

        let deltas_state = Rc::clone(&state);
        self.externals.deltas.push((
            index,
            Box::new(move || get(&deltas_state.borrow()).pending_deltas()),
        ));

        index
    }

    /// The external-field counterpart of
    /// [`Declarative::repeat_field`](Declarative::repeat_field): a component's
    /// repeat source is registered for dirtiness without requiring its item to
    /// convert into a model message.
    pub fn repeat_field<F>(&mut self, get: fn(&S) -> &F, get_mut: fn(&mut S) -> &mut F) -> usize
    where
        F: RepeatField + 'static,
    {
        let index = self.externals.next;
        self.externals.next += 1;

        let state = Rc::clone(&self.state);
        self.externals.dirty.push((
            index,
            Box::new(move || get(&state.borrow()).repeat_is_dirty()),
        ));

        let state = Rc::clone(&self.state);
        self.externals.clear.push(Box::new(move || {
            get_mut(&mut state.borrow_mut()).repeat_clear_dirty()
        }));

        let deltas_state = Rc::clone(&self.state);
        self.externals.deltas.push((
            index,
            Box::new(move || get(&deltas_state.borrow()).repeat_deltas()),
        ));

        index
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
            is_component: false,
            children_at: None,
        }
    }

    /// The root of a modal dialog view. The backend turns a Window created while
    /// another window is already registered into a `QDialog`.
    pub fn dialog(&mut self) -> Element<'_, 'a, S> {
        self.window()
    }

    pub fn vstack(&mut self) -> Element<'_, 'a, S> {
        let element = self.element(WidgetKind::Container);
        element.container_tag("VStack")
    }

    pub fn hstack(&mut self) -> Element<'_, 'a, S> {
        let element = self.element(WidgetKind::Container);
        element.container_tag("HStack")
    }

    pub fn grid(&mut self) -> Element<'_, 'a, S> {
        let element = self.element(WidgetKind::Container);
        element.container_tag("Grid")
    }

    pub fn group_box(&mut self) -> Element<'_, 'a, S> {
        let element = self.element(WidgetKind::GroupBox);
        element.container_tag("GroupBox")
    }

    /// A resizable group of panes. Its children are the panes; `horizontal`
    /// decides whether they sit side by side or stacked.
    pub fn splitter(&mut self) -> Element<'_, 'a, S> {
        let element = self.element(WidgetKind::Splitter);
        element.container_tag("Splitter")
    }

    /// A tabbed group. Its first child is the `TabBar`; every other child is a
    /// page wrapper, and the generic vertical layout shows the selected one.
    pub fn tab_box(&mut self) -> Element<'_, 'a, S> {
        let element = self.element(WidgetKind::Container);
        element.container_tag("TabBox")
    }

    /// One page inside a `tab_box()`. The page takes the vertical surplus so
    /// the tab strip beside it stays at its natural height.
    pub fn tab_panel(&mut self) -> Element<'_, 'a, S> {
        let element = self.element(WidgetKind::Container);
        element.container_tag("TabPanel").vstretch()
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

    pub fn rich_text_area(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::RichTextArea)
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

    pub fn double_spin_box(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::DoubleSpinBox)
    }

    pub fn scroll_bar(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::ScrollBar)
    }

    pub fn progress_bar(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::ProgressBar)
    }

    pub fn date_picker(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::DatePicker)
    }

    pub fn time_picker(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::TimePicker)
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

    pub fn vline(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::VLine)
    }

    pub fn spacer(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::Spacer)
    }

    pub fn table(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::Table)
    }

    pub fn tree(&mut self) -> Element<'_, 'a, S> {
        self.element(WidgetKind::Tree)
    }

    /// Mount a self-painted widget. Its `size()` supplies the natural size; a
    /// `width=`/`height=` on the returned element overrides it, exactly as in
    /// the template spelling.
    pub fn self_drawn<W: SelfDrawn>(&mut self, widget: W) -> Element<'_, 'a, S> {
        let id = self.add_node(WidgetKind::SelfDrawn);
        self.tree.node_mut(id).self_drawn = Some(mount_self_drawn(widget));
        Element {
            ui: self,
            id,
            kind: WidgetKind::SelfDrawn,
            items: Vec::new(),
            item_prop: None,
            item_binding: None,
            is_component: false,
            children_at: None,
        }
    }

    /// Mount a compound widget. Its own `Ui<C>` shares this tree and the binding,
    /// condition and external-field registries, so its callbacks run with the
    /// component's state while the runner still drives one top-level view.
    pub fn component<C: Component>(&mut self, component: C) -> Element<'_, 'a, S> {
        let id = self.add_node(WidgetKind::Container);
        self.tree.set_tag(id, "VStack".to_string());

        let state = Rc::new(RefCell::new(component));
        let children_at;
        {
            // Repeat entries are type-erased, so a component's templates can
            // register their repeats in the top-level registry while the body
            // itself runs against the component's own state.
            let mut child: Ui<'_, C> = Ui {
                tree: &mut *self.tree,
                bindings: &mut *self.bindings,
                conditions: &mut *self.conditions,
                repeats: &mut *self.repeats,
                state: Rc::clone(&state),
                parent: Some(id),
                children_at: None,
                insert_at: None,
                config: &mut *self.config,
                externals: &mut *self.externals,
            };
            state.borrow().build(&mut child);
            children_at = child.children_at;
        }

        Element {
            ui: self,
            id,
            kind: WidgetKind::Container,
            items: Vec::new(),
            item_prop: None,
            item_binding: None,
            is_component: true,
            children_at,
        }
    }

    /// `rs-repeat="item in field"`: a container whose children are rebuilt from
    /// `field` whenever that collection changes. The XML macro lowers to this.
    ///
    /// The container is a plain `VStack`; use a `when` on its children, or a
    /// nested `repeat`, for the usual list-of-widgets shapes. Collection
    /// journals are applied row by row; a full reset or a `Scalar<Vec<_>>`
    /// source rebuilds all children.
    pub fn repeat<T, I, B>(&mut self, field: usize, items: I, body: B) -> Element<'_, 'a, S>
    where
        T: 'static,
        I: for<'r> Fn(&'r S) -> &'r [T] + 'static,
        B: for<'u> Fn(&mut Ui<'u, S>, &T) + 'static,
    {
        let id = self.add_node(WidgetKind::Container);
        self.tree.set_tag(id, "VStack".to_string());

        // Borrow from a local `Rc` clone rather than `self.state` so the slice
        // can stay live while `self` is mutably used to mount the children.
        let state_rc = Rc::clone(&self.state);
        let state = state_rc.borrow();
        let current = (items)(&state);
        let mut rows = Vec::with_capacity(current.len());
        for item in current {
            let at = self.tree.children(id).len();
            rows.push(mount_children(self, id, at, |ui| (body)(ui, item)));
        }
        drop(state);

        self.repeats.push(RepeatEntry::new(
            id,
            field,
            Rc::clone(&self.state),
            rows,
            items,
            body,
        ));

        Element {
            ui: self,
            id,
            kind: WidgetKind::Container,
            items: Vec::new(),
            item_prop: None,
            item_binding: None,
            is_component: false,
            children_at: None,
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
    pub(crate) ui: &'u mut Ui<'a, S>,
    pub(crate) id: EltId,
    pub(crate) kind: WidgetKind,
    pub(crate) items: Vec<Vec<TextSource<S>>>,
    pub(crate) item_prop: Option<PropKind>,
    pub(crate) item_binding: Option<usize>,
    /// Whether this element is a compound widget rather than an ordinary node.
    pub(crate) is_component: bool,
    /// For a compound widget, the parent/index recorded by its `<Children/>`.
    pub(crate) children_at: Option<(EltId, usize)>,
}

impl<'u, 'a, S: 'static> Element<'u, 'a, S> {
    /// The node this element stands for. Used by generated table code to name
    /// the table its cells belong to.
    #[doc(hidden)]
    pub fn node_id(&self) -> EltId {
        self.id
    }

    /// Give the element children. The template's nesting is this call.
    ///
    /// For a compound widget, `children_at` redirects them to its `<Children/>`
    /// splice point and preserves their order among the template's own widgets.
    pub fn with(self, children: impl FnOnce(&mut Ui<'a, S>)) -> Self {
        let old_parent = self.ui.parent;
        let old_insert = self.ui.insert_at;
        if self.is_component {
            let (parent, index) = self.children_at.unwrap_or_else(|| {
                panic!(
                    "compound widget {:?} has no <Children/> slot for caller-provided children",
                    self.id
                )
            });
            self.ui.parent = Some(parent);
            self.ui.insert_at = Some(index);
        } else {
            self.ui.parent = Some(self.id);
            self.ui.insert_at = None;
        }
        children(&mut *self.ui);
        self.ui.parent = old_parent;
        self.ui.insert_at = old_insert;
        self
    }

    // ── Relations ─────────────────────────────────────────────────────────

    /// `rs-if="…"`: hide/show the node without removing it, re-evaluating when one
    /// of `deps` changes.
    pub fn when(self, deps: &[usize], predicate: impl Fn(&S) -> bool + 'static) -> Self {
        let predicate = Rc::new(predicate);
        let visible = predicate(&self.ui.state.borrow());
        self.ui
            .tree
            .set_prop(self.id, PropKind::Visible, PropValue::Bool(visible));

        let id = self.ui.conditions.len();
        let eval = Rc::clone(&predicate);
        let state = Rc::clone(&self.ui.state);
        self.ui.conditions.push(ConditionEntry {
            eval: Box::new(move || eval(&state.borrow())),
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

    /// `rs-model="field"`: make the widget the two-way view of a field. The message
    /// the field travels under is chosen from the widget kind.
    pub fn model(self, field: usize) -> Self {
        self.ui.tree.set_model_field(self.id, field);
        if let Some(kind) = model_prop(self.kind) {
            self.ui.tree.set_model_prop(self.id, kind);
        }
        self
    }

    /// `rs-selection="field"`: a table/list selection is a different field from its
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

    /// The URL a `<Hyperlink>` opens.
    pub fn href(self, value: impl Into<TextSource<S>>) -> Self {
        self.text_attr(PropKind::Href, value)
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

    pub fn min_f64(self, value: f64) -> Self {
        self.attr(PropKind::Min, value)
    }

    pub fn max_f64(self, value: f64) -> Self {
        self.attr(PropKind::Max, value)
    }

    pub fn decimals(self, value: i32) -> Self {
        self.attr(PropKind::Decimals, value)
    }

    pub fn horizontal(self, value: bool) -> Self {
        self.attr(PropKind::Orientation, value)
    }

    pub fn page_step(self, value: i64) -> Self {
        self.attr(PropKind::PageStep, value)
    }

    /// One-way `progress=` binding for a `ProgressBar`.
    pub fn progress(self, value: impl Into<PropSource<S>>) -> Self {
        self.attr(PropKind::Progress, value)
    }

    /// The bound form of [`progress`](Self::progress).
    pub fn progress_expr(self, deps: &[usize], f: impl Fn(&S) -> i64 + 'static) -> Self {
        self.attr_expr(PropKind::Progress, deps, move |state| {
            PropValue::Int(f(state))
        })
    }

    /// The selected tab/page index. On a `TabBar` this is normally set through
    /// `rs-model=`; on a `TabBox` host it selects which page is visible.
    pub fn selected_index(self, value: impl Into<PropSource<S>>) -> Self {
        self.attr(PropKind::SelectedIndex, value)
    }

    /// The bound form of [`selected_index`](Self::selected_index).
    pub fn selected_index_expr(self, deps: &[usize], f: impl Fn(&S) -> i64 + 'static) -> Self {
        self.attr_expr(PropKind::SelectedIndex, deps, move |state| {
            PropValue::Int(f(state))
        })
    }

    pub fn fgcolor(self, value: Color) -> Self {
        self.attr(PropKind::FgColor, value)
    }

    pub fn bgcolor(self, value: Color) -> Self {
        self.attr(PropKind::BgColor, value)
    }

    pub fn icon(mut self, value: impl Into<TextSource<S>>) -> Self {
        let value = value.into();
        // A window's icon is a native-window property, applied by the runner
        // before the window is shown. Widgets still carry the icon prop.
        if matches!(self.kind, WidgetKind::Window) {
            if let TextSource::Literal(text) = &value {
                self.window_config().icon = Some(text.clone());
            }
        }
        self.text_attr(PropKind::Icon, value)
    }

    pub fn leadingicon(self, value: impl Into<TextSource<S>>) -> Self {
        self.text_attr(PropKind::LeadingIcon, value)
    }

    pub fn align(self, value: impl Into<TextSource<S>>) -> Self {
        self.text_attr(PropKind::Align, value)
    }

    pub fn tooltip(self, value: impl Into<TextSource<S>>) -> Self {
        self.text_attr(PropKind::Tooltip, value)
    }

    pub fn default(self, value: bool) -> Self {
        self.attr(PropKind::Default, value)
    }

    /// `focus`: ask the backend to focus this widget when its window appears.
    pub fn focus(self, value: bool) -> Self {
        self.attr(PropKind::Focus, value)
    }

    /// The bound form of [`focus`](Self::focus).
    pub fn focus_expr(self, deps: &[usize], f: impl Fn(&S) -> bool + 'static) -> Self {
        self.attr_expr(PropKind::Focus, deps, move |state| {
            PropValue::Bool(f(state))
        })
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
        self
    }

    pub fn tab(mut self, text: impl Into<TextSource<S>>) -> Self {
        self.items.push(vec![text.into()]);
        self
    }

    pub fn column(self, name: impl Into<TextSource<S>>, weight: Option<i32>) -> Self {
        self.column_with(name, weight, None, None)
    }

    /// A column carrying the optional fixed width and alignment the `<Column>`
    /// attributes add. The wire payload is still `Vec<Vec<String>>`: the extra
    /// two cells are empty (or the values) when the template says nothing, so a
    /// port that only knows the old `[name, weight]` shape reads it unchanged.
    pub fn column_with(
        mut self,
        name: impl Into<TextSource<S>>,
        weight: Option<i32>,
        width: Option<i32>,
        align: Option<&str>,
    ) -> Self {
        let mut row = vec![
            name.into(),
            TextSource::literal(weight.unwrap_or(1).to_string()),
        ];
        if width.is_some() || align.is_some() {
            row.push(TextSource::literal(
                width.map(|w| w.to_string()).unwrap_or_default(),
            ));
            row.push(TextSource::literal(align.unwrap_or("").to_string()));
        }
        self.items.push(row);
        self
    }

    // ── Layout attributes ─────────────────────────────────────────────────

    /// `fixed-align="center"`: centre fixed-size children in their layout cells.
    /// The default (`fill`) keeps the historical full-cell assignment.
    pub fn fixed_align(self, value: &str) -> Self {
        let center = value.trim().eq_ignore_ascii_case("center");
        self.ui.tree.set_fixed_align_center(self.id, center);
        self
    }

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
        if matches!(self.kind, WidgetKind::Window) {
            self.window_config().min_width = value;
        } else {
            let height = self.ui.tree.node(self.id).min_height;
            self.ui.tree.set_min_size(self.id, Some(value), height);
        }
        self
    }

    pub fn minheight(mut self, value: i32) -> Self {
        if matches!(self.kind, WidgetKind::Window) {
            self.window_config().min_height = value;
        } else {
            let width = self.ui.tree.node(self.id).min_width;
            self.ui.tree.set_min_size(self.id, width, Some(value));
        }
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

    /// The tag a container uses to choose its layout. Unlike `id`, this is also
    /// recorded as a backend message: the port uses it to identify the layout
    /// shape.
    fn container_tag(self, tag: &str) -> Self {
        self.ui.tree.set_tag(self.id, tag.to_string());
        self
    }

    /// `contextmenu="…"`: attach a root-level `<ContextMenu>` definition id to
    /// any visual element.
    pub fn contextmenu(self, menu: impl Into<String>) -> Self {
        self.ui.tree.set_contextmenu(self.id, menu.into());
        self
    }

    /// Legacy alias for [`contextmenu`](Self::contextmenu).
    pub fn rowmenu(self, menu: impl Into<String>) -> Self {
        self.ui.tree.set_rowmenu(self.id, menu.into());
        self
    }

    /// Register a keyboard shortcut scoped to this widget (or a native
    /// descendant such as a text area's internal editor). The handler is
    /// invoked through the same shortcut action registry as
    /// [`Declarative::shortcut`], but the binding is only active while focus
    /// belongs to this widget.
    ///
    /// `action` accepts an optional leading `#`, matching [`Declarative::shortcut`].
    pub fn widget_shortcut(
        self,
        key: &str,
        mods: &str,
        action: &str,
        handler: impl Fn(&mut S) + 'static,
    ) -> Self {
        let parsed = Key::parse(key).unwrap_or_else(|| panic!("unknown shortcut key `{key}`"));
        let modifiers = Modifiers::parse(mods);
        let action = action.strip_prefix('#').unwrap_or(action).to_string();
        let state = Rc::clone(&self.ui.state);
        self.ui.tree.set_widget_shortcut_handler(
            self.id,
            action.clone(),
            Box::new(move || handler(&mut state.borrow_mut())),
        );
        self.ui.tree.add_widget_shortcut(
            self.id,
            Shortcut::new(parsed, modifiers, action),
        );
        self
    }

    /// `id="…"`: a name for the node, used by layout/debugging and templates.
    pub fn id(self, tag: impl Into<String>) -> Self {
        self.ui.tree.node_mut(self.id).tag = Some(tag.into());
        self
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
        let state = Rc::clone(&self.ui.state);
        self.ui.bindings.push(BindingEntry {
            eval: Box::new(move || Bound::Prop(kind, entry(&state.borrow()))),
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
        let state = Rc::clone(&self.ui.state);
        self.ui.bindings.push(BindingEntry {
            eval: Box::new(move || make(entry(&state.borrow()))),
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
        let state = Rc::clone(&self.ui.state);
        self.ui.bindings.push(BindingEntry {
            eval: Box::new(move || make(entry(&state.borrow()))),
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
        let widget_kind = self.kind;
        let eval = Rc::new(move |state: &S| item_value(widget_kind, kind, &rows, state));
        let initial = eval(&self.ui.state.borrow());
        self.ui.tree.set_prop(self.id, kind, initial);

        match self.item_binding {
            Some(id) => {
                let entry = Rc::clone(&eval);
                let state = Rc::clone(&self.ui.state);
                self.ui.bindings[id] = BindingEntry {
                    eval: Box::new(move || Bound::Prop(kind, entry(&state.borrow()))),
                };
            }
            None => {
                let id = self.ui.bindings.len();
                let entry = Rc::clone(&eval);
                let state = Rc::clone(&self.ui.state);
                self.ui.bindings.push(BindingEntry {
                    eval: Box::new(move || Bound::Prop(kind, entry(&state.borrow()))),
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

impl<'u, 'a, S: 'static> Drop for Element<'u, 'a, S> {
    fn drop(&mut self) {
        // Item children (Option/Tab/Column) are accumulated on the element and
        // published once, when the whole chain is done. Syncing each one would
        // emit intermediate lists that the backend and the tests see as real.
        if !self.items.is_empty() {
            self.sync_items();
        }
    }
}

fn item_value<S: 'static>(
    widget: WidgetKind,
    _prop: PropKind,
    rows: &[Vec<TextSource<S>>],
    state: &S,
) -> PropValue {
    let evaluated: Vec<Vec<String>> = rows
        .iter()
        .map(|row| row.iter().map(|cell| cell.eval(state)).collect())
        .collect();

    if widget == WidgetKind::Table || widget == WidgetKind::Tree {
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
        WidgetKind::ComboBox => Some(PropKind::Options),
        WidgetKind::TabBar | WidgetKind::Table | WidgetKind::Tree => Some(PropKind::Tabs),
        _ => None,
    }
}

fn model_prop(kind: WidgetKind) -> Option<PropKind> {
    match kind {
        WidgetKind::TextField
        | WidgetKind::TextArea
        | WidgetKind::RichTextArea
        | WidgetKind::ComboBox
        | WidgetKind::Image
        | WidgetKind::TimePicker
        | WidgetKind::DatePicker => Some(PropKind::Text),
        WidgetKind::CheckBox | WidgetKind::RadioButton => Some(PropKind::Checked),
        WidgetKind::ListBox => Some(PropKind::Options),
        WidgetKind::Table | WidgetKind::Tree => Some(PropKind::Rows),
        WidgetKind::TabBar => Some(PropKind::SelectedIndex),
        // `Value` carries the current numeric value of every range widget.
        WidgetKind::Slider
        | WidgetKind::SpinBox
        | WidgetKind::DoubleSpinBox
        | WidgetKind::ScrollBar => Some(PropKind::Value),
        // ProgressBar is output-only and uses the one-way `progress=` attribute.
        WidgetKind::ProgressBar => None,
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mpsc::{channel, Waker};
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

    // ── rs-if= ───────────────────────────────────────────────────────────────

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

    // ── rs-model= ────────────────────────────────────────────────────────────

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

    // ── repeat ────────────────────────────────────────────────────────────

    const ITEMS: usize = 0;

    #[derive(Default)]
    struct List {
        items: Collection<String>,
    }

    fn build_list(ui: &mut Ui<List>) {
        ui.window().with(|ui| {
            ui.repeat(
                ITEMS,
                |list| list.items.get(),
                |ui, item| {
                    ui.text().text(item.as_str());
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

    // ── shortcuts ─────────────────────────────────────────────────────────

    const SHORTCUT_MESSAGE: usize = 0;

    #[derive(Default)]
    struct ShortcutApp {
        message: Scalar<String>,
    }

    fn build_shortcut_app(ui: &mut Ui<ShortcutApp>) {
        ui.window().with(|ui| {
            ui.text()
                .expr(&[SHORTCUT_MESSAGE], |app| format!("{}", app.message.get()));
        });
    }

    #[test]
    fn shortcuts_are_registered_and_dispatched() {
        let mut view = Declarative::new(ShortcutApp::default(), build_shortcut_app)
            .field(
                SHORTCUT_MESSAGE,
                |app: &ShortcutApp| &app.message,
                |app: &mut ShortcutApp| &mut app.message,
            )
            .shortcut("Z", "Ctrl", "#toggle", |app: &mut ShortcutApp| {
                app.message.set("toggle".into())
            });

        let shortcuts = View::shortcuts(&view);
        assert_eq!(shortcuts.len(), 1);
        assert_eq!(shortcuts[0].action.as_deref(), Some("toggle"));

        let mut tree = view.view();
        run_update_pass_public(&mut view, &mut tree);
        View::handle_shortcut(&mut view, "toggle");
        assert_eq!(*view.state().message.get(), "toggle");

        run_update_pass_public(&mut view, &mut tree);
        let label = one(&tree, WidgetKind::Text);
        assert_eq!(text_value(&tree, label), "toggle");
    }

    // ── mpsc ──────────────────────────────────────────────────────────────

    const PUSH: usize = 0;

    struct Pushed {
        my_mpsc: Receiver<u32>,
        last: Scalar<u32>,
    }

    fn build_pushed(ui: &mut Ui<Pushed>) {
        ui.window().with(|ui| {
            ui.text()
                .expr(&[PUSH], |app| format!("Last: {}", app.last.get()));
        });
    }

    #[test]
    fn mpsc_messages_drain_into_view_state() {
        let (tx, rx) = channel::<u32>();
        let state = Pushed {
            my_mpsc: rx,
            last: Scalar::new(0),
        };
        let mut view = Declarative::new(state, build_pushed)
            .mpsc(
                |app: &Pushed| &app.my_mpsc,
                |app: &mut Pushed, value| app.last.set(value),
            )
            .field(PUSH, |app| &app.last, |app| &mut app.last);

        view.register_mpsc_wake(Waker::noop());
        let mut tree = view.view();
        run_update_pass_public(&mut view, &mut tree);
        assert!(!View::drain_messages(&mut view));

        tx.send(42).unwrap();
        assert!(View::drain_messages(&mut view));
        assert_eq!(*view.state().last.get(), 42);
        assert!(!View::drain_messages(&mut view));

        run_update_pass_public(&mut view, &mut tree);
        let label = one(&tree, WidgetKind::Text);
        assert_eq!(text_value(&tree, label), "Last: 42");
    }
}
