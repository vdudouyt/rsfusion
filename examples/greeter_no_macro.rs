//! A one-field form, showing both halves of `model=`.
//!
//! `Greet` reads the field; `Clear` writes it. The write reaches the text field
//! through the normal model sync pass, not through any widget-specific code.

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};
use widgetlab::msgbox_info;

const NAME: usize = 0;

#[derive(Default)]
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

    fn clear(&mut self) {
        self.name.set(String::new());
    }
}

fn build(ui: &mut Ui<GreeterView>) {
    ui.window().with(|ui| {
        ui.vstack().with(|ui| {
            ui.hstack().with(|ui| {
                ui.text_field().model(NAME).placeholder("Enter name");
                ui.button().text("Greet").on_click(GreeterView::greet);
                ui.button().text("Clear").on_click(GreeterView::clear);
            });
        });
    });
}

fn main() {
    let view = Declarative::new(GreeterView::default(), build).field(
        NAME,
        |view| &view.name,
        |view| &mut view.name,
    );

    widgetlab::runner::run_default(view);
}
