//! Per-item `onpressed="#method"` handlers dispatch without a `handle_menu_action`.

use rsfusion::core::{Scalar, View};
use rsfusion::runner::IntoView;

#[derive(Default, View)]
#[view(path = "menu_action_demo.xml")]
struct App {
    status: Scalar<String>,
}

impl App {
    fn open(&mut self) {
        self.status.set("opened".into());
    }

    fn save(&mut self) {
        self.status.set("saved".into());
    }
}

#[test]
fn action_method_routes_to_the_named_handler() {
    let mut view = IntoView::into_view(App::default());

    // onpressed="#open" uses the method name as the native action key.
    view.handle_menu_action("open");
    assert_eq!(view.state().status.get().as_str(), "opened");

    view.handle_menu_action("save");
    assert_eq!(view.state().status.get().as_str(), "saved");
}
