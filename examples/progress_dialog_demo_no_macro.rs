//! The progress dialog demo written directly against `widgetlab::decl`.

use std::time::Duration;
use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};
use widgetlab::ProgressDialog;

const STATUS: usize = 0;

#[derive(Default)]
struct App {
    status: Scalar<String>,
}

impl App {
    fn run(&mut self) {
        let mut progress = ProgressDialog::open("Working", "Working…", 0, 100, true);
        for value in 0..=100 {
            if progress.was_cancelled() {
                self.status.set(format!("Cancelled at {value}%"));
                return;
            }
            progress.set_value(value);
            std::thread::sleep(Duration::from_millis(10));
        }
        let cancelled = progress.close();
        self.status.set(if cancelled {
            "Cancelled".into()
        } else {
            "Finished".into()
        });
    }
}

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Progress dialog demo")
        .width(520)
        .height(200)
        .with(|ui| {
            ui.vstack().spacing(10).with(|ui| {
                ui.text().expr(&[STATUS], |app| app.status.get().clone());
                ui.button().text("Run a long task…").on_click(App::run);
            });
        });
}

fn main() {
    let state = App {
        status: Scalar::new("Start the task".into()),
    };
    let view = Declarative::new(state, build)
        .field(STATUS, |app| &app.status, |app| &mut app.status);
    widgetlab::runner::run_default(view);
}
