//! A floating-point spin box with a decimal precision.

use widgetlab::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "double_spin_box_demo.xml")]
struct App {
    ratio: Scalar<f64>,
    status: Scalar<String>,
}

impl App {
    fn changed(&mut self) {
        self.status.set(format!("Ratio is now {}", self.ratio.get()));
    }
}

fn main() {
    let mut app = App::default();
    app.ratio.set(1.25);
    app.status.set("Adjust the ratio".into());
    widgetlab::runner::run_default(app);
}
