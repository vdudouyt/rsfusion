//! An `<Image>` showing an icon embedded by the view macro.

use widgetlab::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "icons_demo.xml")]
struct Icons {
    picture: Scalar<String>,
}

fn main() {
    let mut view = Icons::default();
    view.picture.set("icons/dot.png".into());
    widgetlab::runner::run_default(view);
}
