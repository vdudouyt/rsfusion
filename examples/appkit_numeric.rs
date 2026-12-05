//! Slider, progress bar and scroll bar together on the AppKit backend.

use widgetlab::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "appkit_numeric.xml")]
struct NumericWidgets {
    slider_value: Scalar<i64>,
    progress: Scalar<i64>,
    scroll_value: Scalar<i64>,
}

fn main() {
    let mut view = NumericWidgets::default();
    view.slider_value.set(0);
    view.progress.set(40);
    view.scroll_value.set(40);
    widgetlab::runner::run_default(view);
}
