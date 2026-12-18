//! `<SelfDrawn>` — an `NSView` that paints the `Canvas` prop and accepts
//! native key/text/IME input through `NSTextInputClient`.
//!
//! Canvas commands are model data, not native state, so the latest
//! `PropValue::Canvas` is kept in a side table keyed by `EltId`. The view only
//! carries its element id and backend pointer. Canvas coordinates have a
//! top-left origin, which is what `isFlipped` asks AppKit to hand `drawRect:`
//! as well.
//!
//! Keyboard input follows the same split as Scintilla: printable input goes
//! through `interpretKeyEvents:` and the `NSTextInputClient` protocol, so the
//! active keyboard layout, dead keys and input methods (including mark/commit
//! composition) are handled by macOS. Command/control/function keys are
//! mapped directly to portable key events so an editor can implement its own
//! modal command bindings.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use super::super::AppKitBackend;
use crate::canvas::DrawCommand;
use crate::input::{InputEvent, InputModifiers, KeyEvent, MouseButton};
use crate::shortcut::Key;
use crate::tree::{EltId, Event};
use crate::types::{Color, PropKind, PropValue};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBezierPath, NSBitmapFormat, NSBitmapImageRep, NSColor, NSCompositingOperation,
    NSDeviceRGBColorSpace, NSFont, NSFontAttributeName, NSFontWeightRegular,
    NSFontManager, NSFontTraitMask, NSForegroundColorAttributeName, NSGraphicsContext, NSImage,
    NSImageInterpolation, NSImageRep, NSEvent, NSEventModifierFlags, NSStringDrawing,
    NSTextInputClient, NSView,
};
use objc2_foundation::{
    NSArray, NSAttributedString, NSAttributedStringKey, NSDictionary, NSInteger, NSNotFound,
    NSPoint, NSRange, NSRect, NSSize, NSString, NSObjectProtocol,
};

/// An image prepared once per Canvas prop update, reused across repaints.
struct CachedImage {
    size: NSSize,
    image: Retained<NSImage>,
}

/// The canvas one element was last told to show.
struct CanvasState {
    width: i32,
    height: i32,
    commands: Vec<DrawCommand>,
    images: HashMap<usize, CachedImage>,
}

thread_local! {
    /// The latest canvas of each live `SelfDrawn` element. An arena slot can be
    /// reused, so `create` clears the entry; destroyed widgets leave an inert
    /// entry behind, for there is no destroy hook in the widget contract.
    static CANVASES: RefCell<HashMap<EltId, CanvasState>> = RefCell::new(HashMap::new());
}

struct SelfDrawnIvars {
    backend: Cell<usize>,
    id: EltId,
    /// UTF-16 length of the current IME marked text (0 when none).
    marked_len: Cell<usize>,
    preedit: RefCell<String>,
}

impl SelfDrawnIvars {
    fn new(backend: *mut AppKitBackend, id: EltId) -> Self {
        Self {
            backend: Cell::new(backend as usize),
            id,
            marked_len: Cell::new(0),
            preedit: RefCell::new(String::new()),
        }
    }

    fn with(&self, f: impl FnOnce(&mut AppKitBackend, EltId)) {
        let backend = self.backend.get();
        if backend == 0 {
            return;
        }
        f(unsafe { &mut *(backend as *mut AppKitBackend) }, self.id);
    }
}

