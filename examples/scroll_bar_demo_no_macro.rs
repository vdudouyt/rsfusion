//! The scroll bar demo written directly against `widgetlab::decl`.

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};

const POSITION: usize = 0;
const STATUS: usize = 1;

#[derive(Default)]
struct App {
    position: Scalar<i64>,
    status: Scalar<String>,
}

impl App {
    fn changed(&mut self) {
        self.status.set(format!("Scrolled to {}", self.position.get()));
    }
}

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Scroll bar demo")
        .width(620)
        .height(200)
        .with(|ui| {
            ui.vstack().spacing(8).with(|ui| {
                ui.text().expr(&[POSITION], |app| {
                    format!("Position: {}", app.position.get())
                });
                ui.scroll_bar()
                    .model(POSITION)
                    .min(0)
                    .max(200)
                    .page_step(20)
                    .horizontal(true)
                    .on_change(App::changed);
                ui.text().expr(&[STATUS], |app| app.status.get().clone());
            });
        });
}

fn main() {
    let state = App {
        position: Scalar::new(40),
        status: Scalar::new("Drag the scroll bar".into()),
    };
    let view = Declarative::new(state, build)
        .field(POSITION, |app| &app.position, |app| &mut app.position)
        .field(STATUS, |app| &app.status, |app| &mut app.status);
    widgetlab::runner::run_default(view);
}
