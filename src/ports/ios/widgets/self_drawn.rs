//! `<SelfDrawn>` — a `UIView` that paints the [`Canvas`](crate::canvas::Canvas)
//! prop and accepts native touch, keyboard and text/IME input.
//!
//! Canvas commands are model data, so the latest `PropValue::Canvas` and its
//! decoded `UIImage` cache live in a side table keyed by `EltId`; the view only
//! carries its element id and backend pointer. The table is cleared when the
//! widget is destroyed and when the backend is dropped.
//!
//! Painting mirrors the AppKit port's `draw_canvas`: top-left UIKit coordinates
//! need no flip, shapes use `UIBezierPath`, text uses `NSString` drawing with
//! the baseline anchor matching Qt's `draw_text`, and images are drawn with
//! high interpolation quality. The current canvas vocabulary has fills,
//! strokes, lines, rectangles/ellipses/rounded rectangles, clips, images,
//! fonts (bold/italic/underline) and text; there are no transform, alignment
//! or strikeout commands to translate.
//!
//! Input: touches become `MouseDown`/`MouseMove`/`MouseUp` with view-local
//! integer points and only the primary touch is tracked. A two-finger pan
//! becomes `Wheel` events. Software-keyboard input goes through `UIKeyInput`
//! (`insertText:`/`deleteBackward`), hardware keys through `pressesBegan:`
//! mapped to `InputEvent::Key`, and marked-text composition is exposed through
//! a minimal `UITextInput` implementation (positions/ranges plus the built-in
//! `UITextInputStringTokenizer`) so IME preedit events work as well.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ptr;

use super::super::{support, IosBackend};
use crate::canvas::{DrawCommand, FontSpec, RgbaImage};
use crate::input::{InputEvent, InputModifiers, KeyEvent, MouseButton};
use crate::shortcut::Key;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGBitmapContextGetData, CGColorSpace,
    CGContext, CGImageAlphaInfo, CGImageByteOrderInfo, CGInterpolationQuality,
};
use objc2_foundation::{
    NSArray, NSAttributedStringKey, NSComparisonResult, NSDictionary, NSInteger, NSObjectProtocol,
    NSRange, NSSet, NSString,
};
use objc2_ui_kit::{
    NSFontAttributeName, NSForegroundColorAttributeName, NSStringDrawing, NSWritingDirection,
    UIBezierPath, UIColor, UIEvent, UIFont, UIFontDescriptorSymbolicTraits, UIFontWeightBold,
    UIFontWeightRegular, UIGraphicsGetCurrentContext, UIImage, UIKeyInput, UIKeyModifierFlags,
    UIKeyboardHIDUsage, UIPanGestureRecognizer, UIPress, UIPressesEvent, UIResponder, UITextInput,
    UITextInputDelegate, UITextInputStringTokenizer, UITextInputTokenizer, UITextInputTraits,
    UITextLayoutDirection, UITextPosition, UITextRange, UITextSelectionRect,
    UITextStorageDirection, UITouch, UIView, UIViewContentMode,
};

/// An image decoded once per Canvas prop update and reused across repaints.
struct CachedImage {
    image: Retained<UIImage>,
}

/// The canvas one element was last told to show.
struct CanvasState {
    width: i32,
    height: i32,
    commands: Vec<DrawCommand>,
    images: HashMap<usize, CachedImage>,
}

thread_local! {
    /// Latest canvas of each live `SelfDrawn` element, removed on destroy and
    /// cleared when the backend shuts down.
    static CANVASES: RefCell<HashMap<EltId, CanvasState>> = RefCell::new(HashMap::new());
}

pub(super) fn forget(id: EltId) {
    CANVASES.with(|canvases| {
        canvases.borrow_mut().remove(&id);
    });
}

pub(super) fn clear() {
    CANVASES.with(|canvases| {
        canvases.borrow_mut().clear();
    });
}

/// Detach a destroyed view from its backend and drop its canvas and input
/// state (including the retained input delegate/tokenizer references).
pub(super) fn detach(view: &UIView) {
    if let Some(view) = view.downcast_ref::<SelfDrawnView>() {
        let ivars = view.ivars();
        ivars.backend.set(0);
        let id = ivars.id;
        ivars.active_touch.set(0);
        ivars.marked_len.set(0);
        ivars.preedit.borrow_mut().clear();
        *ivars.input_delegate.borrow_mut() = None;
        *ivars.tokenizer.borrow_mut() = None;
        forget(id);
    }
}

struct SelfDrawnIvars {
    backend: Cell<usize>,
    id: EltId,
    /// UTF-16 length of the current IME marked text (0 when none).
    marked_len: Cell<usize>,
    preedit: RefCell<String>,
    /// Pointer to the primary touch currently tracked (0 when none).
    active_touch: Cell<usize>,
    /// Approximate document length for UITextInput position/range queries;
    /// the editor model remains the source of truth.
    doc_len: Cell<usize>,
    selection_start: Cell<usize>,
    selection_end: Cell<usize>,
    input_delegate: RefCell<Option<Retained<ProtocolObject<dyn UITextInputDelegate>>>>,
    tokenizer: RefCell<Option<Retained<UITextInputStringTokenizer>>>,
}

impl SelfDrawnIvars {
    fn new(backend: *mut IosBackend, id: EltId) -> Self {
        Self {
            backend: Cell::new(backend as usize),
            id,
            marked_len: Cell::new(0),
            preedit: RefCell::new(String::new()),
            active_touch: Cell::new(0),
            doc_len: Cell::new(0),
            selection_start: Cell::new(0),
            selection_end: Cell::new(0),
            input_delegate: RefCell::new(None),
            tokenizer: RefCell::new(None),
        }
    }

    fn with(&self, f: impl FnOnce(&mut IosBackend, EltId)) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        let backend = self.backend.get();
        if backend == 0 {
            return;
        }
        // SAFETY: the backend pointer is installed from `&mut IosBackend` on
        // the main thread and cleared before the backend is dropped; callbacks
        // run on the main thread.
        f(unsafe { &mut *(backend as *mut IosBackend) }, self.id);
    }

    fn defer(&self, f: impl FnOnce(&mut IosBackend, EltId) + 'static) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        let backend = self.backend.get();
        if backend == 0 {
            return;
        }
        let id = self.id;
        super::super::defer_backend_call(backend as *mut IosBackend, move |backend| f(backend, id));
    }
}

