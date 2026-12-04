use crate::types::Color;

pub struct Canvas {
    pub width: i32,
    pub height: i32,
    pub commands: Vec<DrawCommand>,
}

#[derive(Clone, Debug)]
pub enum DrawCommand {
    Clear(Color),
    SetColor(Color),
    SetFill(Color),
    SetStrokeWidth(i32),
    Line { x1: i32, y1: i32, x2: i32, y2: i32 },
    Rect { x: i32, y: i32, w: i32, h: i32, fill: bool },
    Ellipse { x: i32, y: i32, w: i32, h: i32, fill: bool },
    Text { x: i32, y: i32, text: String },
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> Self {
        Self {
            width,
            height,
            commands: Vec::new(),
        }
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    pub fn clear(&mut self, color: Color) {
        self.commands.push(DrawCommand::Clear(color));
    }

    pub fn set_color(&mut self, color: Color) {
        self.commands.push(DrawCommand::SetColor(color));
    }

    pub fn set_fill(&mut self, color: Color) {
        self.commands.push(DrawCommand::SetFill(color));
    }

    pub fn set_stroke_width(&mut self, w: i32) {
        self.commands.push(DrawCommand::SetStrokeWidth(w));
    }

    pub fn draw_line(&mut self, x1: i32, y1: i32, x2: i32, y2: i32) {
        self.commands.push(DrawCommand::Line { x1, y1, x2, y2 });
    }

    pub fn draw_rect(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.commands.push(DrawCommand::Rect { x, y, w, h, fill: false });
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.commands.push(DrawCommand::Rect { x, y, w, h, fill: true });
    }

    pub fn draw_ellipse(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.commands.push(DrawCommand::Ellipse { x, y, w, h, fill: false });
    }

    pub fn fill_ellipse(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.commands.push(DrawCommand::Ellipse { x, y, w, h, fill: true });
    }

    pub fn draw_text(&mut self, x: i32, y: i32, text: &str) {
        self.commands.push(DrawCommand::Text {
            x,
            y,
            text: text.to_string(),
        });
    }

    pub fn measure_text(&self, text: &str) -> (i32, i32) {
        (text.len() as i32 * 7, 16)
    }
}

/// A widget that paints itself. Declared with `#[derive(Widget)] #[widget(draw)]`,
/// which builds the instance from the template's attributes and mounts it — so
/// this trait carries only the painting behaviour, no construction.
pub trait SelfDrawn: 'static {
    fn size(&self) -> (i32, i32);
    fn draw(&mut self, canvas: &mut Canvas);
    fn on_mouse_down(&mut self, _x: i32, _y: i32) {}
    fn on_mouse_up(&mut self, _x: i32, _y: i32) {}
    fn on_mouse_move(&mut self, _x: i32, _y: i32) {}
    fn on_mouse_enter(&mut self) {}
    fn on_mouse_leave(&mut self) {}
}

pub trait SelfDrawnInstance {
    fn size(&self) -> (i32, i32);
    fn draw(&mut self, canvas: &mut Canvas);
    fn on_mouse_down(&mut self, x: i32, y: i32);
    fn on_mouse_up(&mut self, x: i32, y: i32);
    fn on_mouse_move(&mut self, x: i32, y: i32);
    fn on_mouse_enter(&mut self);
    fn on_mouse_leave(&mut self);
    fn dirty_fields(&self) -> Vec<usize> {
        Vec::new()
    }
    fn clear_dirty(&mut self) {}
}

struct SelfDrawnCell<W: SelfDrawn>(W);

impl<W: SelfDrawn> SelfDrawnInstance for SelfDrawnCell<W> {
    fn size(&self) -> (i32, i32) {
        self.0.size()
    }
    fn draw(&mut self, canvas: &mut Canvas) {
        self.0.draw(canvas);
    }
    fn on_mouse_down(&mut self, x: i32, y: i32) {
        self.0.on_mouse_down(x, y);
    }
    fn on_mouse_up(&mut self, x: i32, y: i32) {
        self.0.on_mouse_up(x, y);
    }
    fn on_mouse_move(&mut self, x: i32, y: i32) {
        self.0.on_mouse_move(x, y);
    }
    fn on_mouse_enter(&mut self) {
        self.0.on_mouse_enter();
    }
    fn on_mouse_leave(&mut self) {
        self.0.on_mouse_leave();
    }
}

pub fn mount_self_drawn<W: SelfDrawn>(widget: W) -> Box<dyn SelfDrawnInstance> {
    Box::new(SelfDrawnCell(widget))
}
