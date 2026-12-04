//! XUL-style tabs built directly from the declarative API.

use widgetlab::core::Scalar;
use widgetlab::decl::{Declarative, Ui};

const ACTIVE: usize = 0;

struct App {
    active: Scalar<usize>,
}

impl App {
    fn general(&mut self) {
        self.active.set(0);
    }

    fn advanced(&mut self) {
        self.active.set(1);
    }
}

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Tabs Demo")
        .width(380)
        .height(280)
        .with(|ui| {
            ui.vstack().spacing(10).with(|ui| {
                ui.text().text("Settings");
                ui.hstack().spacing(6).with(|ui| {
                    ui.button().text("General").on_click(App::general);
                    ui.button().text("Advanced").on_click(App::advanced);
                });
                ui.tab_box().with(|ui| {
                    ui.tab_bar().model(ACTIVE).tab("General").tab("Advanced");
                    ui.tab_panels()
                        .selected_index_expr(&[ACTIVE], |app| *app.active.get() as i64)
                        .with(|ui| {
                            ui.tab_panel().with(|ui| {
                                ui.vstack().spacing(6).with(|ui| {
                                    ui.text().text("General settings");
                                });
                            });
                            ui.tab_panel().with(|ui| {
                                ui.vstack().spacing(6).with(|ui| {
                                    ui.text().text("Advanced settings");
                                });
                            });
                        });
                });
            });
        });
}

fn main() {
    let state = App {
        // Start on the second page so the example also exercises the initial
        // model -> TabBar/TabPanels push.
        active: Scalar::new(1),
    };
    let view =
        Declarative::new(state, build).field(ACTIVE, |app| &app.active, |app| &mut app.active);
    widgetlab::runner::run_default(view);
}
