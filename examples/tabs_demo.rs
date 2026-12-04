use widgetlab::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "tabs_demo.xml")]
struct App {
    active: Scalar<usize>,
    name: Scalar<String>,
    debug: Scalar<bool>,
}

impl App {
    fn general(&mut self) {
        self.active.set(0);
    }

    fn advanced(&mut self) {
        self.active.set(1);
    }
}

fn main() {
    widgetlab::runner::run_default(App::default());
}
