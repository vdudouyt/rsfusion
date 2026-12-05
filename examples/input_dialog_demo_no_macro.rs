//! The input dialogs demo written directly against `widgetlab::decl`.

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};

const NAME: usize = 0;
const STATUS: usize = 1;

#[derive(Default)]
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

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Input dialog demo")
        .width(560)
        .height(260)
        .with(|ui| {
            ui.vstack().spacing(8).with(|ui| {
                ui.text().expr(&[STATUS], |app| app.status.get().clone());
                ui.hstack().spacing(6).with(|ui| {
                    ui.button().text("Text…").on_click(App::ask_text);
                    ui.button().text("Integer…").on_click(App::ask_int);
                    ui.button().text("Number…").on_click(App::ask_double);
                    ui.button().text("Choose…").on_click(App::ask_item);
                });
            });
        });
}

fn main() {
    let state = App {
        name: Scalar::new(String::new()),
        status: Scalar::new("Open one of the input dialogs".into()),
    };
    let view = Declarative::new(state, build)
        .field(NAME, |app| &app.name, |app| &mut app.name)
        .field(STATUS, |app| &app.status, |app| &mut app.status);
    widgetlab::runner::run_default(view);
}
