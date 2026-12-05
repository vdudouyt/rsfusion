//! The tray icon demo written directly against `widgetlab::decl`.

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};
use widgetlab::menu::MenuItem;
use widgetlab::TrayIconConfig;

const STATUS: usize = 0;

#[derive(Default)]
struct App {
    status: Scalar<String>,
}

impl App {
    fn handle_menu_action(&mut self, action: &str) {
        match action {
            "quit" => widgetlab::runner::request_quit(),
            "hello" => self.status.set("Hello from the tray!".into()),
            other => self.status.set(format!("Unknown action: {other}")),
        }
    }
}

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Tray icon demo")
        .width(520)
        .height(220)
        .with(|ui| {
            ui.vstack().spacing(8).with(|ui| {
                ui.text().expr(&[STATUS], |app| app.status.get().clone());
                ui.text()
                    .text("Look for the tray icon, if the desktop provides one.");
            });
        });
}

fn main() {
    let state = App {
        status: Scalar::new("Use the tray icon menu".into()),
    };
    let tray = TrayIconConfig::new(
        "",
        "WidgetLab tray demo",
        vec![
            MenuItem::new("Say hello", "hello"),
            MenuItem::separator(),
            MenuItem::new("Quit", "quit"),
        ],
    );
    let view = Declarative::new(state, build)
        .field(STATUS, |app| &app.status, |app| &mut app.status)
        .with_tray_icon(tray)
        .on_menu_action(App::handle_menu_action);
    widgetlab::runner::run_default(view);
}
