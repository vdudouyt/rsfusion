use crate::input::KeyEvent;
use crate::theme::Theme;
use crate::types::Color;
use std::cell::Cell;
use std::sync::Arc;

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

/// Backend-free text measurement callbacks: `(measure_text, font_metrics)`.
/// The runner installs these for the active native backend so `Canvas` never
/// re-enters the mutably borrowed backend while a widget is drawing.
pub type TextMetricsResolver = (
    fn(&FontSpec, &str) -> (i32, i32),
    fn(&FontSpec) -> FontMetrics,
);

thread_local! {
    static TEXT_METRICS_RESOLVER: Cell<Option<TextMetricsResolver>> = const { Cell::new(None) };
}

pub(crate) fn install_text_metrics_resolver(resolver: Option<TextMetricsResolver>) {
    TEXT_METRICS_RESOLVER.with(|cell| cell.set(resolver));
}

pub(crate) fn clear_text_metrics_resolver() {
    TEXT_METRICS_RESOLVER.with(|cell| cell.set(None));
}

pub struct Canvas {
    pub width: i32,
    pub height: i32,
    pub commands: Vec<DrawCommand>,
    /// Current font state, used by `measure_text`/`font_metrics` so callers can
    /// query real backend metrics for the font they are about to draw with.
    font: FontSpec,
    /// Shared snapshot of the active theme used to resolve `Color::Inherit`.
    theme: Arc<Theme>,
    /// Effective clip rectangles, already intersected with their parents.
    clip_stack: Vec<ClipRect>,
}

/// A clipped rectangle in canvas coordinates. Width/height are never negative.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ClipRect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

/// A decoded, tightly packed RGBA8 image (non-premultiplied, top row first).
///
/// Cloning is cheap: the pixel buffer is shared through an `Arc`. Decoding
/// PNG/JPEG files or bytes is the application's job; RSFusion only draws the
/// decoded pixels.
#[derive(Clone, Debug)]
pub struct RgbaImage {
    data: Arc<RgbaImageData>,
}

