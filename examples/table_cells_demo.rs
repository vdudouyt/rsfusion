//! Native widgets placed into table cells: a progress bar and a button per row.

use widgetlab::core::{Collection, Scalar, View};

#[derive(Default, View)]
#[view(path = "table_cells_demo.xml")]
struct App {
    rows: Collection<Vec<String>>,
    picked: Scalar<Vec<usize>>,
    status: Scalar<String>,
    load0: Scalar<i64>,
    load1: Scalar<i64>,
    load2: Scalar<i64>,
}

impl App {
    fn row_clicked(&mut self, index: usize) {
        self.status.set(format!("Selected row {index}"));
    }

    fn action0(&mut self) {
        self.status.set("Action: alpha".into());
    }

    fn action1(&mut self) {
        self.status.set("Action: beta".into());
    }

    fn action2(&mut self) {
        self.status.set("Action: gamma".into());
    }
}

fn main() {
    let mut app = App::default();
    app.rows.set(vec![
        vec!["alpha".into(), "12".into(), String::new(), String::new()],
        vec!["beta".into(), "3".into(), String::new(), String::new()],
        vec!["gamma".into(), "25".into(), String::new(), String::new()],
    ]);
    app.status.set("Cells contain native widgets".into());
    app.load0.set(20);
    app.load1.set(60);
    app.load2.set(85);
    widgetlab::runner::run_default(app);
}
