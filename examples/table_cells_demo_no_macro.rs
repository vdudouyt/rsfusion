//! Table cells holding native widgets, written directly against `decl`.

use rsfusion::core::{Collection, Scalar};
use rsfusion::decl::{Declarative, Ui};

const ROWS: usize = 0;
const PICKED: usize = 1;
const STATUS: usize = 2;

#[derive(Clone, Default)]
struct Row {
    name: String,
    size: i32,
    load: i64,
}

#[derive(Default)]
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

fn build(ui: &mut Ui<App>) {
    ui.window().title("Table cells").with(|ui| {
        ui.vstack().spacing(8).with(|ui| {
            ui.text()
                .expr(&[STATUS], |app| format!("{}", app.status.get()));
            let table = ui
                .table()
                .selection(PICKED)
                .on_row_click(App::row_clicked)
                .column("Name", Some(3))
                .column("Size", Some(1))
                .column("Load", Some(2))
                .column("Action", Some(2));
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
                        ui.progress_bar()
                            .progress(item.load)
                            .table_cell(table_id, row, 2);
                        ui.button()
                            .text("Open")
                            .on_click(App::open)
                            .table_cell(table_id, row, 3);
                    },
                );
            });
        });
    });
}

fn main() {
    let state = App {
        rows: Collection::new(vec![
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
        ]),
        picked: Scalar::new(Vec::new()),
        status: Scalar::new("Cells contain native widgets".into()),
    };
    let view = Declarative::new(state, build)
        .repeat_field(ROWS, |app| &app.rows, |app| &mut app.rows)
        .field(PICKED, |app| &app.picked, |app| &mut app.picked)
        .field(STATUS, |app| &app.status, |app| &mut app.status);

    rsfusion::runner::run(view);
}
