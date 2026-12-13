//! Native widgets placed into table cells: a progress bar and a button per row.

use rsfusion::core::{Collection, Scalar, View};

#[derive(Clone, Default)]
struct Row {
    name: String,
    size: i32,
    load: i64,
}

#[derive(Default, View)]
#[view(path = "table_cells_demo.xml")]
struct App {
    rows: Collection<Row>,
    picked: Scalar<Vec<usize>>,
    status: Scalar<String>,
}

impl App {
    fn row_clicked(&mut self, index: usize) {
        self.status.set(format!("Selected row {index}"));
    }

    fn open(&mut self) {
        let name = self
            .picked
            .get()
            .first()
            .and_then(|index| self.rows.get().get(*index))
            .map(|row| row.name.clone())
            .unwrap_or_else(|| "?".to_string());
        self.status.set(format!("Action: {name}"));
    }
}

fn main() {
    let mut app = App::default();
    app.rows.set(vec![
        Row {
            name: "alpha".into(),
            size: 12,
            load: 20,
        },
        Row {
            name: "beta".into(),
            size: 3,
            load: 60,
        },
        Row {
            name: "gamma".into(),
            size: 25,
            load: 85,
        },
    ]);
    app.status.set("Cells contain native widgets".into());
    rsfusion::runner::run(app);
}
