//! The table demo written directly against `rsfusion::decl`.

use rsfusion::core::{Collection, Scalar};
use rsfusion::decl::{Declarative, Ui};

const ROWS: usize = 0;
const PICKED: usize = 1;
const STATUS: usize = 2;
const SELECTED: usize = 3;

#[derive(Clone, Default)]
struct Row {
    name: String,
    size: i32,
}

#[derive(Default)]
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

fn build(ui: &mut Ui<App>) {
    ui.window().title("Table demo").with(|ui| {
        ui.vstack().spacing(8).with(|ui| {
            ui.text()
                .expr(&[STATUS], |app| format!("{}", app.status.get()));
            let table = ui
                .table()
                .selection(PICKED)
                .on_row_click(App::row_clicked)
                .on_header_click(App::sort_by)
                .column("Name", Some(3))
                .column("Size", Some(1));
            let table_id = table.node_id();
            table.with(|ui| {
                rsfusion::table::repeat_rows(
                    ui,
                    table_id,
                    ROWS,
                    0,
                    |app: &App| app.rows.get().to_vec(),
                    move |ui, row, item: &Row| {
                        ui.text()
                            .text(item.name.clone())
                            .table_cell(table_id, row, 0);
                        ui.text()
                            .text(item.size.to_string())
                            .table_cell(table_id, row, 1);
                    },
                );
            });
            ui.text()
                .expr(&[SELECTED], |app| format!("{}", app.selected.get()));
        });
    });
}

fn main() {
    let state = App {
        rows: Collection::new(vec![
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
        ]),
        picked: Scalar::new(Vec::new()),
        status: Scalar::new("Click a row or a column header".into()),
        selected: Scalar::new("No row selected".into()),
    };
    let view = Declarative::new(state, build)
        .repeat_field(ROWS, |app| &app.rows, |app| &mut app.rows)
        .field(PICKED, |app| &app.picked, |app| &mut app.picked)
        .field(STATUS, |app| &app.status, |app| &mut app.status)
        .field(SELECTED, |app| &app.selected, |app| &mut app.selected);

    rsfusion::runner::run(view);
}
