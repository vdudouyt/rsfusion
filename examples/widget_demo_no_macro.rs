//! A reusable two-row block, written as a relation-building helper.
//!
//! The XML equivalent is a compound widget:
//!
//! ```xml
//! <crate::Labeled title="First">
//!     <Text>Child A</Text>
//! </crate::Labeled>
//! ```
//!
//! A compound widget's own template is just another relation tree. Until the
//! macro exists to expand `<Labeled>` automatically, this example spells the
//! expansion out: the two instances own two fields of the controller, and the
//! helper below is the shared shape.

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};

const FIRST: usize = 0;
const SECOND: usize = 1;

struct App {
    first: Scalar<String>,
    second: Scalar<String>,
}

impl App {
    fn bump_first(&mut self) {
        let value = self.first.get().clone();
        self.first.set(format!("{value}!"));
    }

    fn bump_second(&mut self) {
        let value = self.second.get().clone();
        self.second.set(format!("{value}!"));
    }
}

/// The body of `<Labeled>`: a title derived from `field`, a Bump button, and the
/// caller's children at the end.
fn labeled(
    ui: &mut Ui<App>,
    field: usize,
    title: fn(&App) -> &Scalar<String>,
    bump: fn(&mut App),
    child: Option<&str>,
) {
    ui.vstack().spacing(4).with(|ui| {
        ui.text()
            .expr(&[field], move |app| title(app).get().clone());
        ui.button().text("Bump").on_click(bump);
        if let Some(child) = child {
            ui.text().text(child);
        }
    });
}

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Custom Widgets")
        .width(300)
        .height(200)
        .with(|ui| {
            ui.vstack().spacing(20).with(|ui| {
                labeled(
                    ui,
                    FIRST,
                    |app| &app.first,
                    App::bump_first,
                    Some("Child A"),
                );
                labeled(ui, SECOND, |app| &app.second, App::bump_second, None);
            });
        });
}

fn main() {
    let state = App {
        first: Scalar::new("First".into()),
        second: Scalar::new("Second".into()),
    };

    let view = Declarative::new(state, build)
        .field(FIRST, |app| &app.first, |app| &mut app.first)
        .field(SECOND, |app| &app.second, |app| &mut app.second);

    widgetlab::runner::run_default(view);
}