struct SelfDrawnPositionIvars {
    offset: NSInteger,
}

define_class!(
    /// Lightweight `UITextPosition` carrying a document offset.
    // SAFETY: `UITextPosition` is main-thread-only, the class has no `Drop`,
    // and the offset is stored in a plain ivar.
    #[unsafe(super(UITextPosition))]
    #[thread_kind = MainThreadOnly]
    #[ivars = SelfDrawnPositionIvars]
    struct SelfDrawnPosition;

    impl SelfDrawnPosition {}

    unsafe impl NSObjectProtocol for SelfDrawnPosition {}
);

impl SelfDrawnPosition {
    fn new(mtm: MainThreadMarker, offset: NSInteger) -> Retained<Self> {
        let this = mtm
            .alloc::<Self>()
            .set_ivars(SelfDrawnPositionIvars { offset });
        unsafe { msg_send![super(this), init] }
    }
}

struct SelfDrawnRangeIvars {
    start: NSInteger,
    end: NSInteger,
}

define_class!(
    /// Lightweight `UITextRange` holding start/end document offsets.
    // SAFETY: `UITextRange` is main-thread-only, the class has no `Drop`, and
    // the offsets are stored in plain ivars.
    #[unsafe(super(UITextRange))]
    #[thread_kind = MainThreadOnly]
    #[ivars = SelfDrawnRangeIvars]
    struct SelfDrawnRange;

    impl SelfDrawnRange {
        #[unsafe(method_id(start))]
        fn start_position(&self) -> Retained<UITextPosition> {
            let mtm = self.mtm();
            let offset = self.ivars().start;
            let position = SelfDrawnPosition::new(mtm, offset);
            Retained::into_super(position)
        }

        #[unsafe(method_id(end))]
        fn end_position(&self) -> Retained<UITextPosition> {
            let mtm = self.mtm();
            let offset = self.ivars().end;
            let position = SelfDrawnPosition::new(mtm, offset);
            Retained::into_super(position)
        }

        #[unsafe(method(isEmpty))]
        fn is_empty(&self) -> bool {
            self.ivars().start >= self.ivars().end
        }
    }

    unsafe impl NSObjectProtocol for SelfDrawnRange {}
);

impl SelfDrawnRange {
    fn new(mtm: MainThreadMarker, start: NSInteger, end: NSInteger) -> Retained<Self> {
        let this = mtm
            .alloc::<Self>()
            .set_ivars(SelfDrawnRangeIvars { start, end });
        unsafe { msg_send![super(this), init] }
    }
}

fn position_of(position: &UITextPosition) -> NSInteger {
    position
        .downcast_ref::<SelfDrawnPosition>()
        .map(|position| position.ivars().offset)
        .unwrap_or(0)
}

fn range_of(range: &UITextRange) -> (NSInteger, NSInteger) {
    range
        .downcast_ref::<SelfDrawnRange>()
        .map(|range| (range.ivars().start, range.ivars().end))
        .unwrap_or((0, 0))
}

