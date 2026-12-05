//! The native colour chooser.

use widgetlab::core::{Scalar, View};
use widgetlab::types::Color;

#[derive(Default, View)]
#[view(path = "color_dialog_demo.xml")]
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

fn main() {
    let mut app = App::default();
    app.status.set("No color picked yet".into());
    widgetlab::runner::run_default(app);
}
