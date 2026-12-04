//! `if=` as a relation: a node stays mounted and the runtime toggles its
//! `Visible` state when one of its dependencies changes.
//!
//! The XML equivalent is `views/conditional.xml`.

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};

const SHOW: usize = 0;
const VISIBLE_LABEL: usize = 1;

#[derive(Default)]
struct App {
    show: Scalar<bool>,
    visible_label: Scalar<String>,
}

impl App {
    fn toggle(&mut self) {
        let visible = !*self.show.get();
        self.show.set(visible);
        self.visible_label
            .set(if visible { "yes".into() } else { "no".into() });
        eprintln!(
            "toggle: show={} label={}",
            visible,
            if visible { "yes" } else { "no" }
        );
    }
}

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Conditional Test")
        .width(300)
        .height(200)
        .with(|ui| {
            ui.vstack().spacing(10).with(|ui| {
                ui.button().text("Toggle").on_click(App::toggle);
                ui.text().expr(&[VISIBLE_LABEL], |app| {
                    format!("Visible: {}", app.visible_label.get())
                });
                ui.text()
                    .text("I am conditional!")
                    .when(&[SHOW], |app| *app.show.get());
            });
        });
}

fn main() {
    let state = App {
        show: Scalar::new(true),
        visible_label: Scalar::new("yes".into()),
    };

    let view = Declarative::new(state, build)
        .field(SHOW, |app| &app.show, |app| &mut app.show)
        .field(
            VISIBLE_LABEL,
            |app| &app.visible_label,
            |app| &mut app.visible_label,
        );

    widgetlab::runner::run_default(view);
}
