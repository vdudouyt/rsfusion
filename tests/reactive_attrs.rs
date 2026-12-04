//! One-way `{{ … }}` bindings on attributes.
//!
//! Every case here is the same shape: build the view, run an update pass, change
//! the fields behind the bindings, run another pass — and check that the second
//! pass carries the new values. What that catches is the failure this feature
//! exists to fix, where an attribute was evaluated at mount and never again.
//!
//! The rules the *compiler* enforces (a rope on a numeric attribute, a `{{ … }}`
//! on an attribute that carries no message or on a structural element) cannot be
//! tested here; see the note in `widgetlab_macros/src/lib.rs`.

use widgetlab::core::{Collection, Scalar, View};
use widgetlab::decl::Declarative;
use widgetlab::runner::IntoView;
use widgetlab::tree::{EltId, InboundUpdate, WidgetKind, WidgetTree};
use widgetlab::types::{Color, PropKind, PropValue, SelRange};

#[derive(Default, View)]
#[view(path = "reactive_attrs.xml")]
struct Editor {
    doc: Scalar<String>,
    hint: Scalar<String>,
    secret: Scalar<bool>,
    icon: Scalar<String>,
    tint: Scalar<Color>,
    back: Scalar<Color>,
    sel: Scalar<SelRange>,
    first: Scalar<String>,
    col: Scalar<String>,
    lo: Scalar<i64>,
    field_width: Scalar<i32>,
    field_row: Scalar<usize>,
    name: Scalar<String>,
    notes: Scalar<String>,
    amount: Scalar<i64>,
    choice: Scalar<String>,
    rows: Collection<Vec<String>>,
}

impl Editor {
    fn noop(&mut self) {}

    fn fill(&mut self, n: u8) {
        self.doc.set(format!("doc{n}"));
        self.hint.set(format!("hint{n}"));
        self.secret.set(n % 2 == 1);
        self.icon.set(format!("icon{n}"));
        self.tint.set(if n % 2 == 1 { Color::Red } else { Color::Green });
        self.back.set(if n % 2 == 1 { Color::White } else { Color::Blue });
        self.sel.set(if n % 2 == 1 { SelRange::All } else { SelRange::Range(1, n as usize) });
        self.first.set(format!("first{n}"));
        self.col.set(format!("col{n}"));
        self.lo.set(n as i64);
        self.field_width.set(n as i32 * 10);
        self.field_row.set(n as usize);
    }
}

/// What one update pass sent, tagged with the widget it was sent to — two widgets
/// here carry a `Placeholder`, so a bare `(PropKind, PropValue)` would be ambiguous.
type Sent = Vec<(WidgetKind, PropKind, PropValue)>;

fn pass(view: &mut Declarative<Editor>, tree: &mut WidgetTree) -> Sent {
    widgetlab::runner::run_update_pass_public(view, tree);
    let updates = tree.pull_updates();
    updates
        .into_iter()
        .filter_map(|u| match u {
            InboundUpdate::SetProp { id, prop: (k, v) } => Some((tree.node(id).kind, k, v)),
            _ => None,
        })
        .collect()
}

fn sent(props: &Sent, widget: WidgetKind, kind: PropKind) -> Option<&PropValue> {
    props
        .iter()
        .find(|(w, k, _)| *w == widget && *k == kind)
        .map(|(_, _, v)| v)
}

fn text(props: &Sent, widget: WidgetKind, kind: PropKind) -> Option<&str> {
    match sent(props, widget, kind) {
        Some(PropValue::Text(s)) => Some(s),
        _ => None,
    }
}

fn find(tree: &WidgetTree, kind: WidgetKind) -> EltId {
    tree.all_nodes()
        .into_iter()
        .find(|id| tree.node(*id).kind == kind)
        .expect("no such widget in the template")
}

fn built() -> (Declarative<Editor>, WidgetTree) {
    let mut state = Editor::default();
    state.fill(1);
    let mut view = IntoView::into_view(state);
    let tree = view.view();
    (view, tree)
}

