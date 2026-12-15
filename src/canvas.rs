use crate::input::KeyEvent;
use crate::ports::try_with_services;
use crate::types::Color;

/// A font selection for canvas text. An empty family or zero size means the
/// backend's default UI font, preserving the historical canvas behaviour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontSpec {
    /// Font family name, or an empty string for the backend default. The
    /// generic family `"monospace"` is resolved to the platform's fixed-pitch
    /// UI font.
    pub family: String,
    /// Font size in pixels, or 0 for the backend default.
    pub size: i32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

impl Default for FontSpec {
    fn default() -> Self {
        Self {
            family: String::new(),
            size: 0,
            bold: false,
            italic: false,
            underline: false,
        }
    }
}

/// Vertical metrics of the current font, in canvas units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FontMetrics {
    pub height: i32,
    pub ascent: i32,
    pub descent: i32,
}

impl FontMetrics {
    /// Fallback metrics used without an active backend (headless tests) or for
    /// constant font selection. Keeps layout deterministic.
    pub fn fallback(font: &FontSpec) -> Self {
        let px = if font.size > 0 { font.size } else { 12 };
        let height = ((px * 17 + 7) / 14).max(1);
        let ascent = ((px * 13 + 7) / 14).clamp(1, height);
        Self {
            height,
            ascent,
            descent: (height - ascent).max(0),
        }
    }
}

pub struct Canvas {
    pub width: i32,
    pub height: i32,
    pub commands: Vec<DrawCommand>,
    /// Current font state, used by `measure_text`/`font_metrics` so callers can
    /// query real backend metrics for the font they are about to draw with.
    font: FontSpec,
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
    SetFont(FontSpec),
    /// Draw text at `(x, y)` where `y` is the text baseline.
    Text { x: i32, y: i32, text: String },
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> Self {
        Self {
            width,
            height,
            commands: Vec::new(),
            font: FontSpec::default(),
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

    /// Select the font used by subsequent `draw_text` calls and by
    /// `measure_text` / `font_metrics`.
    pub fn set_font(&mut self, family: &str, size: i32, bold: bool, italic: bool, underline: bool) {
        let font = FontSpec {
            family: family.to_string(),
            size,
            bold,
            italic,
            underline,
        };
        self.font = font.clone();
        self.commands.push(DrawCommand::SetFont(font));
    }

    pub fn draw_text(&mut self, x: i32, y: i32, text: &str) {
        self.commands.push(DrawCommand::Text {
            x,
            y,
            text: text.to_string(),
        });
    }

    /// Width and height of `text` in the current font, as reported by the
    /// active backend (or a deterministic estimate when there is no backend,
    /// such as in headless unit tests).
    pub fn measure_text(&self, text: &str) -> (i32, i32) {
        if let Some(size) = try_with_services(|services| services.measure_text(&self.font, text)) {
            return size;
        }
        let metrics = FontMetrics::fallback(&self.font);
        let char_w = if self.font.family.eq_ignore_ascii_case("monospace") {
            (self.font.size.max(12) * 8 / 14).max(1)
        } else {
            (self.font.size.max(12) * 7 / 12).max(1)
        };
        (
            text.chars().count() as i32 * char_w,
            metrics.height,
        )
    }

    /// Vertical metrics of the current font. Use `height` as the line box
    /// height and `ascent` to convert a line top to the baseline passed to
    /// `draw_text`.
    pub fn font_metrics(&self) -> FontMetrics {
        if let Some(metrics) =
            try_with_services(|services| services.font_metrics(&self.font))
        {
            return metrics;
        }
        FontMetrics::fallback(&self.font)
    }
}

/// A widget that paints itself. Declared with `#[derive(Widget)] #[widget(draw)]`,
/// which builds the instance from the template's attributes and mounts it — so
/// this trait carries only the painting behaviour, no construction.
pub trait SelfDrawn: 'static {
    fn size(&self) -> (i32, i32);
    fn draw(&mut self, canvas: &mut Canvas);
    /// A key press from the native event system. Return `true` when the event
    /// was handled; the current ports treat every delivered event as consumed
    /// by its focused self-drawn surface.
    fn on_key(&mut self, _event: &KeyEvent) -> bool {
        false
    }
    /// Committed text (from an input method or a composed key). Return `true`
    /// when the event was handled.
    fn on_text(&mut self, _text: &str) -> bool {
        false
    }
    /// In-progress IME preedit text. An empty string clears it.
    fn on_preedit(&mut self, _text: &str, _cursor: Option<usize>) -> bool {
        false
    }
    fn on_focus(&mut self, _focused: bool) {}
    fn on_mouse_down(&mut self, _x: i32, _y: i32) {}
    fn on_mouse_up(&mut self, _x: i32, _y: i32) {}
    fn on_mouse_move(&mut self, _x: i32, _y: i32) {}
    fn on_mouse_enter(&mut self) {}
    fn on_mouse_leave(&mut self) {}
    fn on_mouse_wheel(&mut self, _x: i32, _y: i32, _dx: i32, _dy: i32) {}
}

pub trait SelfDrawnInstance {
    fn size(&self) -> (i32, i32);
    fn draw(&mut self, canvas: &mut Canvas);
    fn on_key(&mut self, event: &KeyEvent) -> bool;
    fn on_text(&mut self, text: &str) -> bool;
    fn on_preedit(&mut self, text: &str, cursor: Option<usize>) -> bool;
    fn on_focus(&mut self, focused: bool);
    fn on_mouse_down(&mut self, x: i32, y: i32);
    fn on_mouse_up(&mut self, x: i32, y: i32);
    fn on_mouse_move(&mut self, x: i32, y: i32);
    fn on_mouse_enter(&mut self);
    fn on_mouse_leave(&mut self);
    fn on_mouse_wheel(&mut self, x: i32, y: i32, dx: i32, dy: i32);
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
    fn on_key(&mut self, event: &KeyEvent) -> bool {
        self.0.on_key(event)
    }
    fn on_text(&mut self, text: &str) -> bool {
        self.0.on_text(text)
    }
    fn on_preedit(&mut self, text: &str, cursor: Option<usize>) -> bool {
        self.0.on_preedit(text, cursor)
    }
    fn on_focus(&mut self, focused: bool) {
        self.0.on_focus(focused);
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
    fn on_mouse_wheel(&mut self, x: i32, y: i32, dx: i32, dy: i32) {
        self.0.on_mouse_wheel(x, y, dx, dy);
    }
}

pub fn mount_self_drawn<W: SelfDrawn>(widget: W) -> Box<dyn SelfDrawnInstance> {
    Box::new(SelfDrawnCell(widget))
}
