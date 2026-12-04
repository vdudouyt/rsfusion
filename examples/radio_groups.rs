//! Two radio groups and a combo box, each bound to one field, each with a label that
//! follows it.
//!
//! A group is a model field: every `<RadioButton>` naming the same `model=` belongs to
//! it, and `value=` says which selection that button stands for. Nothing declares the
//! grouping — picking `large` sets `size` to `"large"`, and the other two buttons
//! deselect themselves because they compare against the same field and no longer match.
//! The two groups never interact, since they are two different fields.
//!
//! The labels are plain `{{ … }}` bindings, so they show the model rather than the
//! widget: what they display is proof of what was written, not a second copy of it.

use widgetlab::core::{Scalar, View};

#[derive(Default, View)]
#[view(path = "radio_groups.xml")]
struct Chooser {
    size: Scalar<String>,
    colour: Scalar<String>,
    city: Scalar<String>,
}

fn main() {
    let mut view = Chooser::default();
    // Seeded before the window is built, so the initial selection travels the other
    // way — model to widget — and the matching button comes up already checked. A
    // combo box value has to be one of its `<Option>`s to resolve.
    view.size.set("medium".into());
    view.colour.set("red".into());
    view.city.set("Paris".into());

    let backend = widgetlab::ports::qt5::Qt5Backend::new();
    widgetlab::runner::run(view, backend);
}
