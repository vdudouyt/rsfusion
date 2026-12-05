//! A time-of-day picker backed by `QTimeEdit`.

use widgetlab::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "time_picker_demo.xml")]
struct App {
    clock: Scalar<String>,
    status: Scalar<String>,
}

impl App {
    fn changed(&mut self) {
        self.status.set(format!("Time changed to {}", self.clock.get()));
    }
}

fn main() {
    let mut app = App::default();
    app.clock.set("12:34:56".into());
    app.status.set("Change the time".into());
    widgetlab::runner::run_default(app);
}
