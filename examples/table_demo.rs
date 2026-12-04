//! A table bound to a collection, with selection and header sorting.

use widgetlab::core::{Collection, Scalar, View};

#[derive(Default, View)]
#[view(path = "table_demo.xml")]
struct App {
    rows: Collection<Vec<String>>,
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
            .and_then(|row| row.first())
            .cloned()
            .unwrap_or_else(|| "?".to_string());
        self.selected
            .set(format!("Selected row {index}: {name}"));
    }

    fn sort_by(&mut self, column: usize) {
        let mut rows = self.rows.get().to_vec();
        if column == 0 {
            rows.sort_by(|a, b| a.first().cmp(&b.first()));
        } else {
            rows.sort_by_key(|row| {
                row.get(1)
                    .and_then(|value| value.parse::<i32>().ok())
                    .unwrap_or(0)
            });
        }
        self.rows.set(rows);
        self.status.set(format!("Sorted by column {column}"));
    }
}

fn main() {
    let mut app = App::default();
    app.rows.set(vec![
        vec!["alpha".into(), "12".into()],
        vec!["beta".into(), "3".into()],
        vec!["gamma".into(), "25".into()],
    ]);
    app.status.set("Click a row or a column header".into());
    app.selected.set("No row selected".into());
    widgetlab::runner::run_default(app);
}
