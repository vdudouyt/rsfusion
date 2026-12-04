//! Radio groups: one model field, one group.
//!
//! Every `<RadioButton>` naming the same `model=` belongs to one group, and the field
//! behind it holds the selected `value=`. Exclusivity is the framework's, not Qt's —
//! the backend leaves `autoExclusive` off on purpose, since every widget is a child of
//! the one window and native grouping would collect *all* radios into a single group.
//! So each button derives its own checked state from the shared field, and selecting
//! one deselects the rest as a consequence rather than as a special case.
//!
//! None of this existed before: `value=` was parsed, assigned to a temporary struct
//! field and dropped when `mount` returned, and a click ran no Rust at all beyond a
//! callback lookup that a `<RadioButton>` can never satisfy. So these do not merely
//! fail against the old tree — they cannot be written against it, since neither the
//! node's `model_value` nor the click seam they need existed to compile against.

use widgetlab::core::{Scalar, View};
use widgetlab::decl::Declarative;
use widgetlab::runner::IntoView;
use widgetlab::tree::{EltId, InboundUpdate, WidgetTree};
use widgetlab::types::{PropKind, PropValue};

#[derive(Default, View)]
#[view(path = "radio_group.xml")]
struct Form {
    size: Scalar<String>,
    colour: Scalar<String>,
}

type Sent = Vec<(EltId, PropKind, PropValue)>;

fn pass(view: &mut Declarative<Form>, tree: &mut WidgetTree) -> Sent {
    widgetlab::runner::run_update_pass_public(view, tree);
    tree.pull_updates()
        .into_iter()
        .filter_map(|u| match u {
            InboundUpdate::SetProp { id, prop: (k, v) } => Some((id, k, v)),
            _ => None,
        })
        .collect()
}

fn sent(props: &Sent, id: EltId, kind: PropKind) -> Option<&PropValue> {
    props
        .iter()
        .find(|(i, k, _)| *i == id && *k == kind)
        .map(|(_, _, v)| v)
}

/// The button standing for `value`. Finding it at all proves `value=` reached the node.
fn radio(tree: &WidgetTree, value: &str) -> EltId {
    tree.all_nodes()
        .into_iter()
        .find(|id| tree.node(*id).model_value.as_deref() == Some(value))
        .unwrap_or_else(|| panic!("no radio button stands for {value:?}"))
}

/// What the button currently shows, as the tree records it.
fn is_checked(tree: &WidgetTree, id: EltId) -> Option<bool> {
    match tree.node(id).get_prop(PropKind::Checked) {
        Some(PropValue::Bool(b)) => Some(*b),
        _ => None,
    }
}

fn built() -> (Declarative<Form>, WidgetTree) {
    let mut state = Form::default();
    state.size.set("medium".into());
    state.colour.set("red".into());
    let mut view = IntoView::into_view(state);
    let tree = view.view();
    (view, tree)
}

/// Built and settled, so a later pass carries only what the click changed.
fn settled() -> (Declarative<Form>, WidgetTree) {
    let (mut view, mut tree) = built();
    let _ = pass(&mut view, &mut tree);
    (view, tree)
}

#[test]
fn only_the_button_matching_the_model_is_checked_at_mount() {
    let (mut view, mut tree) = built();
    let props = pass(&mut view, &mut tree);

    // The model holds a value, not a flag: each button compares itself against it.
    assert_eq!(sent(&props, radio(&tree, "medium"), PropKind::Checked), Some(&PropValue::Bool(true)));
    assert_eq!(sent(&props, radio(&tree, "small"), PropKind::Checked), Some(&PropValue::Bool(false)));
    assert_eq!(sent(&props, radio(&tree, "large"), PropKind::Checked), Some(&PropValue::Bool(false)));
    // The second group derives its own state from its own field.
    assert_eq!(sent(&props, radio(&tree, "red"), PropKind::Checked), Some(&PropValue::Bool(true)));
    assert_eq!(sent(&props, radio(&tree, "green"), PropKind::Checked), Some(&PropValue::Bool(false)));
}

#[test]
fn a_click_writes_the_value_string_into_the_model() {
    let (mut view, mut tree) = settled();
    let large = radio(&tree, "large");

    widgetlab::runner::click_public(&mut view, &mut tree, large);

    // The value, not `"true"` — `FromPropValue for String` accepts a bool, so sending
    // the checked flag instead would replace the selection with the text "true".
    assert_eq!(view.state().size.get(), "large");
}

#[test]
fn selecting_one_button_deselects_the_rest_of_its_group() {
    let (mut view, mut tree) = settled();
    let (small, medium, large) = (radio(&tree, "small"), radio(&tree, "medium"), radio(&tree, "large"));

    widgetlab::runner::click_public(&mut view, &mut tree, large);
    let props = pass(&mut view, &mut tree);

    assert_eq!(is_checked(&tree, large), Some(true));
    assert_eq!(is_checked(&tree, medium), Some(false));
    assert_eq!(is_checked(&tree, small), Some(false));

    // The one that changed is pushed; the clicked button already shows checked because
    // Qt toggled it, so re-sending that would be a message for nothing.
    assert_eq!(sent(&props, medium, PropKind::Checked), Some(&PropValue::Bool(false)));
    assert_eq!(sent(&props, large, PropKind::Checked), None);
}

#[test]
fn re_clicking_the_selected_button_re_asserts_it() {
    let (mut view, mut tree) = settled();
    let medium = radio(&tree, "medium");

    // `medium` is already the selection. Qt, with autoExclusive off, treats a radio as
    // a checkbox and has just toggled this one *off* — so the framework has to put it
    // back rather than read the unchanged model as "nothing to do".
    widgetlab::runner::click_public(&mut view, &mut tree, medium);
    let props = pass(&mut view, &mut tree);

    assert_eq!(view.state().size.get(), "medium");
    assert_eq!(sent(&props, medium, PropKind::Checked), Some(&PropValue::Bool(true)));
    assert_eq!(is_checked(&tree, medium), Some(true));
}

#[test]
fn one_group_does_not_disturb_the_other() {
    let (mut view, mut tree) = settled();
    let (red, green) = (radio(&tree, "red"), radio(&tree, "green"));

    let large = radio(&tree, "large");
    widgetlab::runner::click_public(&mut view, &mut tree, large);
    let props = pass(&mut view, &mut tree);

    assert_eq!(view.state().colour.get(), "red");
    assert_eq!(sent(&props, red, PropKind::Checked), None);
    assert_eq!(sent(&props, green, PropKind::Checked), None);
    assert_eq!(is_checked(&tree, red), Some(true));
    assert_eq!(is_checked(&tree, green), Some(false));
}

#[test]
fn a_button_with_no_value_is_not_part_of_any_group() {
    // `<RadioButton model="size">` without a `value=` stands for nothing, so it must
    // not be recorded as standing for the empty string — which would light it up
    // whenever the field happened to be empty.
    let (_, tree) = built();
    assert!(
        tree.all_nodes()
            .into_iter()
            .all(|id| tree.node(id).model_value.as_deref() != Some("")),
        "a node was recorded as standing for the empty string",
    );
}
