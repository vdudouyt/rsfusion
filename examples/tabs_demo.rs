use widgetlab::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "tabs_demo.xml")]
struct App {
    active: Scalar<usize>,
    name: Scalar<String>,
    debug: Scalar<bool>,
}

fn main() {
    widgetlab::runner::run_default(App::default());
}
