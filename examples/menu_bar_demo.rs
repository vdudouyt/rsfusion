//! A native menu bar whose actions reach the controller.

use widgetlab::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "menu_bar_demo.xml")]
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

fn main() {
    let mut app = App::default();
    app.status.set("Pick something from the menu".into());
    widgetlab::runner::run_default(app);
}
