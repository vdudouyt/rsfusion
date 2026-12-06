//! The splitter demo written directly against `rsfusion::decl`.

use rsfusion::decl::{Declarative, Ui};

#[derive(Default)]
struct App {}

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Splitter demo")
        .width(600)
        .height(300)
        .with(|ui| {
            ui.splitter().horizontal(true).with(|ui| {
                ui.text().text("Left pane — drag the handle");
                ui.text().text("Right pane");
            });
        });
}

fn main() {
    rsfusion::runner::run_default(Declarative::new(App::default(), build));
}
