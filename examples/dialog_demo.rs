//! A dialog lives in its own view file and is opened with `run_dialog`.
//!
//! `NameDialog` is a separate `#[view]` type rooted at `<Dialog>`. The main
//! controller calls `run_dialog` from its `#open` callback; when the dialog is
//! accepted, the returned controller carries the typed-in name.

use rsfusion::core::{Scalar, View};
use rsfusion::dialog::{dialog_accept, dialog_cancel};

#[derive(Default, View)]
#[view(path = "dialog_demo.xml")]
struct App {
    greeting: Scalar<String>,
}

impl App {
    fn open(&mut self) {
        if let Some(dialog) = rsfusion::run_dialog(NameDialog::default()) {
            self.greeting
                .set(format!("Hello, {}!", dialog.name.get()));
        }
    }
}

#[derive(Default, View)]
#[view(path = "dialog_name.xml")]
struct NameDialog {
    name: Scalar<String>,
}

impl NameDialog {
    fn accept(&mut self) {
        dialog_accept();
    }

    fn cancel(&mut self) {
        dialog_cancel();
    }
}

fn main() {
    let mut app = App::default();
    app.greeting.set("No name yet".into());
    rsfusion::runner::run_default(app);
}
