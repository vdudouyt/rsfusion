//! An `<Image>` showing an icon embedded by the view macro.

use rsfusion::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "icons_demo.xml")]
struct Icons {
    picture: Scalar<String>,
}

fn main() {
    let mut view = Icons::default();
    view.picture.set("icons/dot.png".into());
    rsfusion::runner::run_default(view);
}
