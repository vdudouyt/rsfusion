//! A resizable two-pane splitter.

use widgetlab::core::View;

#[derive(Default, View)]
#[view(path = "splitter_demo.xml")]
struct App {}

fn main() {
    widgetlab::runner::run_default(App::default());
}