define_class!(
    /// The paint and input surface of one self-drawn element.
    // SAFETY: `UIView` is main-thread-only, the class has no `Drop`, and all
    // canvas/keyboard state lives in the thread-local side table and ivars.
    #[unsafe(super(UIView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = SelfDrawnIvars]
    struct SelfDrawnView;

    impl SelfDrawnView {
        #[unsafe(method(canBecomeFirstResponder))]
        fn can_become_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback_value(
                || false,
                || {
                    // SAFETY: `super(self)` dispatches to `UIView`'s/`UIResponder`'s
                    // implementation of the same selector on the main thread.
                    let became: bool = unsafe { msg_send![super(self), becomeFirstResponder] };
                    if became {
                        self.ivars().defer(|backend, id| {
                            if backend.widgets.contains_key(&id) {
                                backend.on_widget_focus_begin(id);
                                backend.fire_event(id, Event::Input(InputEvent::Focus(true)));
                            }
                        });
                    }
                    became
                },
            )
        }

        #[unsafe(method(resignFirstResponder))]
        fn resign_first_responder(&self) -> bool {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback_value(
                || false,
                || {
                    // SAFETY: as above, forwarding the same selector to UIKit.
                    let resigned: bool = unsafe { msg_send![super(self), resignFirstResponder] };
                    if resigned {
                        self.ivars().defer(|backend, id| {
                            if backend.widgets.contains_key(&id) {
                                backend.fire_event(id, Event::Input(InputEvent::Focus(false)));
                                backend.on_widget_focus_end(id);
                            }
                        });
                    }
                    resigned
                },
            )
        }

        #[unsafe(method(traitCollectionDidChange:))]
        fn trait_collection_did_change(
            &self,
            _previous: Option<&objc2_ui_kit::UITraitCollection>,
        ) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| self.setNeedsDisplay());
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _rect: CGRect) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let id = self.ivars().id;
                let theme = crate::theme::cached_shared();
                CANVASES.with(|canvases| {
                    let canvases = canvases.borrow();
                    if let Some(canvas) = canvases.get(&id) {
                        draw_canvas(canvas, theme.as_ref());
                    }
                });
            });
        }

        #[unsafe(method(touchesBegan:withEvent:))]
        fn touches_began(&self, touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let _ = self.becomeFirstResponder();
                if self.ivars().active_touch.get() != 0 {
                    return;
                }
                let Some(touch) = touches.anyObject() else {
                    return;
                };
                let pointer = &*touch as *const UITouch as usize;
                self.ivars().active_touch.set(pointer);
                let point = touch.locationInView(Some(self));
                let x = point.x.round() as i32;
                let y = point.y.round() as i32;
                self.fire(InputEvent::MouseDown {
                    x,
                    y,
                    button: MouseButton::Left,
                });
            });
        }

        #[unsafe(method(touchesMoved:withEvent:))]
        fn touches_moved(&self, touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let active = self.ivars().active_touch.get();
                if active == 0 {
                    return;
                }
                let Some(touch) = find_touch(touches, active) else {
                    return;
                };
                let point = touch.locationInView(Some(self));
                let x = point.x.round() as i32;
                let y = point.y.round() as i32;
                self.fire(InputEvent::MouseMove { x, y });
            });
        }

        #[unsafe(method(touchesEnded:withEvent:))]
        fn touches_ended(&self, touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                self.finish_touch(touches);
            });
        }

        #[unsafe(method(touchesCancelled:withEvent:))]
        fn touches_cancelled(&self, touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                self.finish_touch(touches);
            });
        }

        #[unsafe(method(pressesBegan:withEvent:))]
        fn presses_began(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let list = presses.allObjects();
                let mut handled = false;
                for index in 0..list.count() {
                    let press = list.objectAtIndex(index);
                    let Some(key) = press.key(self.mtm()) else {
                        continue;
                    };
                    handled = true;
                    let modifiers = modifiers_of(key.modifierFlags());
                    let key_code = key.keyCode();
                    if let Some(named) = named_key(key_code) {
                        self.fire_key(named, modifiers, String::new(), false);
                        continue;
                    }
                    let chars = key.characters().to_string();
                    let ignoring = key.charactersIgnoringModifiers().to_string();
                    if modifiers.ctrl || modifiers.meta {
                        if let Some(ch) = ignoring.chars().next() {
                            let ch = if modifiers.ctrl && ch.is_ascii_uppercase() {
                                ch.to_ascii_lowercase()
                            } else {
                                ch
                            };
                            self.fire_key(Key::Char(ch), modifiers, String::new(), false);
                        }
                        continue;
                    }
                    if chars.is_empty() {
                        continue;
                    }
                    if chars.chars().count() == 1 {
                        if let Some(ch) = chars.chars().next() {
                            self.fire_key(Key::Char(ch), modifiers, chars, false);
                        }
                    } else {
                        self.fire(InputEvent::Text(chars));
                    }
                }
                if !handled {
                    // SAFETY: forwarding an unhandled press to UIKit's default
                    // responder implementation on the main thread.
                    let _: () =
                        unsafe { msg_send![super(self), pressesBegan: presses, withEvent: event] };
                }
            });
        }

        #[unsafe(method(handleTwoFingerPan:))]
        fn two_finger_pan(&self, sender: &UIPanGestureRecognizer) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                if sender.state() != objc2_ui_kit::UIGestureRecognizerState::Changed {
                    return;
                }
                let translation = sender.translationInView(Some(self));
                sender.setTranslation_inView(CGPoint::ZERO, Some(self));
                let delta_x = (translation.x / 10.0).round() as i32;
                let delta_y = (translation.y / 10.0).round() as i32;
                if delta_x == 0 && delta_y == 0 {
                    return;
                }
                let point = sender.locationInView(Some(self));
                self.fire(InputEvent::Wheel {
                    x: point.x.round() as i32,
                    y: point.y.round() as i32,
                    delta_x,
                    delta_y,
                });
            });
        }
    }

    unsafe impl UIKeyInput for SelfDrawnView {
        #[unsafe(method(hasText))]
        fn has_text(&self) -> bool {
            // The editor model owns the document contents, so conservatively
            // report text present to keep delete/backspace enabled.
            true
        }

        #[unsafe(method(insertText:))]
        fn insert_text(&self, text: &NSString) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let text = text.to_string();
                let had_marked = self.ivars().marked_len.get() > 0;
                self.ivars().marked_len.set(0);
                self.ivars().preedit.borrow_mut().clear();
                let added = text.encode_utf16().count();
                let end = self.ivars().selection_end.get().saturating_add(added);
                self.ivars().doc_len.set(self.ivars().doc_len.get().saturating_add(added));
                self.ivars().selection_start.set(end);
                self.ivars().selection_end.set(end);
                if had_marked || text.chars().count() > 1 {
                    self.fire(InputEvent::Text(text));
                    self.fire(InputEvent::Preedit {
                        text: String::new(),
                        cursor: None,
                    });
                } else if let Some(ch) = text.chars().next() {
                    self.fire_key(Key::Char(ch), InputModifiers::default(), text, false);
                }
            });
        }

        #[unsafe(method(deleteBackward))]
        fn delete_backward(&self) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let len = self.ivars().doc_len.get();
                if len > 0 {
                    self.ivars().doc_len.set(len - 1);
                }
                let start = self.ivars().selection_start.get().saturating_sub(1);
                let end = self.ivars().selection_end.get().saturating_sub(1);
                self.ivars().selection_start.set(start);
                self.ivars().selection_end.set(end);
                self.fire_key(Key::Backspace, InputModifiers::default(), String::new(), false);
            });
        }
    }

    unsafe impl UITextInput for SelfDrawnView {
        #[unsafe(method_id(textInRange:))]
        fn text_in_range(&self, _range: &UITextRange) -> Option<Retained<NSString>> {
            None
        }

        #[unsafe(method(replaceRange:withText:))]
        fn replace_range_with_text(&self, range: &UITextRange, text: &NSString) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let (start, end) = range_of(range);
                let removed = end.saturating_sub(start).max(0) as usize;
                let text = text.to_string();
                let added = text.encode_utf16().count();
                let len = self.ivars().doc_len.get();
                let doc_len = len.saturating_sub(removed).saturating_add(added);
                self.ivars().doc_len.set(doc_len);
                let cursor = start.max(0) as usize + added;
                self.ivars().selection_start.set(cursor);
                self.ivars().selection_end.set(cursor);
                let had_marked = self.ivars().marked_len.get() > 0;
                self.ivars().marked_len.set(0);
                self.ivars().preedit.borrow_mut().clear();
                self.fire(InputEvent::Text(text));
                if had_marked {
                    self.fire(InputEvent::Preedit {
                        text: String::new(),
                        cursor: None,
                    });
                }
            });
        }

        #[unsafe(method_id(selectedTextRange))]
        fn selected_text_range(&self) -> Option<Retained<UITextRange>> {
            guarded(
                || None,
                || {
                    let range = SelfDrawnRange::new(
                        self.mtm(),
                        self.ivars().selection_start.get() as NSInteger,
                        self.ivars().selection_end.get() as NSInteger,
                    );
                    Some(Retained::into_super(range))
                },
            )
        }

        #[unsafe(method(setSelectedTextRange:))]
        fn set_selected_text_range(&self, selected_range: Option<&UITextRange>) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let (start, end) = selected_range.map(range_of).unwrap_or((0, 0));
                let max = self.ivars().doc_len.get() as NSInteger;
                let start = start.clamp(0, max) as usize;
                let end = end.clamp(0, max) as usize;
                self.ivars().selection_start.set(start);
                self.ivars().selection_end.set(end);
            });
        }

        #[unsafe(method_id(markedTextRange))]
        fn marked_text_range(&self) -> Option<Retained<UITextRange>> {
            guarded(
                || None,
                || {
                    let len = self.ivars().marked_len.get() as NSInteger;
                    if len <= 0 {
                        return None;
                    }
                    let range = SelfDrawnRange::new(self.mtm(), 0, len);
                    Some(Retained::into_super(range))
                },
            )
        }

        #[unsafe(method_id(markedTextStyle))]
        fn marked_text_style(
            &self,
        ) -> Option<Retained<NSDictionary<NSAttributedStringKey, AnyObject>>> {
            None
        }

        #[unsafe(method(setMarkedTextStyle:))]
        fn set_marked_text_style(
            &self,
            _marked_text_style: Option<&NSDictionary<NSAttributedStringKey, AnyObject>>,
        ) {
        }

        #[unsafe(method(setMarkedText:selectedRange:))]
        fn set_marked_text_selected_range(
            &self,
            marked_text: Option<&NSString>,
            selected_range: NSRange,
        ) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let text = marked_text
                    .map(|text| text.to_string())
                    .unwrap_or_default();
                if text.is_empty() {
                    self.ivars().marked_len.set(0);
                    self.ivars().preedit.borrow_mut().clear();
                    self.fire(InputEvent::Preedit {
                        text: String::new(),
                        cursor: None,
                    });
                    return;
                }
                let len = text.encode_utf16().count();
                self.ivars().marked_len.set(len);
                *self.ivars().preedit.borrow_mut() = text.clone();
                self.fire(InputEvent::Preedit {
                    text,
                    cursor: Some(selected_range.location),
                });
            });
        }

        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                self.ivars().marked_len.set(0);
                self.ivars().preedit.borrow_mut().clear();
                self.fire(InputEvent::Preedit {
                    text: String::new(),
                    cursor: None,
                });
            });
        }

        #[unsafe(method_id(beginningOfDocument))]
        fn beginning_of_document(&self) -> Retained<UITextPosition> {
            let fallback = || {
                let position = SelfDrawnPosition::new(self.mtm(), 0);
                Retained::into_super(position)
            };
            guarded(fallback, || {
                let position = SelfDrawnPosition::new(self.mtm(), 0);
                Retained::into_super(position)
            })
        }

        #[unsafe(method_id(endOfDocument))]
        fn end_of_document(&self) -> Retained<UITextPosition> {
            let fallback = || {
                let position = SelfDrawnPosition::new(self.mtm(), 0);
                Retained::into_super(position)
            };
            guarded(fallback, || {
                let offset = self.ivars().doc_len.get() as NSInteger;
                let position = SelfDrawnPosition::new(self.mtm(), offset);
                Retained::into_super(position)
            })
        }

        #[unsafe(method_id(textRangeFromPosition:toPosition:))]
        fn text_range_from_position_to_position(
            &self,
            from: &UITextPosition,
            to: &UITextPosition,
        ) -> Option<Retained<UITextRange>> {
            guarded(
                || None,
                || {
                    let a = position_of(from);
                    let b = position_of(to);
                    let range = SelfDrawnRange::new(self.mtm(), a.min(b), a.max(b));
                    Some(Retained::into_super(range))
                },
            )
        }

        #[unsafe(method_id(positionFromPosition:offset:))]
        fn position_from_position_offset(
            &self,
            position: &UITextPosition,
            offset: NSInteger,
        ) -> Option<Retained<UITextPosition>> {
            guarded(
                || None,
                || {
                    let target = position_of(position).checked_add(offset)?;
                    let max = self.ivars().doc_len.get() as NSInteger;
                    if target < 0 || target > max {
                        return None;
                    }
                    let position = SelfDrawnPosition::new(self.mtm(), target);
                    Some(Retained::into_super(position))
                },
            )
        }

        #[unsafe(method_id(positionFromPosition:inDirection:offset:))]
        fn position_from_position_in_direction_offset(
            &self,
            position: &UITextPosition,
            direction: UITextLayoutDirection,
            offset: NSInteger,
        ) -> Option<Retained<UITextPosition>> {
            guarded(
                || None,
                || {
                    let signed = if direction == UITextLayoutDirection::Left
                        || direction == UITextLayoutDirection::Up
                    {
                        -offset
                    } else {
                        offset
                    };
                    let target = position_of(position).checked_add(signed)?;
                    let max = self.ivars().doc_len.get() as NSInteger;
                    if target < 0 || target > max {
                        return None;
                    }
                    let position = SelfDrawnPosition::new(self.mtm(), target);
                    Some(Retained::into_super(position))
                },
            )
        }

        #[unsafe(method(comparePosition:toPosition:))]
        fn compare_position_to_position(
            &self,
            position: &UITextPosition,
            other: &UITextPosition,
        ) -> NSComparisonResult {
            guarded(
                || NSComparisonResult::Same,
                || position_of(position).cmp(&position_of(other)).into(),
            )
        }

        #[unsafe(method(offsetFromPosition:toPosition:))]
        fn offset_from_position_to_position(
            &self,
            from: &UITextPosition,
            to_position: &UITextPosition,
        ) -> NSInteger {
            guarded(|| 0, || position_of(to_position) - position_of(from))
        }

        #[unsafe(method_id(inputDelegate))]
        fn input_delegate(&self) -> Option<Retained<ProtocolObject<dyn UITextInputDelegate>>> {
            crate::panic_guard::guard(|| self.ivars().input_delegate.try_borrow().ok()?.clone())
                .flatten()
        }

        #[unsafe(method(setInputDelegate:))]
        fn set_input_delegate(
            &self,
            input_delegate: Option<&ProtocolObject<dyn UITextInputDelegate>>,
        ) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let retained = input_delegate.and_then(|delegate| {
                    // SAFETY: `delegate` is a live Objective-C object during
                    // this setter; retaining it for the ivar increments its
                    // reference count.
                    unsafe {
                        Retained::retain(
                            delegate
                                as *const ProtocolObject<dyn UITextInputDelegate>
                                as *mut ProtocolObject<dyn UITextInputDelegate>,
                        )
                    }
                });
                *self.ivars().input_delegate.borrow_mut() = retained;
            });
        }

        #[unsafe(method_id(tokenizer))]
        fn tokenizer(&self) -> Retained<ProtocolObject<dyn UITextInputTokenizer>> {
            // `method_id` wraps the body, so keep the early return inside a
            // closure whose outer expression has the `Retained` type.
            let fallback = || {
                let tokenizer = self.make_tokenizer();
                ProtocolObject::from_retained(tokenizer)
            };
            guarded(fallback, || {
                (|| -> Retained<ProtocolObject<dyn UITextInputTokenizer>> {
                    if let Some(tokenizer) = self.ivars().tokenizer.borrow().as_ref() {
                        return ProtocolObject::from_retained(tokenizer.clone());
                    }
                    let tokenizer = self.make_tokenizer();
                    *self.ivars().tokenizer.borrow_mut() = Some(tokenizer.clone());
                    ProtocolObject::from_retained(tokenizer)
                })()
            })
        }

        #[unsafe(method_id(positionWithinRange:farthestInDirection:))]
        fn position_within_range_farthest_in_direction(
            &self,
            range: &UITextRange,
            direction: UITextLayoutDirection,
        ) -> Option<Retained<UITextPosition>> {
            guarded(
                || None,
                || {
                    let (start, end) = range_of(range);
                    let offset = if direction == UITextLayoutDirection::Left
                        || direction == UITextLayoutDirection::Up
                    {
                        start
                    } else {
                        end
                    };
                    let position = SelfDrawnPosition::new(self.mtm(), offset);
                    Some(Retained::into_super(position))
                },
            )
        }

        #[unsafe(method_id(characterRangeByExtendingPosition:inDirection:))]
        fn character_range_by_extending_position_in_direction(
            &self,
            position: &UITextPosition,
            _direction: UITextLayoutDirection,
        ) -> Option<Retained<UITextRange>> {
            guarded(
                || None,
                || {
                    let offset = position_of(position);
                    let range = SelfDrawnRange::new(self.mtm(), offset, offset);
                    Some(Retained::into_super(range))
                },
            )
        }

        #[unsafe(method(baseWritingDirectionForPosition:inDirection:))]
        fn base_writing_direction_for_position_in_direction(
            &self,
            _position: &UITextPosition,
            _direction: UITextStorageDirection,
        ) -> NSWritingDirection {
            NSWritingDirection::LeftToRight
        }

        #[unsafe(method(setBaseWritingDirection:forRange:))]
        fn set_base_writing_direction_for_range(
            &self,
            _writing_direction: NSWritingDirection,
            _range: &UITextRange,
        ) {
        }

        #[unsafe(method(firstRectForRange:))]
        fn first_rect_for_range(&self, _range: &UITextRange) -> CGRect {
            let _retained_self = support::retain_receiver(self);
            guarded(
                || CGRect::new(CGPoint::new(4.0, 4.0), CGSize::new(1.0, 18.0)),
                || {
                    let bounds = self.bounds();
                    let y = (bounds.size.height - 22.0).max(4.0);
                    let local = CGRect::new(CGPoint::new(4.0, y), CGSize::new(1.0, 18.0));
                    // UIKit expects firstRectForRange in screen coordinates (for
                    // IME candidate placement); convert local -> window -> screen.
                    if let Some(window) = self.window() {
                        let in_window = self.convertRect_toView(local, None);
                        window.convertRect_toWindow(in_window, None)
                    } else {
                        local
                    }
                },
            )
        }

        #[unsafe(method(caretRectForPosition:))]
        fn caret_rect_for_position(&self, _position: &UITextPosition) -> CGRect {
            guarded(
                || CGRect::new(CGPoint::ZERO, CGSize::ZERO),
                || CGRect::new(CGPoint::new(4.0, 4.0), CGSize::new(1.0, 18.0)),
            )
        }

        #[unsafe(method_id(selectionRectsForRange:))]
        fn selection_rects_for_range(
            &self,
            _range: &UITextRange,
        ) -> Retained<NSArray<UITextSelectionRect>> {
            let fallback = || {
                let empty: Retained<NSArray<UITextSelectionRect>> = NSArray::from_slice(&[]);
                empty
            };
            guarded(fallback, || {
                let empty: Retained<NSArray<UITextSelectionRect>> = NSArray::from_slice(&[]);
                empty
            })
        }

        #[unsafe(method_id(closestPositionToPoint:))]
        fn closest_position_to_point(
            &self,
            point: CGPoint,
        ) -> Option<Retained<UITextPosition>> {
            guarded(
                || None,
                || {
                    let max = self.ivars().doc_len.get() as NSInteger;
                    let offset = ((point.x.max(0.0) / 8.0).round() as NSInteger).clamp(0, max);
                    let position = SelfDrawnPosition::new(self.mtm(), offset);
                    Some(Retained::into_super(position))
                },
            )
        }

        #[unsafe(method_id(closestPositionToPoint:withinRange:))]
        fn closest_position_to_point_within_range(
            &self,
            point: CGPoint,
            range: &UITextRange,
        ) -> Option<Retained<UITextPosition>> {
            guarded(
                || None,
                || {
                    let (start, end) = range_of(range);
                    let offset = ((point.x.max(0.0) / 8.0).round() as NSInteger)
                        .clamp(start.min(end), end.max(start));
                    let position = SelfDrawnPosition::new(self.mtm(), offset);
                    Some(Retained::into_super(position))
                },
            )
        }

        #[unsafe(method_id(characterRangeAtPoint:))]
        fn character_range_at_point(&self, _point: CGPoint) -> Option<Retained<UITextRange>> {
            None
        }
    }

    unsafe impl NSObjectProtocol for SelfDrawnView {}
    unsafe impl UITextInputTraits for SelfDrawnView {}
);

