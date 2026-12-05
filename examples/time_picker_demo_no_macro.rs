//! The time picker demo written directly against `widgetlab::decl`.

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};

const CLOCK: usize = 0;
const STATUS: usize = 1;

#[derive(Default)]
struct App {
    clock: Scalar<String>,
    status: Scalar<String>,
}

impl App {
    fn changed(&mut self) {
        self.status.set(format!("Time changed to {}", self.clock.get()));
    }
}

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Time picker demo")
        .width(420)
        .height(220)
        .with(|ui| {
            ui.vstack().spacing(8).with(|ui| {
                ui.text().expr(&[CLOCK], |app| {
                    format!("Time: {}", app.clock.get())
                });
                ui.time_picker().model(CLOCK).on_change(App::changed);
                ui.text().expr(&[STATUS], |app| app.status.get().clone());
            });
        });
}

fn main() {
    let state = App {
        clock: Scalar::new("12:34:56".into()),
        status: Scalar::new("Change the time".into()),
    };
    let view = Declarative::new(state, build)
        .field(CLOCK, |app| &app.clock, |app| &mut app.clock)
        .field(STATUS, |app| &app.status, |app| &mut app.status);
    widgetlab::runner::run_default(view);
}
