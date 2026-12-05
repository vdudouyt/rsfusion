//! The post-Qt-widget vocabulary: splitter, tree, rich text, floating-point
//! spin box, scroll bar, time picker, plus the structural menu/toolbar/tray
//! declarations. This keeps the macro mappings and the declarative structs
//! honest even when the dummy backend is the only one running.

use widgetlab::core::{Scalar, View};
use widgetlab::runner::IntoView;
use widgetlab::tree::{InboundUpdate, WidgetKind};
use widgetlab::types::{PropKind, PropValue};

#[derive(Default, View)]
#[view(path = "new_widgets.xml")]
struct NewWidgets {
    tree_rows: Scalar<Vec<Vec<String>>>,
    tree_picked: Scalar<Vec<usize>>,
    html: Scalar<String>,
    ratio: Scalar<f64>,
    position: Scalar<i64>,
    clock: Scalar<String>,
}

impl NewWidgets {
    fn handle_menu_action(&mut self, _action: &str) {}
}

fn build() -> (
    Vec<(WidgetKind, PropKind, PropValue)>,
    Option<widgetlab::ToolBarConfig>,
    Option<widgetlab::TrayIconConfig>,
) {
    let mut controller = NewWidgets::default();
    controller.tree_rows.set(vec![
        vec!["0".into(), "Root".into(), "1".into()],
        vec!["1".into(), "Child".into(), "2".into()],
    ]);
    controller.html.set("<b>Rich</b>".into());
    controller.ratio.set(1.25);
    controller.position.set(40);
    controller.clock.set("12:34:56".into());

    let mut view = IntoView::into_view(controller);
    let tool_bar = view.tool_bar();
    let tray = view.tray_icon();
    let mut tree = view.view();

    let mut kinds = std::collections::HashMap::new();
    let mut props = Vec::new();
    for update in tree.pull_updates() {
        match update {
            InboundUpdate::Create { id, kind, .. } => {
                kinds.insert(id.raw(), kind);
            }
            InboundUpdate::SetProp {
                id,
                prop: (kind, value),
            } => {
                if let Some(&widget) = kinds.get(&id.raw()) {
                    props.push((widget, kind, value));
                }
            }
            _ => {}
        }
    }
    (props, tool_bar, tray)
}

fn has(
    props: &[(WidgetKind, PropKind, PropValue)],
    widget: WidgetKind,
    prop: PropKind,
    value: PropValue,
) -> bool {
    props
        .iter()
        .any(|(w, k, v)| *w == widget && *k == prop && *v == value)
}

#[test]
fn every_new_widget_reaches_the_backend() {
    let (props, tool_bar, tray) = build();

    assert!(has(
        &props,
        WidgetKind::Splitter,
        PropKind::Orientation,
        PropValue::Bool(true)
    ));
    assert!(has(
        &props,
        WidgetKind::Tree,
        PropKind::Rows,
        PropValue::Rows(vec![
            vec!["0".into(), "Root".into(), "1".into()],
            vec!["1".into(), "Child".into(), "2".into()],
        ])
    ));
    assert!(has(
        &props,
        WidgetKind::Tree,
        PropKind::Tabs,
        PropValue::Rows(vec![
            vec!["Name".into(), "1".into()],
            vec!["Value".into(), "1".into()]
        ])
    ));
    assert!(has(
        &props,
        WidgetKind::RichTextArea,
        PropKind::Placeholder,
        PropValue::Text("rich text".into())
    ));
    assert!(has(
        &props,
        WidgetKind::RichTextArea,
        PropKind::Text,
        PropValue::Text("<b>Rich</b>".into())
    ));
    assert!(has(
        &props,
        WidgetKind::DoubleSpinBox,
        PropKind::Min,
        PropValue::Float(0.5)
    ));
    assert!(has(
        &props,
        WidgetKind::DoubleSpinBox,
        PropKind::Max,
        PropValue::Float(2.5)
    ));
    assert!(has(
        &props,
        WidgetKind::DoubleSpinBox,
        PropKind::Decimals,
        PropValue::Int(3)
    ));
    assert!(has(
        &props,
        WidgetKind::ScrollBar,
        PropKind::PageStep,
        PropValue::Int(20)
    ));
    assert!(has(
        &props,
        WidgetKind::ScrollBar,
        PropKind::Orientation,
        PropValue::Bool(true)
    ));
    assert!(has(
        &props,
        WidgetKind::ScrollBar,
        PropKind::Value,
        PropValue::Int(40)
    ));
    assert!(has(
        &props,
        WidgetKind::DoubleSpinBox,
        PropKind::Value,
        PropValue::Float(1.25)
    ));
    assert!(has(
        &props,
        WidgetKind::TimePicker,
        PropKind::Text,
        PropValue::Text("12:34:56".into())
    ));

    let tool_bar = tool_bar.expect("toolbar declaration was not read");
    assert_eq!(tool_bar.label, "Main");
    assert_eq!(tool_bar.items.len(), 3);
    assert!(tool_bar.items[1].separator);

    let tray = tray.expect("tray declaration was not read");
    assert_eq!(tray.tooltip, "WidgetLab");
    assert_eq!(tray.items.len(), 3);
}