define_class!(
    /// The paint and input surface of one self-drawn element.
    // SAFETY: `NSView` requires main-thread use, which the class declares, and
    // the class has no `Drop`; the canvas itself lives in the side table.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = SelfDrawnIvars]
    struct SelfDrawnView;

    impl SelfDrawnView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            // Canvas coordinates are top-left; a flipped view makes `drawRect:`
            // and `NSBezierPath` use them unchanged.
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw(&self, _dirty: NSRect) {
            let id = self.ivars().id;
            let theme = crate::theme::cached_shared();
            CANVASES.with(|canvases| {
                let canvases = canvases.borrow();
                if let Some(canvas) = canvases.get(&id) {
                    draw_canvas(canvas, theme.as_ref());
                }
            });
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if let Some(window) = self.window() {
                let _ = window.makeFirstResponder(Some(self));
            }
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            let (x, y) = (point.x.round() as i32, point.y.round() as i32);
            self.ivars().with(|backend, id| {
                backend.fire_event(
                    id,
                    Event::Input(InputEvent::MouseDown {
                        x,
                        y,
                        button: MouseButton::Left,
                    }),
                );
            });
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            let (x, y) = (point.x.round() as i32, point.y.round() as i32);
            self.ivars().with(|backend, id| {
                backend.fire_event(id, Event::Input(InputEvent::MouseMove { x, y }));
            });
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            let (x, y) = (point.x.round() as i32, point.y.round() as i32);
            self.ivars().with(|backend, id| {
                backend.fire_event(
                    id,
                    Event::Input(InputEvent::MouseUp {
                        x,
                        y,
                        button: MouseButton::Left,
                    }),
                );
            });
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            let mut dy = event.scrollingDeltaY();
            if event.hasPreciseScrollingDeltas() {
                dy /= 10.0;
            }
            let steps = dy.round() as i32;
            if steps == 0 {
                return;
            }
            self.ivars().with(|backend, id| {
                backend.fire_event(
                    id,
                    Event::Input(InputEvent::Wheel {
                        x: point.x.round() as i32,
                        y: point.y.round() as i32,
                        delta_x: 0,
                        delta_y: steps,
                    }),
                );
            });
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let modifiers = modifiers_of(event);
            let key_code = event.keyCode();
            if let Some(key) = named_key(key_code) {
                let repeat = event.isARepeat();
                self.ivars().with(|backend, id| {
                    backend.fire_event(
                        id,
                        Event::Input(InputEvent::Key(KeyEvent {
                            key,
                            modifiers,
                            text: String::new(),
                            repeat,
                        })),
                    );
                });
                return;
            }

            // Control/Command chords are commands. Option is deliberately left
            // to `interpretKeyEvents:` so macOS handles dead keys and Option-
            // composed characters through the text input system.
            if modifiers.ctrl || modifiers.meta {
                let chars = event.charactersIgnoringModifiers();
                if let Some(ch) = chars.and_then(|s| s.to_string().chars().next()) {
                    let ch = if modifiers.ctrl && ch.is_ascii_uppercase() {
                        ch.to_ascii_lowercase()
                    } else {
                        ch
                    };
                    let repeat = event.isARepeat();
                    self.ivars().with(|backend, id| {
                        backend.fire_event(
                            id,
                            Event::Input(InputEvent::Key(KeyEvent {
                                key: Key::Char(ch),
                                modifiers,
                                text: String::new(),
                                repeat,
                            })),
                        );
                    });
                }
                return;
            }

            // Let AppKit's text input system handle the layout, dead keys and
            // IME composition. It calls insertText:/setMarkedText: back below.
            let events = NSArray::from_slice(&[event]);
            self.interpretKeyEvents(&events);
        }
    }

    unsafe impl NSObjectProtocol for SelfDrawnView {}

    unsafe impl NSTextInputClient for SelfDrawnView {
        #[unsafe(method(insertText:replacementRange:))]
        fn insert_text(&self, string: &AnyObject, _replacement_range: NSRange) {
            let text = extract_string(string);
            let had_marked = self.ivars().marked_len.get() > 0;
            self.ivars().marked_len.set(0);
            self.ivars().preedit.borrow_mut().clear();
            self.ivars().with(|backend, id| {
                if had_marked || text.chars().count() > 1 {
                    backend.fire_event(id, Event::Input(InputEvent::Text(text.clone())));
                    backend.fire_event(
                        id,
                        Event::Input(InputEvent::Preedit {
                            text: String::new(),
                            cursor: None,
                        }),
                    );
                } else if let Some(ch) = text.chars().next() {
                    backend.fire_event(
                        id,
                        Event::Input(InputEvent::Key(KeyEvent {
                            key: Key::Char(ch),
                            modifiers: InputModifiers::default(),
                            text,
                            repeat: false,
                        })),
                    );
                }
            });
        }

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn set_marked_text(
            &self,
            string: &AnyObject,
            selected_range: NSRange,
            _replacement_range: NSRange,
        ) {
            let text = extract_string(string);
            let len = text.encode_utf16().count();
            self.ivars().marked_len.set(len);
            *self.ivars().preedit.borrow_mut() = text.clone();
            let cursor = Some(selected_range.location);
            self.ivars().with(|backend, id| {
                backend.fire_event(
                    id,
                    Event::Input(InputEvent::Preedit { text, cursor }),
                );
            });
        }

        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            self.ivars().marked_len.set(0);
            self.ivars().preedit.borrow_mut().clear();
            self.ivars().with(|backend, id| {
                backend.fire_event(
                    id,
                    Event::Input(InputEvent::Preedit {
                        text: String::new(),
                        cursor: None,
                    }),
                );
            });
        }

        #[unsafe(method(selectedRange))]
        fn selected_range(&self) -> NSRange {
            NSRange::new(0, 0)
        }

        #[unsafe(method(markedRange))]
        fn marked_range(&self) -> NSRange {
            let len = self.ivars().marked_len.get();
            if len > 0 {
                NSRange::new(0, len)
            } else {
                NSRange::new(NSNotFound as usize, 0)
            }
        }

        #[unsafe(method(hasMarkedText))]
        fn has_marked_text(&self) -> bool {
            self.ivars().marked_len.get() > 0
        }

        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        fn attributed_substring(
            &self,
            _range: NSRange,
            _actual_range: *mut NSRange,
        ) -> Option<Retained<NSAttributedString>> {
            None
        }

        #[unsafe(method_id(validAttributesForMarkedText))]
        fn valid_attributes(&self) -> Retained<NSArray<NSAttributedStringKey>> {
            NSArray::from_slice(&[])
        }

        #[unsafe(method(firstRectForCharacterRange:actualRange:))]
        fn first_rect(&self, _range: NSRange, _actual_range: *mut NSRange) -> NSRect {
            let local = NSRect::new(NSPoint::new(8.0, 8.0), NSSize::new(1.0, 18.0));
            let in_window = self.convertRect_toView(local, None);
            match self.window() {
                Some(window) => window.convertRectToScreen(in_window),
                None => in_window,
            }
        }

        #[unsafe(method(characterIndexForPoint:))]
        fn character_index(&self, _point: NSPoint) -> usize {
            0
        }

        #[unsafe(method(doCommandBySelector:))]
        fn do_command(&self, selector: Sel) {
            let name = selector.name().to_string_lossy();
            let (key, shift) = match name.as_ref() {
                "deleteBackward:" => (Key::Backspace, false),
                "deleteForward:" => (Key::Delete, false),
                "insertNewline:" => (Key::Enter, false),
                "insertTab:" => (Key::Tab, false),
                "insertBacktab:" => (Key::Tab, true),
                "cancelOperation:" => (Key::Escape, false),
                "moveLeft:" | "moveLeftAndModifySelection:" => (Key::Left, false),
                "moveRight:" | "moveRightAndModifySelection:" => (Key::Right, false),
                "moveUp:" | "moveUpAndModifySelection:" => (Key::Up, false),
                "moveDown:" | "moveDownAndModifySelection:" => (Key::Down, false),
                "moveToBeginningOfLine:" | "moveToLeftEndOfLine:" => (Key::Home, false),
                "moveToEndOfLine:" | "moveToRightEndOfLine:" => (Key::End, false),
                "scrollPageUp:" | "pageUp:" => (Key::PageUp, false),
                "scrollPageDown:" | "pageDown:" => (Key::PageDown, false),
                _ => return,
            };
            let mut modifiers = InputModifiers::default();
            modifiers.shift = shift;
            self.ivars().with(|backend, id| {
                backend.fire_event(
                    id,
                    Event::Input(InputEvent::Key(KeyEvent {
                        key,
                        modifiers,
                        text: String::new(),
                        repeat: false,
                    })),
                );
            });
        }
    }
);