#[derive(Debug)]
struct RgbaImageData {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl PartialEq for RgbaImage {
    fn eq(&self, other: &Self) -> bool {
        // The common case is a widget cloning the same decoded image across
        // repaints, where the Arc identity is enough. Different allocations
        // with identical pixels still compare equal so an unchanged Canvas
        // prop does not trigger a native repaint.
        Arc::ptr_eq(&self.data, &other.data)
            || (self.data.width == other.data.width
                && self.data.height == other.data.height
                && self.data.rgba == other.data.rgba)
    }
}

impl RgbaImage {
    /// Create an image from tightly packed RGBA8 rows (4 bytes per pixel).
    /// Returns `None` when `rgba.len()` is not exactly `width * height * 4`,
    /// when a dimension or row/image byte size would overflow the ports'
    /// `i32`/`u32` arithmetic, or when the byte length exceeds `u32::MAX`.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        // Reject dimensions that would overflow the i32/u32 arithmetic used by
        // the ports (QImage/DIB width, bytes-per-row, image byte size).
        if width > i32::MAX as u32 || height > i32::MAX as u32 {
            return None;
        }
        if width.checked_mul(4).map_or(true, |row| row > i32::MAX as u32) {
            return None;
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))?;
        if rgba.len() != expected || rgba.len() > u32::MAX as usize {
            return None;
        }
        Some(Self {
            data: Arc::new(RgbaImageData {
                width,
                height,
                rgba,
            }),
        })
    }

    /// Convenience constructor that copies a byte slice.
    pub fn from_rgba_slice(width: u32, height: u32, rgba: &[u8]) -> Option<Self> {
        Self::from_rgba(width, height, rgba.to_vec())
    }

    pub fn width(&self) -> u32 {
        self.data.width
    }

    pub fn height(&self) -> u32 {
        self.data.height
    }

    /// The decoded, non-premultiplied RGBA8 pixels.
    pub fn rgba(&self) -> &[u8] {
        &self.data.rgba
    }

    pub fn is_empty(&self) -> bool {
        self.data.width == 0 || self.data.height == 0
    }

    #[allow(dead_code)]
    pub(crate) fn cache_key(&self) -> usize {
        Arc::as_ptr(&self.data) as usize
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum DrawCommand {
    Clear(Color),
    SetColor(Color),
    SetFill(Color),
    SetStrokeWidth(i32),
    Line { x1: i32, y1: i32, x2: i32, y2: i32 },
    Rect { x: i32, y: i32, w: i32, h: i32, fill: bool },
    Ellipse { x: i32, y: i32, w: i32, h: i32, fill: bool },
    /// A rectangle with uniformly rounded corners; `radius` is already clamped
    /// to half the shorter side.
    RoundRect { x: i32, y: i32, w: i32, h: i32, radius: i32, fill: bool },
    /// Intersect the current clip with this already-normalised rectangle and
    /// remember the previous clip for a matching `PopClip`.
    PushClip { x: i32, y: i32, w: i32, h: i32 },
    PopClip,
    /// Draw a decoded image scaled into the destination rectangle, preserving
    /// alpha (source-over) and the active clip.
    Image { image: RgbaImage, x: i32, y: i32, w: i32, h: i32 },
    SetFont(FontSpec),
    /// Draw text at `(x, y)` where `y` is the text baseline.
    Text { x: i32, y: i32, text: String },
}

impl Canvas {
    /// Create a canvas using the cached active theme snapshot (or the light
    /// fallback when there is no active backend). Does not query OS colours or
    /// re-enter the backend from draw callbacks.
    pub fn new(width: i32, height: i32) -> Self {
        Self::with_shared_theme(width, height, crate::theme::cached_shared())
    }

    /// Create a canvas whose `Color::Inherit` values resolve against `theme`.
    pub fn with_theme(width: i32, height: i32, theme: Theme) -> Self {
        Self::with_shared_theme(width, height, Arc::new(theme))
    }

    pub(crate) fn with_shared_theme(width: i32, height: i32, theme: Arc<Theme>) -> Self {
        Self {
            width,
            height,
            commands: Vec::new(),
            font: FontSpec::default(),
            theme,
            clip_stack: Vec::new(),
        }
    }

    /// The theme snapshot used to resolve `Color::Inherit` on this canvas.
    pub fn theme(&self) -> &Theme {
        self.theme.as_ref()
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// Fill the whole canvas with `color`. `Color::Inherit` uses the theme
    /// background. Clearing ignores the active clip.
    pub fn clear(&mut self, color: Color) {
        self.commands.push(DrawCommand::Clear(self.resolve_bg(color)));
    }

    /// Set the stroke colour. `Color::Inherit` uses the theme foreground.
    pub fn set_color(&mut self, color: Color) {
        self.commands.push(DrawCommand::SetColor(self.resolve_fg(color)));
    }

    /// Set the fill colour. `Color::Inherit` uses the theme background.
    pub fn set_fill(&mut self, color: Color) {
        self.commands.push(DrawCommand::SetFill(self.resolve_bg(color)));
    }

    pub fn set_stroke_width(&mut self, w: i32) {
        self.commands.push(DrawCommand::SetStrokeWidth(w));
    }

    pub fn draw_line(&mut self, x1: i32, y1: i32, x2: i32, y2: i32) {
        self.commands.push(DrawCommand::Line { x1, y1, x2, y2 });
    }

    pub fn draw_rect(&mut self, x: i32, y: i32, w: i32, h: i32) {
        if let Some((x, y, w, h)) = normalize_dest_rect(x, y, w, h) {
            self.commands.push(DrawCommand::Rect { x, y, w, h, fill: false });
        }
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32) {
        if let Some((x, y, w, h)) = normalize_dest_rect(x, y, w, h) {
            self.commands.push(DrawCommand::Rect { x, y, w, h, fill: true });
        }
    }

    pub fn draw_ellipse(&mut self, x: i32, y: i32, w: i32, h: i32) {
        if let Some((x, y, w, h)) = normalize_dest_rect(x, y, w, h) {
            self.commands.push(DrawCommand::Ellipse { x, y, w, h, fill: false });
        }
    }

    pub fn fill_ellipse(&mut self, x: i32, y: i32, w: i32, h: i32) {
        if let Some((x, y, w, h)) = normalize_dest_rect(x, y, w, h) {
            self.commands.push(DrawCommand::Ellipse { x, y, w, h, fill: true });
        }
    }

    /// An outlined rounded rectangle. Zero/negative sizes draw nothing; the
    /// radius is clamped to half the shorter side.
    pub fn draw_round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32) {
        self.round_rect(x, y, w, h, radius, false);
    }

    /// A filled rounded rectangle with the same radius clamping as
    /// [`draw_round_rect`](Self::draw_round_rect).
    pub fn fill_round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32) {
        self.round_rect(x, y, w, h, radius, true);
    }

    /// Intersect the current clip with `(x, y, w, h)` until the matching
    /// [`pop_clip`](Self::pop_clip). An unmatched `pop_clip` is ignored.
    pub fn push_clip(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let rect = normalize_clip(x, y, w, h);
        let effective = match self.clip_stack.last() {
            Some(parent) => intersect_clip(parent, &rect),
            None => rect,
        };
        self.clip_stack.push(effective);
        self.commands.push(DrawCommand::PushClip {
            x: effective.x,
            y: effective.y,
            w: effective.w,
            h: effective.h,
        });
    }

    /// Restore the clip saved by the most recent
    /// [`push_clip`](Self::push_clip).
    pub fn pop_clip(&mut self) {
        if self.clip_stack.pop().is_some() {
            self.commands.push(DrawCommand::PopClip);
        }
    }

    /// Draw `image` scaled into `(x, y, w, h)`, alpha-blending it over whatever
    /// is already there and respecting the active clip.
    pub fn draw_image(&mut self, image: &RgbaImage, x: i32, y: i32, w: i32, h: i32) {
        if image.is_empty() {
            return;
        }
        let Some((x, y, w, h)) = normalize_dest_rect(x, y, w, h) else {
            return;
        };
        self.commands.push(DrawCommand::Image {
            image: image.clone(),
            x,
            y,
            w,
            h,
        });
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
        self.set_font_spec(&font);
    }

    /// Select a font from a [`FontSpec`] (for example the theme's
    /// `ui_font` or `monospace_font`).
    pub fn set_font_spec(&mut self, font: &FontSpec) {
        self.font = font.clone();
        self.commands.push(DrawCommand::SetFont(font.clone()));
    }

    fn round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, fill: bool) {
        let Some((x, y, w, h)) = normalize_dest_rect(x, y, w, h) else {
            return;
        };
        let radius = radius.max(0).min(w.min(h) / 2);
        self.commands.push(DrawCommand::RoundRect {
            x,
            y,
            w,
            h,
            radius,
            fill,
        });
    }

    fn resolve_fg(&self, color: Color) -> Color {
        if color == Color::Inherit {
            self.theme.palette.foreground
        } else {
            color
        }
    }

    fn resolve_bg(&self, color: Color) -> Color {
        if color == Color::Inherit {
            self.theme.palette.background
        } else {
            color
        }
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
        if let Some((measure, _)) = TEXT_METRICS_RESOLVER.with(|cell| cell.get()) {
            return measure(&self.font, text);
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
        if let Some((_, metrics)) = TEXT_METRICS_RESOLVER.with(|cell| cell.get()) {
            return metrics(&self.font);
        }
        FontMetrics::fallback(&self.font)
    }
}

