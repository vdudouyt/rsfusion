use widgetlab::core::{Scalar, View};
use widgetlab::msgbox_info;

#[derive(Default, View)]
#[view(path = "greeter.xml")]
struct GreeterView {
    name: Scalar<String>,
}

impl GreeterView {
    fn greet(&mut self) {
        let name = self.name.get().clone();
        if name.is_empty() {
            msgbox_info!("Hello, stranger!");
        } else {
            msgbox_info!("Hello, {}!", name);
        }
    }

    /// The other half of `model=`: writing the field from program code puts the new
    /// value in the text box. `greet` only *reads* `name`, so this is what makes the
    /// binding visibly two-way.
    fn clear(&mut self) {
        self.name.set(String::new());
    }
}

fn main() {
    let view = GreeterView::default();
    let backend = widgetlab::ports::qt5::Qt5Backend::new();
    widgetlab::runner::run(view, backend);
}
