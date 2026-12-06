//! The native colour chooser.

use rsfusion::core::{Scalar, View};
use rsfusion::types::Color;

#[derive(Default, View)]
#[view(path = "color_dialog_demo.xml")]
struct App {
    color: Scalar<Color>,
    status: Scalar<String>,
}

impl App {
    fn pick(&mut self) {
        match rsfusion::colordialog::pick(*self.color.get()) {
            Some(color) => {
                self.color.set(color);
                self.status.set(format!("Picked {color:?}"));
            }
            None => self.status.set("Color dialog cancelled".into()),
        }
    }
}

fn main() {
    let mut app = App::default();
    app.status.set("No color picked yet".into());
    rsfusion::runner::run_default(app);
}