/// Small helper for value-returning native callbacks: catch panics and return
/// a caller-supplied fallback instead of unwinding through Objective-C.
fn guarded<R>(fallback: impl FnOnce() -> R, f: impl FnOnce() -> R) -> R {
    support::guard_callback_value(fallback, f)
}

fn find_touch(touches: &NSSet<UITouch>, pointer: usize) -> Option<Retained<UITouch>> {
    let list = touches.allObjects();
    for index in 0..list.count() {
        let touch = list.objectAtIndex(index);
        if &*touch as *const UITouch as usize == pointer {
            return Some(touch);
        }
    }
    None
}

impl SelfDrawnView {
    fn new(mtm: MainThreadMarker, backend: *mut IosBackend, id: EltId) -> Retained<Self> {
        let this = mtm
            .alloc::<Self>()
            .set_ivars(SelfDrawnIvars::new(backend, id));
        unsafe {
            msg_send![
                super(this),
                initWithFrame: CGRect::new(CGPoint::ZERO, CGSize::ZERO)
            ]
        }
    }

    fn make_tokenizer(&self) -> Retained<UITextInputStringTokenizer> {
        // SAFETY: `self` is a live `UIView`/`UIResponder` on the main thread
        // and implements `UITextInput`; the built-in tokenizer only holds a
        // reference back to the text input view.
        let responder = unsafe { &*(self as *const Self as *const UIResponder) };
        // SAFETY: main-thread initializer with a live `UITextInput` responder.
        unsafe {
            UITextInputStringTokenizer::initWithTextInput(
                self.mtm().alloc::<UITextInputStringTokenizer>(),
                responder,
            )
        }
    }

