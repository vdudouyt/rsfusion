//! Initial keyboard focus: a widget-level `focus` flag or bound boolean field.
//! Both lower to a `PropKind::Focus` message on the target widget so every
//! port can focus it when the window appears.

use rsfusion::core::{Scalar, View};
use rsfusion::decl::{Declarative, Ui};
use rsfusion::ports::dummy::DummyBackend;
use rsfusion::ports::Services;
use rsfusion::runner::IntoView;
use rsfusion::tree::{EltId, InboundUpdate, WidgetKind, WidgetTree};
use rsfusion::types::{PropKind, PropValue};

#[derive(Default, View)]
#[view(path = "focus_flag.xml")]
struct FlagForm {
    first: Scalar<String>,
    notes: Scalar<String>,
    bound: Scalar<String>,
    focus_bound: Scalar<bool>,
}

fn field(tree: &WidgetTree, kind: WidgetKind, index: usize) -> EltId {
    tree.all_nodes()
        .into_iter()
        .filter(|id| tree.node(*id).kind == kind)
        .nth(index)
        .expect("missing widget")
}

fn focused_prop(tree: &WidgetTree, id: EltId) -> Option<&PropValue> {
    tree.node(id).get_prop(PropKind::Focus)
}

#[test]
fn widget_focus_flag_marks_that_widget() {
    let mut view = IntoView::into_view(FlagForm::default());
    let tree = view.view();
    let target = field(&tree, WidgetKind::TextArea, 0);
    assert_eq!(focused_prop(&tree, target), Some(&PropValue::Bool(true)));
    assert_eq!(
        focused_prop(&tree, field(&tree, WidgetKind::TextField, 0)),
        None
    );
}

#[test]
fn a_bound_focus_field_re_evaluates() {
    let mut state = FlagForm::default();
    state.focus_bound.set(true);
    let mut view = IntoView::into_view(state);
    let mut tree = view.view();
    let bound = field(&tree, WidgetKind::TextField, 1);
    assert_eq!(focused_prop(&tree, bound), Some(&PropValue::Bool(true)));
    tree.pull_updates();

    view.state_mut().focus_bound.set(false);
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    assert!(tree.pull_updates().iter().any(|update| matches!(
        update,
        InboundUpdate::SetProp {
            id,
            prop: (PropKind::Focus, PropValue::Bool(false)),
        } if *id == bound
    )));
}

#[test]
fn the_focus_message_reaches_the_backend() {
    let mut view = IntoView::into_view(FlagForm::default());
    let mut tree = view.view();
    let target = field(&tree, WidgetKind::TextArea, 0);

    let mut backend = DummyBackend::new();
    backend.push_updates(tree.pull_updates());
    assert_eq!(
        backend.prop_value(target, PropKind::Focus),
        Some(&PropValue::Bool(true))
    );
}

#[test]
fn the_declarative_builder_accepts_the_focus_flag() {
    #[derive(Default)]
    struct Form {
        name: Scalar<String>,
    }

    fn build(ui: &mut Ui<Form>) {
        ui.window().with(|ui| {
            ui.vstack().with(|ui| {
                ui.text_field().model(0).focus(true);
            });
        });
    }

    let mut view = Declarative::new(Form::default(), build).field(
        0,
        |form: &Form| &form.name,
        |form: &mut Form| &mut form.name,
    );
    let tree = view.view();
    let target = field(&tree, WidgetKind::TextField, 0);
    assert_eq!(focused_prop(&tree, target), Some(&PropValue::Bool(true)));
}
