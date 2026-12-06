//! A resizable two-pane splitter.

use rsfusion::core::View;

#[derive(Default, View)]
#[view(path = "splitter_demo.xml")]
struct App {}

fn main() {
    rsfusion::runner::run_default(App::default());
}
