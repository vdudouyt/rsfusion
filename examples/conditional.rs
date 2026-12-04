use widgetlab::core::{Scalar, View};

#[derive(View)]
#[view(path = "conditional.xml")]
struct App {
    show: Scalar<bool>,
    visible_label: Scalar<String>,
}

impl App {
    fn toggle(&mut self) {
        let v = *self.show.get();
        self.show.set(!v);
        self.visible_label.set(if !v { "yes".into() } else { "no".into() });
        eprintln!("toggle: show={} label={}", !v, if !v { "yes" } else { "no" });
    }
}

fn main() {
    let app = App {
        show: Scalar::new(true),
        visible_label: Scalar::new("yes".into()),
    };
    let backend = widgetlab::ports::qt5::Qt5Backend::new();
    widgetlab::runner::run(app, backend);
}
