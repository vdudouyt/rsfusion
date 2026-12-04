//! The table demo written directly against `widgetlab::decl`.

use widgetlab::core::{Collection, Scalar};
use widgetlab::decl::{Declarative, Ui};

const ROWS: usize = 0;
const PICKED: usize = 1;
const STATUS: usize = 2;
const SELECTED: usize = 3;

#[derive(Default)]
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

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Table demo")
        .width(480)
        .height(320)
        .with(|ui| {
            ui.vstack().spacing(8).with(|ui| {
                ui.text()
                    .expr(&[STATUS], |app| format!("{}", app.status.get()));
                ui.table()
                    .model(ROWS)
                    .selection(PICKED)
                    .on_row_click(App::row_clicked)
                    .on_header_click(App::sort_by)
                    .column("Name", Some(3))
                    .column("Size", Some(1));
                ui.text()
                    .expr(&[SELECTED], |app| format!("{}", app.selected.get()));
            });
        });
}

fn main() {
    let state = App {
        rows: Collection::new(vec![
            vec!["alpha".into(), "12".into()],
            vec!["beta".into(), "3".into()],
            vec!["gamma".into(), "25".into()],
        ]),
        picked: Scalar::new(Vec::new()),
        status: Scalar::new("Click a row or a column header".into()),
        selected: Scalar::new("No row selected".into()),
    };
    let view = Declarative::new(state, build)
        .field(ROWS, |app| &app.rows, |app| &mut app.rows)
        .field(PICKED, |app| &app.picked, |app| &mut app.picked)
        .field(STATUS, |app| &app.status, |app| &mut app.status)
        .field(SELECTED, |app| &app.selected, |app| &mut app.selected);

    widgetlab::runner::run_default(view);
}
