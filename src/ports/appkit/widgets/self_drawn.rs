//! `<SelfDrawn>` — an `NSView` that paints the `Canvas` prop itself.
//!
//! The canvas commands are model data, not native state, so the latest
//! `PropValue::Canvas` is kept in a side table keyed by `EltId`; the view only
//! carries its element id and a `drawRect:` that replays the commands. Canvas
//! coordinates have a top-left origin, which is what `isFlipped` asks AppKit to
//! hand `drawRect:` as well, so no manual y-flip is needed.
//!
//! `SetColor` selects the stroke colour, `SetFill` the fill colour,
//! `SetStrokeWidth` the pen width. Ellipses honour their `fill` flag just like
//! rectangles. `Clear` and the implicit white background cover the whole canvas,
//! mirroring the Qt5 painter.

use std::cell::RefCell;
use std::collections::HashMap;

use super::super::AppKitBackend;
use crate::canvas::DrawCommand;
use crate::tree::EltId;
use crate::types::{Color, PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBezierPath, NSColor, NSFont, NSFontAttributeName, NSForegroundColorAttributeName,
    NSStringDrawing, NSView,
};
use objc2_foundation::{
    NSAttributedStringKey, NSDictionary, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
};

/// The canvas one element was last told to show.
struct CanvasState {
    width: i32,
    height: i32,
    commands: Vec<DrawCommand>,
}

thread_local! {
    /// The latest canvas of each live `SelfDrawn` element. An arena slot can be
    /// reused, so `create` clears the entry; destroyed widgets leave an inert
    /// entry behind, for there is no destroy hook in the widget contract.
    static CANVASES: RefCell<HashMap<EltId, CanvasState>> = RefCell::new(HashMap::new());
}

struct SelfDrawnIvars {
    id: EltId,
}

define_class!(
    /// The paint surface of one self-drawn element.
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

        #[unsafe(method(drawRect:))]
        fn draw(&self, _dirty: NSRect) {
            let id = self.ivars().id;
            CANVASES.with(|canvases| {
                let canvases = canvases.borrow();
                if let Some(canvas) = canvases.get(&id) {
                    draw_canvas(canvas);
                }
            });
        }
    }

    unsafe impl NSObjectProtocol for SelfDrawnView {}
);

impl SelfDrawnView {
    fn new(mtm: MainThreadMarker, id: EltId) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(SelfDrawnIvars { id });
        unsafe {
            msg_send![
                super(this),
                initWithFrame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0))
            ]
        }
    }
}

/// The canvas is a fixed picture, so both hints are its declared size. Before
/// the first `Canvas` arrives there is nothing to measure and the backend's
/// fallback applies.
pub(super) fn query(
    _backend: &AppKitBackend,
    id: EltId,
    _view: &NSView,
    _what: QueryKind,
) -> Option<(i32, i32)> {
    CANVASES.with(|canvases| {
        canvases
            .borrow()
            .get(&id)
            .map(|canvas| (canvas.width, canvas.height))
            .filter(|(width, height)| *width > 0 || *height > 0)
    })
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    CANVASES.with(|canvases| {
        canvases.borrow_mut().remove(&id);
    });

    let view = SelfDrawnView::new(backend.mtm(), id);
    parent.addSubview(&view);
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
            CANVASES.with(|canvases| {
                canvases.borrow_mut().insert(
                    id,
                    CanvasState {
                        width: *width,
                        height: *height,
                        commands: commands.clone(),
                    },
                );
            });
            NSView::setNeedsDisplay(view, true);
            true
        }
        _ => false,
    }
}

fn draw_canvas(canvas: &CanvasState) {
    let width = canvas.width.max(0);
    let height = canvas.height.max(0);
    let bounds = NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(width as f64, height as f64),
    );

    // Qt fills the whole canvas white before running the commands.
    NSColor::whiteColor().setFill();
    NSBezierPath::fillRect(bounds);

    let mut stroke = NSColor::blackColor();
    let mut fill = NSColor::whiteColor();
    let mut stroke_width = 1.0f64;

    for command in &canvas.commands {
        match command {
            DrawCommand::Clear(color) => {
                ns_color(*color).setFill();
                NSBezierPath::fillRect(bounds);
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
            DrawCommand::Text { x, y, text } => {
                let font = NSFont::systemFontOfSize(12.0);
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
                }
            }
        }
    }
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
        Color::Custom(red, green, blue) => NSColor::colorWithCalibratedRed_green_blue_alpha(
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
