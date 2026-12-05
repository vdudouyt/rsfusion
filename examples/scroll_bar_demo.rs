//! A standalone horizontal scroll bar bound to a model value.

use widgetlab::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "scroll_bar_demo.xml")]
struct App {
    position: Scalar<i64>,
    status: Scalar<String>,
}

impl App {
    fn changed(&mut self) {
        self.status.set(format!("Scrolled to {}", self.position.get()));
    }
}

fn main() {
    let mut app = App::default();
    app.position.set(40);
    app.status.set("Drag the scroll bar".into());
    widgetlab::runner::run_default(app);
}
