//! Two radio groups and a combo box, each bound to one field, each with a label
//! that follows it.
//!
//! A group is a model field: every radio naming the same `model=` belongs to it,
//! and `value=` says which alternative that button stands for. Nothing declares
//! the grouping — picking `large` writes `"large"` into `size`, and the other two
//! buttons re-derive their checked state from the same field.
//!
//! This is the relation-level spelling of `views/radio_groups.xml`.

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};

const SIZE: usize = 0;
const COLOUR: usize = 1;
const CITY: usize = 2;

#[derive(Default)]
struct Chooser {
    size: Scalar<String>,
    colour: Scalar<String>,
    city: Scalar<String>,
}

fn build(ui: &mut Ui<Chooser>) {
    ui.window().title("Radio groups").width(300).with(|ui| {
        ui.vstack().spacing(10).with(|ui| {
            ui.vstack().spacing(2).with(|ui| {
                ui.text().text("Size");
                ui.radio_button().text("Small").model(SIZE).value("small");
                ui.radio_button().text("Medium").model(SIZE).value("medium");
                ui.radio_button().text("Large").model(SIZE).value("large");
                ui.text().expr(&[SIZE], |chooser| {
                    format!("Selected: {}", chooser.size.get())
                });
            });

            ui.vstack().spacing(2).with(|ui| {
                ui.text().text("Colour");
                ui.radio_button().text("Red").model(COLOUR).value("red");
                ui.radio_button().text("Green").model(COLOUR).value("green");
                ui.radio_button().text("Blue").model(COLOUR).value("blue");
                ui.text().expr(&[COLOUR], |chooser| {
                    format!("Selected: {}", chooser.colour.get())
                });
            });

            ui.vstack().spacing(2).with(|ui| {
                ui.text().text("City");
                ui.combo_box()
                    .model(CITY)
                    .option("London")
                    .option("Paris")
                    .option("Tokyo");
                ui.text().expr(&[CITY], |chooser| {
                    format!("Selected: {}", chooser.city.get())
                });
            });
        });
    });
}

fn main() {
    let mut state = Chooser::default();
    // Seeded before the window is built, so the initial selection travels the
    // other way — model to widget — and the matching controls come up selected.
    state.size.set("medium".into());
    state.colour.set("red".into());
    state.city.set("Paris".into());

    let view = Declarative::new(state, build)
        .field(SIZE, |chooser| &chooser.size, |chooser| &mut chooser.size)
        .field(
            COLOUR,
            |chooser| &chooser.colour,
            |chooser| &mut chooser.colour,
        )
        .field(CITY, |chooser| &chooser.city, |chooser| &mut chooser.city);

    widgetlab::runner::run_default(view);
}
