//! Keyboard shortcuts declared in the view file and dispatched back to the
//! controller. The dialog has its own shortcut set, installed while it runs.

use widgetlab::core::{Scalar, View};
use widgetlab::dialog::{dialog_accept, dialog_cancel};

#[derive(Default, View)]
#[view(path = "shortcut_demo.xml")]
struct App {
    message: Scalar<String>,
}

impl App {
    fn quit(&mut self) {
        self.message.set("quit".into());
    }

    fn toggle_search(&mut self) {
        self.message.set("toggle_search".into());
    }

    fn open_find(&mut self) {
        self.message.set("open_find".into());
    }

    fn cancel_search(&mut self) {
        self.message.set("cancel_search".into());
    }

    fn open_dialog(&mut self) {
        if let Some(dialog) = widgetlab::run_dialog(ShortcutDialog::default()) {
            self.message
                .set(format!("Dialog accepted: {}", dialog.dialog_message.get()));
        }
    }
}

#[derive(Default, View)]
#[view(path = "shortcut_dialog.xml")]
struct ShortcutDialog {
    dialog_message: Scalar<String>,
    show_message: Scalar<bool>,
}

impl ShortcutDialog {
    fn dialog_hit(&mut self) {
        self.dialog_message.set("Ctrl+D pressed in dialog".into());
        self.show_message.set(true);
    }

    fn accept(&mut self) {
        dialog_accept();
    }

    fn cancel(&mut self) {
        dialog_cancel();
    }
}

fn main() {
    let mut app = App::default();
    app.message.set("Press a shortcut".into());
    widgetlab::runner::run_default(app);
}