impl SelfDrawnView {
    fn new(mtm: MainThreadMarker, backend: *mut AppKitBackend, id: EltId) -> Retained<Self> {
        let this = mtm
            .alloc::<Self>()
            .set_ivars(SelfDrawnIvars::new(backend, id));
        unsafe {
            msg_send![
                super(this),
                initWithFrame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0))
            ]
        }
    }
}

fn extract_string(object: &AnyObject) -> String {
    if let Some(attr) = object.downcast_ref::<NSAttributedString>() {
        attr.string().to_string()
    } else if let Some(string) = object.downcast_ref::<NSString>() {
        string.to_string()
    } else {
        String::new()
    }
}

fn modifiers_of(event: &NSEvent) -> InputModifiers {
    let flags = event.modifierFlags();
    InputModifiers {
        ctrl: flags.contains(NSEventModifierFlags::Control),
        shift: flags.contains(NSEventModifierFlags::Shift),
        alt: flags.contains(NSEventModifierFlags::Option),
        meta: flags.contains(NSEventModifierFlags::Command),
    }
}

fn named_key(code: u16) -> Option<Key> {
    Some(match code {
        36 | 76 => Key::Enter,
        48 => Key::Tab,
        51 => Key::Backspace,
        117 => Key::Delete,
        53 => Key::Escape,
        123 => Key::Left,
        124 => Key::Right,
        125 => Key::Down,
        126 => Key::Up,
        115 => Key::Home,
        119 => Key::End,
        116 => Key::PageUp,
        121 => Key::PageDown,
        122 => Key::F1,
        120 => Key::F2,
        99 => Key::F3,
        118 => Key::F4,
        96 => Key::F5,
        97 => Key::F6,
        98 => Key::F7,
        100 => Key::F8,
        101 => Key::F9,
        109 => Key::F10,
        103 => Key::F11,
        111 => Key::F12,
        _ => return None,
    })
}

