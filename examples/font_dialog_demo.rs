//! The native font chooser.

use widgetlab::core::{Scalar, View};
use widgetlab::types::Font;

#[derive(Default, View)]
#[view(path = "font_dialog_demo.xml")]
struct App {
    font: Font,
    status: Scalar<String>,
}

impl App {
    fn pick(&mut self) {
        match widgetlab::fontdialog::pick(self.font.clone()) {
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

fn main() {
    let mut app = App::default();
    app.font = Font {
        family: "Sans Serif".into(),
        point_size: 12,
        ..Font::default()
    };
    app.status.set("No font picked yet".into());
    widgetlab::runner::run_default(app);
}
