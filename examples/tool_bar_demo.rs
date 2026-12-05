//! A native toolbar whose actions reach the controller.

use widgetlab::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "tool_bar_demo.xml")]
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

fn main() {
    let mut app = App::default();
    app.status.set("Pick something from the toolbar".into());
    widgetlab::runner::run_default(app);
}
