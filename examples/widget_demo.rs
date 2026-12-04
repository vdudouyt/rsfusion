use widgetlab::core::{Children, Scalar, View, Widget};

/// A compound widget: its `#[prop]` fields are the attributes `<crate::Labeled …>`
/// accepts, and `#[children]` is where the caller's children land.
#[derive(Default, Widget)]
#[widget(path = "labeled.xml")]
struct Labeled {
    #[prop] title: Scalar<String>,
    #[children] children: Children,
}

impl Labeled {
    fn bump(&mut self) {
        let v = self.title.get().clone();
        self.title.set(format!("{v}!"));
    }
}

#[derive(Default, View)]
#[view(path = "widget_main.xml")]
struct App {}

fn main() {
    let view = App {};
    let backend = widgetlab::ports::qt5::Qt5Backend::new();
    widgetlab::runner::run(view, backend);
}
