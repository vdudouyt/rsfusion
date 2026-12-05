//! A system-tray icon with its own menu.

use widgetlab::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "tray_icon_demo.xml")]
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

fn main() {
    let mut app = App::default();
    app.status.set("Use the tray icon menu".into());
    widgetlab::runner::run_default(app);
}