    fn fire(&self, event: InputEvent) {
        self.ivars().with(|backend, id| {
            backend.fire_event(id, Event::Input(event));
        });
    }

    fn fire_key(&self, key: Key, modifiers: InputModifiers, text: String, repeat: bool) {
        self.fire(InputEvent::Key(KeyEvent {
            key,
            modifiers,
            text,
            repeat,
        }));
    }

    fn finish_touch(&self, touches: &NSSet<UITouch>) {
        let active = self.ivars().active_touch.get();
        if active == 0 {
            return;
        }
        let Some(touch) = find_touch(touches, active) else {
            return;
        };
        self.ivars().active_touch.set(0);
        let point = touch.locationInView(Some(self));
        let x = point.x.round() as i32;
        let y = point.y.round() as i32;
        self.fire(InputEvent::MouseUp {
            x,
            y,
            button: MouseButton::Left,
        });
    }
}

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    forget(id);
    let mtm = backend.mtm();
    let view = SelfDrawnView::new(mtm, backend as *mut IosBackend, id);
    view.setContentMode(UIViewContentMode::Redraw);
    view.setOpaque(false);
    view.setMultipleTouchEnabled(false);

    // SAFETY: `view` is the gesture target and is retained by the backend for
    // its whole lifetime; it implements `handleTwoFingerPan:` on the main
    // thread, and the recognizer does not retain its target.
    let pan = unsafe {
        UIPanGestureRecognizer::initWithTarget_action(
            mtm.alloc::<UIPanGestureRecognizer>(),
            Some(&view),
            Some(sel!(handleTwoFingerPan:)),
        )
    };
    pan.setMinimumNumberOfTouches(2);
    pan.setMaximumNumberOfTouches(2);
    pan.setCancelsTouchesInView(true);
    view.addGestureRecognizer(&pan);

    // Install the built-in tokenizer eagerly while the view is fully alive.
    let tokenizer = view.make_tokenizer();
    *view.ivars().tokenizer.borrow_mut() = Some(tokenizer);

    parent.addSubview(&view);
    Retained::into_super(view)
}