/// Stop a native self-drawn view from calling back into a backend that is
/// being destroyed or has been destroyed.
pub(super) fn detach(view: &NSView) {
    if let Some(view) = view.downcast_ref::<SelfDrawnView>() {
        view.ivars().backend.set(0);
        let id = view.ivars().id;
        // A destroyed/replaced row's CanvasState owns cached commands and
        // NSImage representations; drop it with the view instead of leaving an
        // inert entry until backend teardown.
        CANVASES.with(|canvases| {
            canvases.borrow_mut().remove(&id);
        });
    }
}

/// Drop cached canvas commands once the backend owning their views is gone.
pub(super) fn clear() {
    CANVASES.with(|canvases| {
        canvases.borrow_mut().clear();
    });
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    CANVASES.with(|canvases| {
        canvases.borrow_mut().remove(&id);
    });

    let view = SelfDrawnView::new(backend.mtm(), backend as *mut AppKitBackend, id);
    parent.addSubview(&view);
    if let Some(window) = parent.window() {
        let _ = window.makeFirstResponder(Some(&view));
    }
    Retained::into_super(view)
}

pub(super) fn apply(
    _backend: &mut AppKitBackend,
    id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Canvas, PropValue::Canvas(width, height, commands)) => {
            let mut previous = CANVASES.with(|canvases| {
                canvases
                    .borrow_mut()
                    .remove(&id)
                    .map(|old| old.images)
                    .unwrap_or_default()
            });
            let mut images = HashMap::new();
            for command in commands {
                if let DrawCommand::Image { image, .. } = command {
                    let key = image.cache_key();
                    if !images.contains_key(&key) {
                        if let Some(cached) = previous.remove(&key) {
                            images.insert(key, cached);
                        } else if let Some(ns_image) = make_ns_image(image) {
                            images.insert(
                                key,
                                CachedImage {
                                    size: NSSize::new(
                                        image.width() as f64,
                                        image.height() as f64,
                                    ),
                                    image: ns_image,
                                },
                            );
                        }
                    }
                }
            }
            let state = CanvasState {
                width: *width,
                height: *height,
                commands: commands.clone(),
                images,
            };
            CANVASES.with(|canvases| {
                canvases.borrow_mut().insert(id, state);
            });
            NSView::setNeedsDisplay(view, true);
            true
        }
        _ => false,
    }
}

