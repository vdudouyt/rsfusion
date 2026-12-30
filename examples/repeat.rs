//! The XML `rs-repeat="item in items"` directive.
//!
//! The element under `repeat` is mounted once per item in a `Collection` or
//! `Scalar<Vec<_>>`; adding to the collection destroys the old children and
//! mounts the template again. The relation-level spelling of the same view is
//! in `examples/repeat_no_macro.rs`.

use rsfusion::core::{Collection, Scalar, View};

#[derive(Default, View)]
#[view(path = "repeat.xml")]
struct App {
    draft: Scalar<String>,
    items: Collection<String>,
}

impl App {
    fn add(&mut self) {
        let draft = self.draft.get().trim().to_string();
        if draft.is_empty() {
            return;
        }
        self.items.push(draft);
        self.draft.set(String::new());
    }
}

fn main() {
    let state = App {
        draft: Scalar::new(String::new()),
        items: Collection::new(vec!["first".into(), "second".into()]),
    };

    rsfusion::runner::run(state);
}
