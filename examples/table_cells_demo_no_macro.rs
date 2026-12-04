//! Table cells holding native widgets, written directly against `decl`.

use widgetlab::core::{Collection, Scalar};
use widgetlab::decl::{Declarative, Ui};

const ROWS: usize = 0;
const PICKED: usize = 1;
const STATUS: usize = 2;
const LOAD0: usize = 3;
const LOAD1: usize = 4;
const LOAD2: usize = 5;

#[derive(Default)]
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

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Table cells")
        .width(560)
        .height(340)
        .with(|ui| {
            ui.vstack().spacing(8).with(|ui| {
                ui.text()
                    .expr(&[STATUS], |app| format!("{}", app.status.get()));
                ui.table()
                    .model(ROWS)
                    .selection(PICKED)
                    .on_row_click(App::row_clicked)
                    .column("Name", Some(3))
                    .column("Size", Some(1))
                    .column("Load", Some(2))
                    .column("Action", Some(2))
                    .with(|ui| {
                        ui.progress_bar()
                            .progress_expr(&[LOAD0], |app| *app.load0.get())
                            .cell(0, 2);
                        ui.progress_bar()
                            .progress_expr(&[LOAD1], |app| *app.load1.get())
                            .cell(1, 2);
                        ui.progress_bar()
                            .progress_expr(&[LOAD2], |app| *app.load2.get())
                            .cell(2, 2);
                        ui.button().text("Open").on_click(App::action0).cell(0, 3);
                        ui.button().text("Open").on_click(App::action1).cell(1, 3);
                        ui.button().text("Open").on_click(App::action2).cell(2, 3);
                    });
            });
        });
}

fn main() {
    let state = App {
        rows: Collection::new(vec![
            vec!["alpha".into(), "12".into(), String::new(), String::new()],
            vec!["beta".into(), "3".into(), String::new(), String::new()],
            vec!["gamma".into(), "25".into(), String::new(), String::new()],
        ]),
        picked: Scalar::new(Vec::new()),
        status: Scalar::new("Cells contain native widgets".into()),
        load0: Scalar::new(20),
        load1: Scalar::new(60),
        load2: Scalar::new(85),
    };
    let view = Declarative::new(state, build)
        .field(ROWS, |app| &app.rows, |app| &mut app.rows)
        .field(PICKED, |app| &app.picked, |app| &mut app.picked)
        .field(STATUS, |app| &app.status, |app| &mut app.status)
        .field(LOAD0, |app| &app.load0, |app| &mut app.load0)
        .field(LOAD1, |app| &app.load1, |app| &mut app.load1)
        .field(LOAD2, |app| &app.load2, |app| &mut app.load2);

    widgetlab::runner::run_default(view);
}
