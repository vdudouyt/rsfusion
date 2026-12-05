//! The rich-text editor demo written directly against `widgetlab::decl`.

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};

const HTML: usize = 0;
const STATUS: usize = 1;

#[derive(Default)]
struct App {
    html: Scalar<String>,
    status: Scalar<String>,
}

impl App {
    fn changed(&mut self) {
        self.status.set(format!("{} characters", self.html.get().len()));
    }
}

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Rich text area demo")
        .width(620)
        .height(360)
        .with(|ui| {
            ui.vstack().spacing(6).with(|ui| {
                ui.text().expr(&[STATUS], |app| app.status.get().clone());
                ui.rich_text_area()
                    .model(HTML)
                    .placeholder("Write some rich text…")
                    .on_change(App::changed);
            });
        });
}

fn main() {
    let state = App {
        html: Scalar::new("<h2>Hello</h2><p>This is <b>rich</b> text.</p>".into()),
        status: Scalar::new("Edit the text".into()),
    };
    let view = Declarative::new(state, build)
        .field(HTML, |app| &app.html, |app| &mut app.html)
        .field(STATUS, |app| &app.status, |app| &mut app.status);
    widgetlab::runner::run_default(view);
}