fn draw_canvas(canvas: &CanvasState, theme: &crate::theme::Theme) {
    let width = canvas.width.max(0);
    let height = canvas.height.max(0);
    let bounds = NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(width as f64, height as f64),
    );

    let backdrop = ns_color(theme.palette.background);
    let mut clip_rects: Vec<NSRect> = Vec::new();
    backdrop.setFill();
    NSBezierPath::fillRect(bounds);

    let mut stroke = ns_color(theme.palette.foreground);
    let mut fill = ns_color(theme.palette.background);
    let mut stroke_width = 1.0f64;
    let mut current_font = NSFont::systemFontOfSize(12.0);
    let mut current_underline = false;

    for command in &canvas.commands {
        match command {
            DrawCommand::Clear(color) => {
                let color = ns_color(*color);
                fill_rect_ignoring_canvas_clip(bounds, &color, &clip_rects);
            }
            DrawCommand::SetColor(color) => stroke = ns_color(*color),
            DrawCommand::SetFill(color) => fill = ns_color(*color),
            DrawCommand::SetStrokeWidth(width) => stroke_width = (*width).max(1) as f64,
            DrawCommand::Line { x1, y1, x2, y2 } => {
                let path = NSBezierPath::bezierPath();
                path.setLineWidth(stroke_width);
                path.moveToPoint(NSPoint::new(*x1 as f64, *y1 as f64));
                path.lineToPoint(NSPoint::new(*x2 as f64, *y2 as f64));
                stroke.setStroke();
                path.stroke();
            }
            DrawCommand::Rect {
                x,
                y,
                w,
                h,
                fill: do_fill,
            } => {
                let rect = rect(*x, *y, *w, *h);
                if *do_fill {
                    fill.setFill();
                    NSBezierPath::fillRect(rect);
                } else {
                    let path = NSBezierPath::bezierPathWithRect(rect);
                    path.setLineWidth(stroke_width);
                    stroke.setStroke();
                    path.stroke();
                }
            }
            DrawCommand::Ellipse {
                x,
                y,
                w,
                h,
                fill: do_fill,
            } => {
                let path = NSBezierPath::bezierPathWithOvalInRect(rect(*x, *y, *w, *h));
                if *do_fill {
                    fill.setFill();
                    path.fill();
                } else {
                    path.setLineWidth(stroke_width);
                    stroke.setStroke();
                    path.stroke();
                }
            }
            DrawCommand::RoundRect {
                x,
                y,
                w,
                h,
                radius,
                fill: do_fill,
            } => {
                let radius = (*radius).max(0) as f64;
                let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                    rect(*x, *y, *w, *h),
                    radius,
                    radius,
                );
                if *do_fill {
                    fill.setFill();
                    path.fill();
                } else {
                    path.setLineWidth(stroke_width);
                    stroke.setStroke();
                    path.stroke();
                }
            }
            DrawCommand::PushClip { x, y, w, h } => {
                let clip_rect = if *w <= 0 || *h <= 0 {
                    NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0))
                } else {
                    rect(*x, *y, *w, *h)
                };
                NSGraphicsContext::saveGraphicsState_class();
                NSBezierPath::clipRect(clip_rect);
                clip_rects.push(clip_rect);
            }
            DrawCommand::PopClip => {
                if clip_rects.pop().is_some() {
                    NSGraphicsContext::restoreGraphicsState_class();
                }
            }
            DrawCommand::Image {
                image,
                x,
                y,
                w,
                h,
            } => {
                if let Some(cached) = canvas.images.get(&image.cache_key()) {
                    draw_ns_image(&cached.image, cached.size, *x, *y, *w, *h);
                }
            }
            DrawCommand::SetFont(font) => {
                current_underline = font.underline;
                current_font = canvas_font(font);
            }
            DrawCommand::Text { x, y, text } => {
                let font = current_font.clone();
                let attributes: Retained<NSDictionary<NSAttributedStringKey, AnyObject>> = unsafe {
                    NSDictionary::from_slices(
                        &[NSFontAttributeName, NSForegroundColorAttributeName],
                        &[as_object(&*font), as_object(&*stroke)],
                    )
                };
                let string = NSString::from_str(text);
                unsafe {
                    // `drawAtPoint:` anchors the string's top edge in a flipped
                    // view, while the canvas follows Qt and treats `y` as the
                    // baseline.
                    string.drawAtPoint_withAttributes(
                        NSPoint::new(*x as f64, *y as f64 - font.ascender()),
                        Some(&attributes),
                    );
                    if current_underline {
                        let size = string.sizeWithAttributes(Some(&attributes));
                        let path = NSBezierPath::bezierPath();
                        path.setLineWidth(1.0);
                        let uy = *y as f64 + 2.0;
                        path.moveToPoint(NSPoint::new(*x as f64, uy));
                        path.lineToPoint(NSPoint::new(*x as f64 + size.width, uy));
                        stroke.setStroke();
                        path.stroke();
                    }
                }
            }
        }
    }
    while clip_rects.pop().is_some() {
        NSGraphicsContext::restoreGraphicsState_class();
    }
}

