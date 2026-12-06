use rsfusion::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "tabs_demo.xml")]
struct App {
    active: Scalar<usize>,
    name: Scalar<String>,
    debug: Scalar<bool>,
}

fn main() {
    rsfusion::runner::run_default(App::default());
}