pub(super) fn apply(
    _backend: &mut IosBackend,
    id: EltId,
    view: &UIView,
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
                        } else if let Some(ui_image) = make_ui_image(image) {
                            images.insert(key, CachedImage { image: ui_image });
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
            view.setNeedsDisplay();
            true
        }
        _ => false,
    }
}

pub(super) fn query(
    _backend: &IosBackend,
    _id: EltId,
    _view: &UIView,
    _what: QueryKind,
) -> Option<(i32, i32)> {
    None
}

fn modifiers_of(flags: UIKeyModifierFlags) -> InputModifiers {
    InputModifiers {
        ctrl: flags.contains(UIKeyModifierFlags::Control),
        shift: flags.contains(UIKeyModifierFlags::Shift),
        alt: flags.contains(UIKeyModifierFlags::Alternate),
        meta: flags.contains(UIKeyModifierFlags::Command),
    }
}

fn named_key(code: UIKeyboardHIDUsage) -> Option<Key> {
    if code == UIKeyboardHIDUsage::KeyboardReturnOrEnter || code == UIKeyboardHIDUsage::KeypadEnter
    {
        Some(Key::Enter)
    } else if code == UIKeyboardHIDUsage::KeyboardTab {
        Some(Key::Tab)
    } else if code == UIKeyboardHIDUsage::KeyboardDeleteOrBackspace {
        Some(Key::Backspace)
    } else if code == UIKeyboardHIDUsage::KeyboardDeleteForward {
        Some(Key::Delete)
    } else if code == UIKeyboardHIDUsage::KeyboardEscape {
        Some(Key::Escape)
    } else if code == UIKeyboardHIDUsage::KeyboardLeftArrow {
        Some(Key::Left)
    } else if code == UIKeyboardHIDUsage::KeyboardRightArrow {
        Some(Key::Right)
    } else if code == UIKeyboardHIDUsage::KeyboardDownArrow {
        Some(Key::Down)
    } else if code == UIKeyboardHIDUsage::KeyboardUpArrow {
        Some(Key::Up)
    } else if code == UIKeyboardHIDUsage::KeyboardHome {
        Some(Key::Home)
    } else if code == UIKeyboardHIDUsage::KeyboardEnd {
        Some(Key::End)
    } else if code == UIKeyboardHIDUsage::KeyboardPageUp {
        Some(Key::PageUp)
    } else if code == UIKeyboardHIDUsage::KeyboardPageDown {
        Some(Key::PageDown)
    } else if code == UIKeyboardHIDUsage::KeyboardInsert {
        Some(Key::Insert)
    } else if code == UIKeyboardHIDUsage::KeyboardF1 {
        Some(Key::F1)
    } else if code == UIKeyboardHIDUsage::KeyboardF2 {
        Some(Key::F2)
    } else if code == UIKeyboardHIDUsage::KeyboardF3 {
        Some(Key::F3)
    } else if code == UIKeyboardHIDUsage::KeyboardF4 {
        Some(Key::F4)
    } else if code == UIKeyboardHIDUsage::KeyboardF5 {
        Some(Key::F5)
    } else if code == UIKeyboardHIDUsage::KeyboardF6 {
        Some(Key::F6)
    } else if code == UIKeyboardHIDUsage::KeyboardF7 {
        Some(Key::F7)
    } else if code == UIKeyboardHIDUsage::KeyboardF8 {
        Some(Key::F8)
    } else if code == UIKeyboardHIDUsage::KeyboardF9 {
        Some(Key::F9)
    } else if code == UIKeyboardHIDUsage::KeyboardF10 {
        Some(Key::F10)
    } else if code == UIKeyboardHIDUsage::KeyboardF11 {
        Some(Key::F11)
    } else if code == UIKeyboardHIDUsage::KeyboardF12 {
        Some(Key::F12)
    } else {
        None
    }
}

