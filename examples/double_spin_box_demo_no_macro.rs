//! The double spin box demo written directly against `widgetlab::decl`.

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};

const RATIO: usize = 0;
const STATUS: usize = 1;

#[derive(Default)]
struct App {
    ratio: Scalar<f64>,
    status: Scalar<String>,
}

impl App {
    fn changed(&mut self) {
        self.status.set(format!("Ratio is now {}", self.ratio.get()));
    }
}

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Double spin box demo")
        .width(420)
        .height(220)
        .with(|ui| {
            ui.vstack().spacing(8).with(|ui| {
                ui.text().expr(&[RATIO], |app| {
                    format!("Ratio: {}", app.ratio.get())
                });
                ui.double_spin_box()
                    .model(RATIO)
                    .min_f64(0.5)
                    .max_f64(2.5)
                    .decimals(3)
                    .on_change(App::changed);
                ui.text().expr(&[STATUS], |app| app.status.get().clone());
            });
        });
}

fn main() {
    let state = App {
        ratio: Scalar::new(1.25),
        status: Scalar::new("Adjust the ratio".into()),
    };
    let view = Declarative::new(state, build)
        .field(RATIO, |app| &app.ratio, |app| &mut app.ratio)
        .field(STATUS, |app| &app.status, |app| &mut app.status);
    widgetlab::runner::run_default(view);
}