/// Fill the whole canvas while ignoring only the canvas' own clip stack. The
/// view/window/dirty-rect clip from AppKit is preserved by unwinding exactly
/// the graphics states pushed by `PushClip`, filling, and replaying them.
fn fill_rect_ignoring_canvas_clip(bounds: NSRect, color: &NSColor, clip_rects: &[NSRect]) {
    for _ in 0..clip_rects.len() {
        NSGraphicsContext::restoreGraphicsState_class();
    }
    color.setFill();
    NSBezierPath::fillRect(bounds);
    for clip_rect in clip_rects {
        NSGraphicsContext::saveGraphicsState_class();
        NSBezierPath::clipRect(*clip_rect);
    }
}

fn make_ns_image(image: &crate::canvas::RgbaImage) -> Option<Retained<NSImage>> {
    if image.is_empty() {
        return None;
    }
    let iw = image.width() as NSInteger;
    let ih = image.height() as NSInteger;
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bitmapFormat_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            iw,
            ih,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            NSBitmapFormat::AlphaNonpremultiplied,
            iw * 4,
            32,
        )
    }?;
    let data = rep.bitmapData();
    if data.is_null() {
        return None;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(image.rgba().as_ptr(), data, image.rgba().len());
    }
    let rep: Retained<NSImageRep> = Retained::into_super(rep);
    let ns_image = NSImage::initWithSize(
        NSImage::alloc(),
        NSSize::new(image.width() as f64, image.height() as f64),
    );
    ns_image.addRepresentation(&rep);
    Some(ns_image)
}

fn draw_ns_image(image: &NSImage, size: NSSize, x: i32, y: i32, w: i32, h: i32) {
    if w <= 0 || h <= 0 {
        return;
    }
    let Some(context) = NSGraphicsContext::currentContext() else {
        return;
    };
    context.saveGraphicsState();
    context.setImageInterpolation(NSImageInterpolation::High);
    unsafe {
        image.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
            rect(x, y, w, h),
            NSRect::new(NSPoint::new(0.0, 0.0), size),
            NSCompositingOperation::SourceOver,
            1.0,
            true,
            None,
        );
    }
    context.restoreGraphicsState();
}

