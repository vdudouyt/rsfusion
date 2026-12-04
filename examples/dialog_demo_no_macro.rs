//! The dialog example written directly against `widgetlab::decl`.
//!
//! Same two separate views as `dialog_demo.rs`, but without the XML/derive
//! frontend: the main controller and the dialog are each a `Declarative`, and
//! the dialog is opened with `run_dialog`.

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};
use widgetlab::dialog::{dialog_accept, dialog_cancel};

const GREETING: usize = 0;
const NAME: usize = 0;

#[derive(Default)]
struct App {
    greeting: Scalar<String>,
}

impl App {
    fn open(&mut self) {
        let dialog = Declarative::new(NameDialog::default(), build_dialog)
            .field(
                NAME,
                |dialog: &NameDialog| &dialog.name,
                |dialog: &mut NameDialog| &mut dialog.name,
            )
            .shortcut("Escape", "", "#cancel", NameDialog::cancel);

        if let Some(dialog) = widgetlab::run_dialog(dialog) {
            self.greeting
                .set(format!("Hello, {}!", dialog.name.get()));
        }
    }
}

fn build_app(ui: &mut Ui<App>) {
    ui.window()
        .title("Dialog Demo")
        .width(360)
        .height(160)
        .with(|ui| {
            ui.vstack().spacing(10).with(|ui| {
                ui.text()
                    .expr(&[GREETING], |app| format!("{}", app.greeting.get()));
                ui.button().text("Open dialog").on_click(App::open);
            });
        });
}

#[derive(Default)]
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

fn build_dialog(ui: &mut Ui<NameDialog>) {
    ui.dialog().title("Enter name").width(320).with(|ui| {
        ui.vstack().spacing(8).with(|ui| {
            ui.text_field().model(NAME).placeholder("Name");
            ui.hstack().spacing(4).with(|ui| {
                ui.button().text("OK").on_click(NameDialog::accept);
                ui.button().text("Cancel").on_click(NameDialog::cancel);
            });
        });
    });
}

fn main() {
    let state = App {
        greeting: Scalar::new("No name yet".into()),
    };
    let view = Declarative::new(state, build_app).field(
        GREETING,
        |app: &App| &app.greeting,
        |app: &mut App| &mut app.greeting,
    );

    widgetlab::runner::run_default(view);
}