#[test]
fn a_bound_attribute_carries_its_first_value_before_the_first_paint() {
    let (mut view, mut tree) = built();
    let props = pass(&mut view, &mut tree);

    // `mount` pushes nothing for a bound attribute — the binding is what supplies
    // the value, and it has to have done so by the time the window is painted.
    assert_eq!(text(&props, WidgetKind::TextField, PropKind::Placeholder), Some("hint1"));
    assert_eq!(text(&props, WidgetKind::Button, PropKind::Icon), Some("icon1"));
    assert_eq!(text(&props, WidgetKind::Window, PropKind::Title), Some("Editing doc1"));
    assert_eq!(sent(&props, WidgetKind::SpinBox, PropKind::Min), Some(&PropValue::Int(1)));
    assert_eq!(
        sent(&props, WidgetKind::TextField, PropKind::Password),
        Some(&PropValue::Bool(true)),
    );
    // An enum-valued attribute travels as itself, not as its spelling, and the
    // two colors of one widget travel under messages of their own.
    assert_eq!(
        sent(&props, WidgetKind::TextField, PropKind::FgColor),
        Some(&PropValue::Color(Color::Red)),
    );
    assert_eq!(
        sent(&props, WidgetKind::TextField, PropKind::BgColor),
        Some(&PropValue::Color(Color::White)),
    );
    assert_eq!(
        sent(&props, WidgetKind::TextField, PropKind::SelRange),
        Some(&PropValue::SelRange(SelRange::All)),
    );
}

#[test]
fn an_exact_binding_re_evaluates_when_its_field_changes() {
    let (mut view, mut tree) = built();
    pass(&mut view, &mut tree);
    view.state_mut().fill(2);
    let props = pass(&mut view, &mut tree);

    assert_eq!(text(&props, WidgetKind::TextField, PropKind::Placeholder), Some("hint2"));
    assert_eq!(text(&props, WidgetKind::Button, PropKind::Icon), Some("icon2"));
    assert_eq!(sent(&props, WidgetKind::SpinBox, PropKind::Min), Some(&PropValue::Int(2)));
    assert_eq!(
        sent(&props, WidgetKind::TextField, PropKind::Password),
        Some(&PropValue::Bool(false)),
    );
    assert_eq!(
        sent(&props, WidgetKind::TextField, PropKind::FgColor),
        Some(&PropValue::Color(Color::Green)),
    );
    assert_eq!(
        sent(&props, WidgetKind::TextField, PropKind::BgColor),
        Some(&PropValue::Color(Color::Blue)),
    );
    assert_eq!(
        sent(&props, WidgetKind::TextField, PropKind::SelRange),
        Some(&PropValue::SelRange(SelRange::Range(1, 2))),
    );
    // The same two fields drive a second widget of another kind, which is what
    // says the colors are a vocabulary rather than something TextField owns.
    assert_eq!(
        sent(&props, WidgetKind::TextArea, PropKind::FgColor),
        Some(&PropValue::Color(Color::Green)),
    );
    assert_eq!(
        sent(&props, WidgetKind::TextArea, PropKind::BgColor),
        Some(&PropValue::Color(Color::Blue)),
    );
}

#[test]
fn a_rope_re_evaluates_and_keeps_its_literal_text() {
    let (mut view, mut tree) = built();
    pass(&mut view, &mut tree);
    view.state_mut().fill(2);
    let props = pass(&mut view, &mut tree);

    assert_eq!(text(&props, WidgetKind::Window, PropKind::Title), Some("Editing doc2"));
    // The `<TextArea>`'s placeholder is a rope around the same field, so it keeps
    // the text on both sides of the interpolation.
    assert_eq!(
        text(&props, WidgetKind::TextArea, PropKind::Placeholder),
        Some("Notes on doc2, please"),
    );
}

