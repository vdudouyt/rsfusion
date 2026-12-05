//! The tree demo written directly against `widgetlab::decl`.

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};

const ROWS: usize = 0;
const PICKED: usize = 1;
const STATUS: usize = 2;

#[derive(Default)]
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

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Tree demo")
        .width(620)
        .height(380)
        .with(|ui| {
            ui.vstack().spacing(6).with(|ui| {
                ui.text().expr(&[STATUS], |app| app.status.get().clone());
                ui.tree()
                    .model(ROWS)
                    .selection(PICKED)
                    .on_row_click(App::row_clicked)
                    .column("Name", Some(2))
                    .column("Value", Some(1));
            });
        });
}

fn main() {
    let state = App {
        rows: Scalar::new(vec![
            vec!["0".into(), "Root".into(), "1".into()],
            vec!["1".into(), "Child".into(), "2".into()],
            vec!["1".into(), "Sibling".into(), "3".into()],
            vec!["0".into(), "Other root".into(), "4".into()],
        ]),
        picked: Scalar::new(Vec::new()),
        status: Scalar::new("Click a tree row".into()),
    };
    let view = Declarative::new(state, build)
        .field(ROWS, |app| &app.rows, |app| &mut app.rows)
        .field(PICKED, |app| &app.picked, |app| &mut app.picked)
        .field(STATUS, |app| &app.status, |app| &mut app.status);
    widgetlab::runner::run_default(view);
}