fn normalize_clip(x: i32, y: i32, w: i32, h: i32) -> ClipRect {
    let (x, w) = normalize_axis(x, w);
    let (y, h) = normalize_axis(y, h);
    ClipRect { x, y, w, h }
}

/// Normalise one axis so `origin + extent` cannot overflow `i32` and the
/// extent itself fits in `i32`.
fn normalize_axis(origin: i32, extent: i32) -> (i32, i32) {
    let start = origin as i64;
    let requested = extent.max(0) as i64;
    let end_limit = (start + i32::MAX as i64).min(i32::MAX as i64);
    let end = (start + requested).min(end_limit);
    let extent = (end - start).clamp(0, i32::MAX as i64) as i32;
    (origin, extent)
}

fn normalize_dest_rect(x: i32, y: i32, w: i32, h: i32) -> Option<(i32, i32, i32, i32)> {
    if w <= 0 || h <= 0 {
        return None;
    }
    let (_, w) = normalize_axis(x, w);
    let (_, h) = normalize_axis(y, h);
    if w <= 0 || h <= 0 {
        None
    } else {
        Some((x, y, w, h))
    }
}

fn intersect_clip(a: &ClipRect, b: &ClipRect) -> ClipRect {
    let ax1 = a.x as i64;
    let ay1 = a.y as i64;
    let ax2 = ax1 + a.w as i64;
    let ay2 = ay1 + a.h as i64;
    let bx1 = b.x as i64;
    let by1 = b.y as i64;
    let bx2 = bx1 + b.w as i64;
    let by2 = by1 + b.h as i64;
    let x1 = ax1.max(bx1);
    let y1 = ay1.max(by1);
    let x2 = ax2.min(bx2);
    let y2 = ay2.min(by2);
    if x2 <= x1 || y2 <= y1 {
        return ClipRect {
            x: x1.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            y: y1.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            w: 0,
            h: 0,
        };
    }
    let w = (x2 - x1).min(i32::MAX as i64) as i32;
    let h = (y2 - y1).min(i32::MAX as i64) as i32;
    ClipRect {
        x: x1.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
        y: y1.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
        w,
        h,
    }
}

impl FontSpec {
    /// Apply this font to a canvas. Equivalent to
    /// [`Canvas::set_font_spec`].
    pub fn apply(&self, canvas: &mut Canvas) {
        canvas.set_font_spec(self);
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


#[cfg(test)]
mod tests {
    use super::*;

    fn sentinel_measure(_font: &FontSpec, text: &str) -> (i32, i32) {
        (text.chars().count() as i32 * 11 + 3, 17)
    }

    fn sentinel_metrics(_font: &FontSpec) -> FontMetrics {
        FontMetrics {
            height: 19,
            ascent: 14,
            descent: 5,
        }
    }

    #[test]
    fn installed_resolver_drives_canvas_text_metrics_without_a_backend() {
        install_text_metrics_resolver(Some((sentinel_measure, sentinel_metrics)));
        let canvas = Canvas::new(100, 100);
        assert_eq!(canvas.measure_text("abcd"), (47, 17));
        assert_eq!(
            canvas.font_metrics(),
            FontMetrics {
                height: 19,
                ascent: 14,
                descent: 5
            }
        );
        clear_text_metrics_resolver();
        // Falls back to deterministic headless metrics when cleared.
        assert_eq!(canvas.measure_text("abcd").1, FontMetrics::fallback(&FontSpec::default()).height);
    }
}
