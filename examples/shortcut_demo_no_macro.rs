//! The shortcut demo written directly against `widgetlab::decl`.
//! The dialog has its own shortcut set, installed while it runs.

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};
use widgetlab::dialog::{dialog_accept, dialog_cancel};

const MESSAGE: usize = 0;
const DIALOG_MESSAGE: usize = 0;
const SHOW_DIALOG_MESSAGE: usize = 1;

#[derive(Default)]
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
        let dialog = Declarative::new(ShortcutDialog::default(), build_dialog)
            .field(
                DIALOG_MESSAGE,
                |dialog: &ShortcutDialog| &dialog.dialog_message,
                |dialog: &mut ShortcutDialog| &mut dialog.dialog_message,
            )
            .field(
                SHOW_DIALOG_MESSAGE,
                |dialog: &ShortcutDialog| &dialog.show_message,
                |dialog: &mut ShortcutDialog| &mut dialog.show_message,
            )
            .shortcut("D", "Ctrl", "#dialog_hit", ShortcutDialog::dialog_hit)
            .shortcut("Return", "Ctrl", "#accept", ShortcutDialog::accept)
            .shortcut("Escape", "", "#cancel", ShortcutDialog::cancel);

        if let Some(dialog) = widgetlab::run_dialog(dialog) {
            self.message
                .set(format!("Dialog accepted: {}", dialog.dialog_message.get()));
        }
    }
}

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Shortcuts")
        .width(400)
        .height(200)
        .with(|ui| {
            ui.vstack().spacing(10).with(|ui| {
                ui.text()
                    .expr(&[MESSAGE], |app| format!("{}", app.message.get()));
                ui.button().text("Open shortcut dialog").on_click(App::open_dialog);
                ui.vstack().spacing(2).with(|ui| {
                    ui.text().text("Shortcuts:");
                    ui.text().text("Ctrl+Q - quit");
                    ui.text().text("Ctrl+Z - toggle search");
                    ui.text().text("Ctrl+F - open find");
                    ui.text().text("Escape - cancel search");
                    ui.text()
                        .text("Dialog: Ctrl+D - hit, Ctrl+Return - accept, Escape - cancel");
                });
            });
        });
}

#[derive(Default)]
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

fn build_dialog(ui: &mut Ui<ShortcutDialog>) {
    ui.dialog().title("Shortcut dialog").width(360).with(|ui| {
        ui.vstack().spacing(8).with(|ui| {
            ui.text()
                .when(&[SHOW_DIALOG_MESSAGE], |dialog| *dialog.show_message.get())
                .expr(&[DIALOG_MESSAGE], |dialog| {
                    format!("{}", dialog.dialog_message.get())
                });
            ui.text()
                .text("Ctrl+D - hit, Ctrl+Return - accept, Escape - cancel");
            ui.hstack().spacing(4).with(|ui| {
                ui.button().text("OK").on_click(ShortcutDialog::accept);
                ui.button()
                    .text("Cancel")
                    .on_click(ShortcutDialog::cancel);
            });
        });
    });
}

fn main() {
    let state = App {
        message: Scalar::new("Press a shortcut".into()),
    };
    let view = Declarative::new(state, build)
        .field(MESSAGE, |app| &app.message, |app| &mut app.message)
        .shortcut("Q", "Ctrl", "#quit", App::quit)
        .shortcut("Z", "Ctrl", "#toggle_search", App::toggle_search)
        .shortcut("F", "Ctrl", "#open_find", App::open_find)
        .shortcut("Escape", "", "#cancel_search", App::cancel_search);

    widgetlab::runner::run_default(view);
}
