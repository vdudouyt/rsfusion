//! The menu bar demo written directly against `widgetlab::decl`.

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};
use widgetlab::menu::{MenuBarEntry, MenuItem};

const STATUS: usize = 0;

#[derive(Default)]
struct App {
    status: Scalar<String>,
}

impl App {
    fn handle_menu_action(&mut self, action: &str) {
        match action {
            "quit" => widgetlab::runner::request_quit(),
            "hello" => self.status.set("Hello from the menu bar!".into()),
            "about" => self.status.set("Menu bar demo".into()),
            other => self.status.set(format!("Unknown action: {other}")),
        }
    }
}

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Menu bar demo")
        .width(520)
        .height(220)
        .with(|ui| {
            ui.vstack().spacing(8).with(|ui| {
                ui.text().expr(&[STATUS], |app| app.status.get().clone());
                ui.text().text("Use the menu bar above.");
            });
        });
}

fn main() {
    let state = App {
        status: Scalar::new("Pick something from the menu".into()),
    };
    let menu_bar = vec![
        MenuBarEntry::new(
            "File",
            vec![
                MenuItem::new("Say hello", "hello").tooltip("Show a greeting"),
                MenuItem::separator(),
                MenuItem::new("Quit", "quit"),
            ],
        ),
        MenuBarEntry::new("Help", vec![MenuItem::new("About", "about")]),
    ];
    let view = Declarative::new(state, build)
        .field(STATUS, |app| &app.status, |app| &mut app.status)
        .menu_bar(menu_bar)
        .on_menu_action(App::handle_menu_action);
    widgetlab::runner::run_default(view);
}
