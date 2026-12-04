use widgetlab::canvas::{Canvas, SelfDrawn};
use widgetlab::core::{View, Widget};
use widgetlab::types::Color;

/// A self-drawn widget: `#[prop] color` is converted straight to a `Color` by
/// `FromAttr`, so there is no string field to re-parse by hand. `width=`/`height=`
/// are layout attributes like anywhere else and set the node's fixed size, which is
/// what the canvas is sized to.
#[derive(Default, Widget)]
#[widget(draw)]
struct BarWidget {
    #[prop] color: Color,
}

impl SelfDrawn for BarWidget {
    fn size(&self) -> (i32, i32) {
        (200, 30)
    }

    fn draw(&mut self, c: &mut Canvas) {
        c.clear(Color::White);
        c.set_fill(self.color);
        c.fill_rect(2, 2, c.width() - 4, c.height() - 4);
        c.set_color(Color::Black);
        c.draw_rect(0, 0, c.width(), c.height());
    }
}

#[derive(Default, View)]
#[view(path = "self_drawn_demo.xml")]
struct App {}

fn main() {
    let view = App {};
    let backend = widgetlab::ports::qt5::Qt5Backend::new();
    widgetlab::runner::run(view, backend);
}
