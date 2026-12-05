//! Demonstrates the Qt-backed widgets added after the original vocabulary:
//! splitter, tree, rich-text editor, floating-point spin box, scroll bar, time
//! picker, plus a menu bar, toolbar and tray declaration.

use widgetlab::core::{Scalar, View};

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

fn main() {
    let mut view = NewWidgets::default();
    view.tree_rows.set(vec![
        vec!["0".into(), "Root".into(), "—".into()],
        vec!["1".into(), "Child".into(), "1".into()],
        vec!["0".into(), "Second".into(), "2".into()],
    ]);
    view.html.set("<b>Rich</b> text".into());
    view.ratio.set(1.25);
    view.position.set(40);
    view.clock.set("12:34:56".into());

    widgetlab::runner::run_default(view);
}