#[test]
fn element_text_still_re_evaluates() {
    let (mut view, mut tree) = built();
    pass(&mut view, &mut tree);
    view.state_mut().fill(2);
    let props = pass(&mut view, &mut tree);

    assert_eq!(text(&props, WidgetKind::Button, PropKind::Text), Some("Save doc2"));
}

#[test]
fn two_bindings_on_one_node_both_fire() {
    let (mut view, mut tree) = built();
    pass(&mut view, &mut tree);
    view.state_mut().hint.set("only the hint".into());
    let props = pass(&mut view, &mut tree);

    // `password=` shares the node with `placeholder=` but not the field, so it
    // must not be re-pushed when only the other one's field changes.
    assert_eq!(
        text(&props, WidgetKind::TextField, PropKind::Placeholder),
        Some("only the hint"),
    );
    assert!(sent(&props, WidgetKind::TextField, PropKind::Password).is_none());
}

#[test]
fn an_interpolated_item_rebuilds_the_whole_list() {
    let (mut view, mut tree) = built();
    let first = pass(&mut view, &mut tree);
    assert_eq!(
        sent(&first, WidgetKind::ComboBox, PropKind::Options),
        Some(&PropValue::Options(vec!["first1".into(), "two".into()])),
    );

    view.state_mut().first.set("changed".into());
    view.state_mut().col.set("Name".into());
    let props = pass(&mut view, &mut tree);

    // The uninterpolated siblings come along, since the field is one message.
    assert_eq!(
        sent(&props, WidgetKind::ComboBox, PropKind::Options),
        Some(&PropValue::Options(vec!["changed".into(), "two".into()])),
    );
    // The interpolated name rebuilds the pair it sits in and keeps the weight beside
    // it, which is the half a partly-done macro change would drop; the uninterpolated
    // sibling comes along with its own default.
    assert_eq!(
        sent(&props, WidgetKind::Table, PropKind::Tabs),
        Some(&PropValue::Rows(vec![
            vec!["Name".into(), "2".into()],
            vec!["Size".into(), "1".into()],
        ])),
    );
}

#[test]
fn a_bound_layout_attribute_lands_on_the_node_not_the_backend() {
    let (mut view, mut tree) = built();
    let props = pass(&mut view, &mut tree);
    let field = find(&tree, WidgetKind::TextField);

    assert_eq!(tree.node(field).fixed_width, Some(10));
    assert_eq!(tree.node(field).placement.row, 1);
    // A literal on the same element still works, and is not clobbered.
    assert_eq!(tree.node(field).placement.column, 1);
    // Layout targets are node fields; no backend ever hears about them.
    assert!(!props.iter().any(|(_, _, v)| *v == PropValue::Int(10)));

    view.state_mut().field_width.set(120);
    view.state_mut().field_row.set(3);
    pass(&mut view, &mut tree);

    assert_eq!(tree.node(field).fixed_width, Some(120));
    assert_eq!(tree.node(field).placement.row, 3);
    assert_eq!(tree.node(field).placement.column, 1);
}

/// A selection is state, so restating it is not an act of selecting. Were the value
/// unequal to itself — the way `Canvas` deliberately is — every pass would carry it
/// again, and the field would reselect itself under a user who is typing in it.
#[test]
fn an_unchanged_selection_is_not_re_sent() {
    let (mut view, mut tree) = built();
    let first = pass(&mut view, &mut tree);
    assert_eq!(
        sent(&first, WidgetKind::TextField, PropKind::SelRange),
        Some(&PropValue::SelRange(SelRange::All)),
    );

    // Dirtied by hand, and to the value it already holds: the binding is
    // re-evaluated, and what it produces has to be recognised as the same.
    view.state_mut().sel.set(SelRange::All);
    let props = pass(&mut view, &mut tree);
    assert!(sent(&props, WidgetKind::TextField, PropKind::SelRange).is_none());
}

#[test]
fn an_untouched_field_pushes_nothing() {
    let (mut view, mut tree) = built();
    pass(&mut view, &mut tree);
    assert!(pass(&mut view, &mut tree).is_empty());
}
