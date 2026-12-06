use rsfusion::core::{Scalar, View};
use rsfusion::msgbox_info;

#[derive(Default, View)]
#[view(path = "greeter.xml")]
struct GreeterView {
    name: Scalar<String>,
}

impl GreeterView {
    fn greet(&mut self) {
        msgbox_info!("Hello, {}!", self.name.get());
    }

    fn clear(&mut self) {
        self.name.set(String::new());
    }
}

fn main() {
    let view = GreeterView::default();
    rsfusion::runner::run(view);
}