fn draw_canvas(canvas: &CanvasState, theme: &crate::theme::Theme) {
    let width = canvas.width.max(0);
    let height = canvas.height.max(0);
    let bounds = CGRect::new(
        CGPoint::new(0.0, 0.0),
        CGSize::new(width as CGFloat, height as CGFloat),
    );

    let context = UIGraphicsGetCurrentContext();
    let ctx = context.as_deref();

    let backdrop = support::ui_color(theme.palette.background);
    backdrop.setFill();
    UIBezierPath::bezierPathWithRect(bounds).fill();

    let mut clip_rects: Vec<CGRect> = Vec::new();
    let mut stroke = support::ui_color(theme.palette.foreground);
    let mut fill = support::ui_color(theme.palette.background);
    let mut stroke_width = 1.0f64;
    let mut current_font = UIFont::systemFontOfSize(12.0);
    let mut current_underline = false;

    for command in &canvas.commands {
        match command {
            DrawCommand::Clear(color) => {
                let color = support::ui_color(*color);
                fill_rect_ignoring_canvas_clip(ctx, bounds, &color, &clip_rects);
            }
            DrawCommand::SetColor(color) => stroke = support::ui_color(*color),
            DrawCommand::SetFill(color) => fill = support::ui_color(*color),
            DrawCommand::SetStrokeWidth(width) => stroke_width = (*width).max(1) as f64,
            DrawCommand::Line { x1, y1, x2, y2 } => {
                let path = UIBezierPath::bezierPath();
                path.setLineWidth(stroke_width);
                path.moveToPoint(CGPoint::new(*x1 as CGFloat, *y1 as CGFloat));
                path.addLineToPoint(CGPoint::new(*x2 as CGFloat, *y2 as CGFloat));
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
                    UIBezierPath::bezierPathWithRect(rect).fill();
                } else {
                    let path = UIBezierPath::bezierPathWithRect(rect);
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
                let path = UIBezierPath::bezierPathWithOvalInRect(rect(*x, *y, *w, *h));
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
                let radius = (*radius).max(0) as CGFloat;
                let path = UIBezierPath::bezierPathWithRoundedRect_cornerRadius(
                    rect(*x, *y, *w, *h),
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
                    CGRect::new(CGPoint::ZERO, CGSize::ZERO)
                } else {
                    rect(*x, *y, *w, *h)
                };
                if let Some(ctx) = ctx {
                    CGContext::save_g_state(Some(ctx));
                    CGContext::clip_to_rect(Some(ctx), clip_rect);
                }
                clip_rects.push(clip_rect);
            }
            DrawCommand::PopClip => {
                if clip_rects.pop().is_some() {
                    if let Some(ctx) = ctx {
                        CGContext::restore_g_state(Some(ctx));
                    }
                }
            }
            DrawCommand::Image { image, x, y, w, h } => {
                if let Some(cached) = canvas.images.get(&image.cache_key()) {
                    draw_ui_image(&cached.image, ctx, *x, *y, *w, *h);
                }
            }
            DrawCommand::SetFont(font) => {
                current_underline = font.underline;
                current_font = canvas_font(font);
            }
            DrawCommand::Text { x, y, text } => {
                let font = current_font.clone();
                // SAFETY: the attribute keys are immutable UIKit constants and
                // the dictionary keeps the live font/color objects alive.
                let font_key: &NSAttributedStringKey = unsafe { NSFontAttributeName };
                let color_key: &NSAttributedStringKey = unsafe { NSForegroundColorAttributeName };
                let attributes: Retained<NSDictionary<NSAttributedStringKey, AnyObject>> = unsafe {
                    NSDictionary::from_slices(
                        &[font_key, color_key],
                        &[support::as_object(&*font), support::as_object(&*stroke)],
                    )
                };
                let string = NSString::from_str(text);
                // SAFETY: `drawAtPoint:withAttributes:` runs on the main thread
                // in the current UIKit drawing context with well-typed
                // attributes; UIKit's `y` grows downward, while the canvas
                // treats `y` as the baseline like Qt.
                let ascent = unsafe { font.ascender() };
                unsafe {
                    string.drawAtPoint_withAttributes(
                        CGPoint::new(*x as CGFloat, *y as CGFloat - ascent),
                        Some(&attributes),
                    );
                }
                if current_underline {
                    // SAFETY: measuring the text with the same valid attributes.
                    let size = unsafe { string.sizeWithAttributes(Some(&attributes)) };
                    let path = UIBezierPath::bezierPath();
                    path.setLineWidth(1.0);
                    let uy = *y as CGFloat + 2.0;
                    path.moveToPoint(CGPoint::new(*x as CGFloat, uy));
                    path.addLineToPoint(CGPoint::new(*x as CGFloat + size.width, uy));
                    stroke.setStroke();
                    path.stroke();
                }
            }
        }
    }
    while clip_rects.pop().is_some() {
        if let Some(ctx) = ctx {
            CGContext::restore_g_state(Some(ctx));
        }
    }
}

