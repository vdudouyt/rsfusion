//! The shortcut demo written directly against `widgetlab::decl`.

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};

const MESSAGE: usize = 0;

#[derive(Default)]
struct App {
    message: Scalar<String>,
}

impl App {
    fn quit(&mut self) {
        self.message.set("quit".into());
    }

    fn toggle_search(&mut self) {
        self.message.set("toggle_search".into());
    }

    fn open_find(&mut self) {
        self.message.set("open_find".into());
    }

    fn cancel_search(&mut self) {
        self.message.set("cancel_search".into());
    }
}

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Shortcuts")
        .width(360)
        .height(160)
        .with(|ui| {
            ui.vstack().spacing(10).with(|ui| {
                ui.text()
                    .expr(&[MESSAGE], |app| format!("{}", app.message.get()));
            });
        });
}

fn main() {
    let state = App {
        message: Scalar::new("Press a shortcut".into()),
    };
    let view = Declarative::new(state, build)
        .field(MESSAGE, |app| &app.message, |app| &mut app.message)
        .shortcut("Q", "Ctrl", "#quit", App::quit)
        .shortcut("Z", "Ctrl", "#toggle_search", App::toggle_search)
        .shortcut("F", "Ctrl", "#open_find", App::open_find)
        .shortcut("Escape", "", "#cancel_search", App::cancel_search);

    widgetlab::runner::run_default(view);
}
