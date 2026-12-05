//! The four `QInputDialog` modes.

use widgetlab::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "input_dialog_demo.xml")]
struct App {
    name: Scalar<String>,
    status: Scalar<String>,
}

impl App {
    fn ask_text(&mut self) {
        if let Some(text) =
            widgetlab::inputdialog::text("Your name", "Name:", self.name.get(), false)
        {
            self.name.set(text.clone());
            self.status.set(format!("Hello, {text}!"));
        } else {
            self.status.set("Text input cancelled".into());
        }
    }

    fn ask_int(&mut self) {
        match widgetlab::inputdialog::int("Count", "How many?", 3, 0, 100, 1) {
            Some(value) => self.status.set(format!("Chose {value}")),
            None => self.status.set("Integer input cancelled".into()),
        }
    }

    fn ask_double(&mut self) {
        match widgetlab::inputdialog::double("Ratio", "Ratio:", 1.5, 0.0, 10.0, 2) {
            Some(value) => self.status.set(format!("Chose {value:.2}")),
            None => self.status.set("Number input cancelled".into()),
        }
    }

    fn ask_item(&mut self) {
        let items = vec!["Alpha".to_string(), "Beta".to_string(), "Gamma".to_string()];
        match widgetlab::inputdialog::item("Pick one", "Choice:", &items, 0, false) {
            Some(index) => self.status.set(format!("Chose {}", items[index])),
            None => self.status.set("Choice cancelled".into()),
        }
    }
}

fn main() {
    let mut app = App::default();
    app.status.set("Open one of the input dialogs".into());
    widgetlab::runner::run_default(app);
}