/// Fill the whole canvas while unwinding only the canvas' own clip stack.
fn fill_rect_ignoring_canvas_clip(
    ctx: Option<&CGContext>,
    bounds: CGRect,
    color: &UIColor,
    clip_rects: &[CGRect],
) {
    let Some(ctx) = ctx else {
        return;
    };
    for _ in 0..clip_rects.len() {
        CGContext::restore_g_state(Some(ctx));
    }
    color.setFill();
    UIBezierPath::bezierPathWithRect(bounds).fill();
    for clip_rect in clip_rects {
        CGContext::save_g_state(Some(ctx));
        CGContext::clip_to_rect(Some(ctx), *clip_rect);
    }
}

fn make_ui_image(image: &RgbaImage) -> Option<Retained<UIImage>> {
    if image.is_empty() {
        return None;
    }
    let width = image.width() as usize;
    let height = image.height() as usize;
    let mut premultiplied = vec![0u8; width.checked_mul(height)?.checked_mul(4)?];
    for (source, dest) in image
        .rgba()
        .chunks_exact(4)
        .zip(premultiplied.chunks_exact_mut(4))
    {
        let alpha = source[3] as u32;
        dest[0] = ((source[0] as u32 * alpha + 127) / 255) as u8;
        dest[1] = ((source[1] as u32 * alpha + 127) / 255) as u8;
        dest[2] = ((source[2] as u32 * alpha + 127) / 255) as u8;
        dest[3] = source[3];
    }
    let color_space = CGColorSpace::new_device_rgb()?;
    let bitmap_info = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
    // SAFETY: a null data pointer makes CoreGraphics allocate and own a
    // premultiplied RGBA buffer of the requested size; the color space and
    // dimensions are valid.
    let context = unsafe {
        CGBitmapContextCreate(
            ptr::null_mut(),
            width,
            height,
            8,
            width * 4,
            Some(&*color_space),
            bitmap_info,
        )
    }?;
    let data = CGBitmapContextGetData(Some(&*context)) as *mut u8;
    if data.is_null() {
        return None;
    }
    // SAFETY: CoreGraphics allocated `width * height * 4` bytes; copying the
    // premultiplied pixels into that live buffer is in bounds.
    unsafe {
        ptr::copy_nonoverlapping(premultiplied.as_ptr(), data, premultiplied.len());
    }
    let cg_image = CGBitmapContextCreateImage(Some(&*context))?;
    Some(UIImage::imageWithCGImage(&*cg_image))
}

fn draw_ui_image(
    image: &Retained<UIImage>,
    ctx: Option<&CGContext>,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) {
    if w <= 0 || h <= 0 {
        return;
    }
    if let Some(ctx) = ctx {
        CGContext::save_g_state(Some(ctx));
        CGContext::set_interpolation_quality(Some(ctx), CGInterpolationQuality::High);
    }
    image.drawInRect(rect(x, y, w, h));
    if let Some(ctx) = ctx {
        CGContext::restore_g_state(Some(ctx));
    }
}

/// Build a UIKit font from a canvas font description.
fn canvas_font(font: &FontSpec) -> Retained<UIFont> {
    let size = if font.size > 0 { font.size } else { 12 } as CGFloat;
    let family = font.family.trim();
    let generic = family.is_empty()
        || family.eq_ignore_ascii_case("sans-serif")
        || family.eq_ignore_ascii_case("system-ui")
        || family.eq_ignore_ascii_case("system");
    let base = if family.eq_ignore_ascii_case("monospace") {
        // SAFETY: these are immutable UIKit system constants.
        let weight = if font.bold {
            unsafe { UIFontWeightBold }
        } else {
            unsafe { UIFontWeightRegular }
        };
        UIFont::monospacedSystemFontOfSize_weight(size, weight)
    } else if !generic {
        UIFont::fontWithName_size(&support::ns_string(family), size)
            .unwrap_or_else(|| UIFont::systemFontOfSize(size))
    } else {
        UIFont::systemFontOfSize(size)
    };
    if !font.bold && !font.italic {
        return base;
    }
    let mut traits = UIFontDescriptorSymbolicTraits::empty();
    if font.bold {
        traits |= UIFontDescriptorSymbolicTraits::TraitBold;
    }
    if font.italic {
        traits |= UIFontDescriptorSymbolicTraits::TraitItalic;
    }
    // SAFETY: main-thread UIFont accessor; descriptor and styled font are
    // immutable Foundation/UIKit objects.
    let descriptor = unsafe { base.fontDescriptor() };
    if let Some(styled) = descriptor.fontDescriptorWithSymbolicTraits(traits) {
        return UIFont::fontWithDescriptor_size(&styled, size);
    }
    if font.bold {
        UIFont::boldSystemFontOfSize(size)
    } else {
        UIFont::italicSystemFontOfSize(size)
    }
}

fn rect(x: i32, y: i32, width: i32, height: i32) -> CGRect {
    CGRect::new(
        CGPoint::new(x as CGFloat, y as CGFloat),
        CGSize::new(width.max(0) as CGFloat, height.max(0) as CGFloat),
    )
}
