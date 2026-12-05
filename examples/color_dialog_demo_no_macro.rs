//! The colour chooser demo written directly against `widgetlab::decl`.

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};
use widgetlab::types::Color;

const COLOR: usize = 0;
const STATUS: usize = 1;

#[derive(Default)]
struct App {
    color: Scalar<Color>,
    status: Scalar<String>,
}

impl App {
    fn pick(&mut self) {
        match widgetlab::colordialog::pick(*self.color.get()) {
            Some(color) => {
                self.color.set(color);
                self.status.set(format!("Picked {color:?}"));
            }
            None => self.status.set("Color dialog cancelled".into()),
        }
    }
}

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Color dialog demo")
        .width(480)
        .height(200)
        .with(|ui| {
            ui.vstack().spacing(10).with(|ui| {
                ui.text().expr(&[STATUS], |app| app.status.get().clone());
                ui.button().text("Choose a color…").on_click(App::pick);
            });
        });
}

fn main() {
    let state = App {
        color: Scalar::new(Color::Inherit),
        status: Scalar::new("No color picked yet".into()),
    };
    let view = Declarative::new(state, build)
        .field(COLOR, |app| &app.color, |app| &mut app.color)
        .field(STATUS, |app| &app.status, |app| &mut app.status);
    widgetlab::runner::run_default(view);
}
