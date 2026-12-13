//! A table whose rows are built from a collection, with selection and header
//! sorting.

use rsfusion::core::{Collection, Scalar, View};

#[derive(Clone, Default)]
struct Row {
    name: String,
    size: i32,
}

#[derive(Default, View)]
#[view(path = "table_demo.xml")]
struct App {
    rows: Collection<Row>,
    picked: Scalar<Vec<usize>>,
    status: Scalar<String>,
    selected: Scalar<String>,
}

impl App {
    fn row_clicked(&mut self, index: usize) {
        let name = self
            .rows
            .get()
            .get(index)
            .map(|row| row.name.clone())
            .unwrap_or_else(|| "?".to_string());
        self.selected.set(format!("Selected row {index}: {name}"));
    }

    fn sort_by(&mut self, column: usize) {
        let mut rows = self.rows.get().to_vec();
        if column == 0 {
            rows.sort_by(|a, b| a.name.cmp(&b.name));
        } else {
            rows.sort_by_key(|row| row.size);
        }
        self.rows.set(rows);
        self.status.set(format!("Sorted by column {column}"));
    }
}

fn main() {
    let mut app = App::default();
    app.rows.set(vec![
        Row {
            name: "alpha".into(),
            size: 12,
        },
        Row {
            name: "beta".into(),
            size: 3,
        },
        Row {
            name: "gamma".into(),
            size: 25,
        },
    ]);
    app.status.set("Click a row or a column header".into());
    app.selected.set("No row selected".into());
    rsfusion::runner::run(app);
}
