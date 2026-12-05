//! The toolbar demo written directly against `widgetlab::decl`.

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};
use widgetlab::menu::MenuItem;
use widgetlab::ToolBarConfig;

const STATUS: usize = 0;

#[derive(Default)]
struct App {
    status: Scalar<String>,
}

impl App {
    fn handle_menu_action(&mut self, action: &str) {
        match action {
            "quit" => widgetlab::runner::request_quit(),
            "hello" => self.status.set("Hello from the toolbar!".into()),
            "toggle" => self.status.set("Toolbar action toggled".into()),
            other => self.status.set(format!("Unknown action: {other}")),
        }
    }
}

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Tool bar demo")
        .width(520)
        .height(220)
        .with(|ui| {
            ui.vstack().spacing(8).with(|ui| {
                ui.text().expr(&[STATUS], |app| app.status.get().clone());
                ui.text().text("Use the toolbar above.");
            });
        });
}

fn main() {
    let state = App {
        status: Scalar::new("Pick something from the toolbar".into()),
    };
    let tool_bar = ToolBarConfig::new(
        "Main",
        vec![
            MenuItem::new("Say hello", "hello").tooltip("Show a greeting"),
            MenuItem::separator(),
            MenuItem::new("Toggle", "toggle").checked(true),
            MenuItem::new("Quit", "quit"),
        ],
    );
    let view = Declarative::new(state, build)
        .field(STATUS, |app| &app.status, |app| &mut app.status)
        .with_tool_bar(tool_bar)
        .on_menu_action(App::handle_menu_action);
    widgetlab::runner::run_default(view);
}
