//! The font chooser demo written directly against `rsfusion::decl`.

use rsfusion::core::Scalar;
use rsfusion::decl::{Declarative, Ui};
use rsfusion::types::Font;

const STATUS: usize = 0;

#[derive(Default)]
struct App {
    font: Font,
    status: Scalar<String>,
}

impl App {
    fn pick(&mut self) {
        match rsfusion::fontdialog::pick(self.font.clone()) {
            Some(font) => {
                self.status.set(format!(
                    "{} {}pt{}",
                    font.family,
                    font.point_size,
                    if font.bold { " bold" } else { "" }
                ));
                self.font = font;
            }
            None => self.status.set("Font dialog cancelled".into()),
        }
    }
}

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Font dialog demo")
        .width(480)
        .height(200)
        .with(|ui| {
            ui.vstack().spacing(10).with(|ui| {
                ui.text().expr(&[STATUS], |app| app.status.get().clone());
                ui.button().text("Choose a font…").on_click(App::pick);
            });
        });
}

fn main() {
    let state = App {
        font: Font {
            family: "Sans Serif".into(),
            point_size: 12,
            ..Font::default()
        },
        status: Scalar::new("No font picked yet".into()),
    };
    let view = Declarative::new(state, build)
        .field(STATUS, |app| &app.status, |app| &mut app.status);
    rsfusion::runner::run_default(view);
}
