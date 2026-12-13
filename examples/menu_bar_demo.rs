//! A native menu bar whose actions reach the controller.

use rsfusion::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "menu_bar_demo.xml")]
struct App {
    status: Scalar<String>,
}

impl App {
    fn say_hello(&mut self) {
        self.status.set("Hello from the menu bar!".into());
    }

    fn quit(&mut self) {
        rsfusion::runner::request_quit();
    }

    fn about(&mut self) {
        self.status.set("Menu bar demo".into());
    }
}

fn main() {
    let mut app = App::default();
    app.status.set("Pick something from the menu".into());
    rsfusion::runner::run(app);
}
