//! A hierarchical tree with row selection and click reporting.

use widgetlab::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "tree_demo.xml")]
struct App {
    rows: Scalar<Vec<Vec<String>>>,
    picked: Scalar<Vec<usize>>,
    status: Scalar<String>,
}

impl App {
    fn row_clicked(&mut self, index: usize) {
        let name = self
            .rows
            .get()
            .iter()
            .filter(|row| row.first().map(String::as_str) == Some("0"))
            .nth(index)
            .and_then(|row| row.get(1))
            .cloned()
            .unwrap_or_else(|| "?".to_string());
        self.status.set(format!("Clicked top-level row {index}: {name}"));
    }
}

fn main() {
    let mut app = App::default();
    app.rows.set(vec![
        vec!["0".into(), "Root".into(), "1".into()],
        vec!["1".into(), "Child".into(), "2".into()],
        vec!["1".into(), "Sibling".into(), "3".into()],
        vec!["0".into(), "Other root".into(), "4".into()],
    ]);
    app.status.set("Click a tree row".into());
    widgetlab::runner::run_default(app);
}
