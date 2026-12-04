//! `ng-repeat` without a template: a repeat relation owns a container and
//! rebuilds its children whenever the collection behind it changes.
//!
//! This is the relation-level spelling of a list template such as:
//!
//! ```xml
//! <VStack>
//!     <Text ng-repeat="item in items">{{ item }}</Text>
//! </VStack>
//! ```

use widgetlab::core::{Collection, Scalar};
use widgetlab::decl::{Declarative, Ui};

const DRAFT: usize = 0;
const ITEMS: usize = 1;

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

fn build(ui: &mut Ui<App>) {
    ui.window().title("Repeat").width(320).with(|ui| {
        ui.vstack().spacing(8).with(|ui| {
            ui.hstack().spacing(4).with(|ui| {
                ui.text_field().model(DRAFT).placeholder("New item");
                ui.button().text("Add").on_click(App::add);
            });
            ui.repeat(
                ITEMS,
                |app| app.items.get().to_vec(),
                |ui, item| {
                    ui.text().text(item.clone());
                },
            );
        });
    });
}

fn main() {
    let state = App {
        draft: Scalar::new(String::new()),
        items: Collection::new(vec!["first".into(), "second".into()]),
    };

    let view = Declarative::new(state, build)
        .field(DRAFT, |app| &app.draft, |app| &mut app.draft)
        .field(ITEMS, |app| &app.items, |app| &mut app.items);

    widgetlab::runner::run_default(view);
}
