//! A rich-text editor backed by `QTextEdit`.

use widgetlab::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "rich_text_area_demo.xml")]
struct App {
    html: Scalar<String>,
    status: Scalar<String>,
}

impl App {
    fn changed(&mut self) {
        self.status.set(format!("{} characters", self.html.get().len()));
    }
}

fn main() {
    let mut app = App::default();
    app.html
        .set("<h2>Hello</h2><p>This is <b>rich</b> text.</p>".into());
    app.status.set("Edit the text".into());
    widgetlab::runner::run_default(app);
}
