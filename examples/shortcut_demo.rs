//! Keyboard shortcuts declared in the view file and dispatched back to the
//! controller.

use widgetlab::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "shortcut_demo.xml")]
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

fn main() {
    let mut app = App::default();
    app.message.set("Press a shortcut".into());
    widgetlab::runner::run_default(app);
}
