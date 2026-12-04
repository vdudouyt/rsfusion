//! Self-painted widgets are still ordinary relations: the only difference is
//! that the node carries a `SelfDrawn` painter instead of a native control.
//!
//! This is the relation-level spelling of `views/self_drawn_demo.xml`.

use widgetlab::canvas::{Canvas, SelfDrawn};
use widgetlab::decl::{Declarative, Ui};
use widgetlab::types::Color;

/// `size()` supplies the natural size. `width=`/`height=` on the element would
/// override it, just as they do in a template.
struct BarWidget {
    color: Color,
}

impl SelfDrawn for BarWidget {
    fn size(&self) -> (i32, i32) {
        (200, 30)
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        canvas.clear(Color::White);
        canvas.set_fill(self.color);
        canvas.fill_rect(2, 2, canvas.width() - 4, canvas.height() - 4);
        canvas.set_color(Color::Black);
        canvas.draw_rect(0, 0, canvas.width(), canvas.height());
    }
}

#[derive(Default)]
struct App {}

fn build(ui: &mut Ui<App>) {
    ui.window()
        .title("Self-Drawn Demo")
        .width(300)
        .height(200)
        .with(|ui| {
            ui.vstack().spacing(10).with(|ui| {
                ui.text().text("Self-drawn bars:");
                ui.self_drawn(BarWidget { color: Color::Red })
                    .width(200)
                    .height(30);
                ui.self_drawn(BarWidget {
                    color: Color::Green,
                })
                .width(200)
                .height(30);
                ui.self_drawn(BarWidget { color: Color::Blue })
                    .width(200)
                    .height(30);
            });
        });
}

fn main() {
    let view = Declarative::new(App::default(), build);

    widgetlab::runner::run_default(view);
}