/// Build an AppKit font from a canvas font description.
pub(super) fn canvas_font(font: &crate::canvas::FontSpec) -> Retained<NSFont> {
    let size = if font.size > 0 { font.size } else { 12 } as f64;
    let manager = MainThreadMarker::new().map(NSFontManager::sharedFontManager);
    let add_traits = |base: Retained<NSFont>| -> Retained<NSFont> {
        let Some(manager) = &manager else {
            return base;
        };
        let mut out = base;
        if font.bold {
            out = manager.convertFont_toHaveTrait(&out, NSFontTraitMask::BoldFontMask);
        }
        if font.italic {
            out = manager.convertFont_toHaveTrait(&out, NSFontTraitMask::ItalicFontMask);
        }
        out
    };

    if font.family.eq_ignore_ascii_case("monospace") {
        let base = NSFont::fontWithName_size(&NSString::from_str("Menlo"), size).unwrap_or_else(|| {
            NSFont::monospacedSystemFontOfSize_weight(size, unsafe { NSFontWeightRegular })
        });
        return add_traits(base);
    }
    if font.family.is_empty()
        || font.family.eq_ignore_ascii_case("sans-serif")
        || font.family.eq_ignore_ascii_case("system-ui")
    {
        return add_traits(NSFont::systemFontOfSize(size));
    }
    if let Some(base) = NSFont::fontWithName_size(&NSString::from_str(&font.family), size) {
        return add_traits(base);
    }
    add_traits(NSFont::systemFontOfSize(size))
}

pub(super) fn font_metrics_canvas(
    spec: &crate::canvas::FontSpec,
) -> crate::canvas::FontMetrics {
    let font = canvas_font(spec);
    let ascent = font.ascender().max(0.0);
    let descent = (-font.descender()).max(0.0);
    let leading = font.leading().max(0.0);
    let height = (ascent + descent + leading).ceil() as i32;
    crate::canvas::FontMetrics {
        height: height.max(1),
        ascent: ascent.ceil() as i32,
        descent: descent.ceil() as i32,
    }
}

pub(super) fn measure_text_canvas(
    spec: &crate::canvas::FontSpec,
    text: &str,
) -> (i32, i32) {
    let font = canvas_font(spec);
    let attributes: Retained<NSDictionary<NSAttributedStringKey, AnyObject>> = unsafe {
        NSDictionary::from_slices(
            &[NSFontAttributeName],
            &[as_object(&*font)],
        )
    };
    let string = NSString::from_str(text);
    let size = unsafe { string.sizeWithAttributes(Some(&attributes)) };
    (
        size.width.ceil() as i32,
        font_metrics_canvas(spec).height,
    )
}

fn rect(x: i32, y: i32, width: i32, height: i32) -> NSRect {
    NSRect::new(
        NSPoint::new(x as f64, y as f64),
        NSSize::new(width.max(0) as f64, height.max(0) as f64),
    )
}

fn ns_color(color: Color) -> Retained<NSColor> {
    match color {
        // A canvas has no palette role to inherit from; Qt maps `Inherit` to
        // the default black there too.
        Color::Inherit | Color::Black => NSColor::blackColor(),
        Color::White => NSColor::whiteColor(),
        Color::Red => NSColor::redColor(),
        Color::Green => NSColor::greenColor(),
        Color::Blue => NSColor::blueColor(),
        Color::Custom(red, green, blue) => NSColor::colorWithSRGBRed_green_blue_alpha(
            red as f64 / 255.0,
            green as f64 / 255.0,
            blue as f64 / 255.0,
            1.0,
        ),
    }
}

/// Erase the static type of an object for an untyped dictionary value.
fn as_object<T: objc2::Message>(object: &T) -> &AnyObject {
    unsafe { &*(object as *const T as *const AnyObject) }
}
