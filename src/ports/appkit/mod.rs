//! AppKit ("Cocoa") native backend for rsfusion.
//!
//! The shape is the same as the Qt5 port: every widget is a native `NSView`
//! and all of them are siblings under the window's content view (a flat
//! hierarchy — the layout pass hands out window-absolute rectangles), so the
//! port only has to move native views around. The one exception is
//! `<Splitter>`: an `NSSplitView` must own its panes, so its direct children
//! are reparented into it and their layout rectangles become divider
//! positions instead of frames (see `widgets::splitter`). AppKit's coordinate
//! space is bottom-left, so [`support::ns_rect`] flips `y` against the content
//! view's height on the way in; nothing above this module knows about that.
//!
//! Threading: AppKit is main-thread-only. [`Services::wake`] hops to the main
//! queue with `dispatch_async_f`, and native callbacks (target/action, text
//! field and window delegates) re-enter the installed event handler through a
//! raw pointer, exactly like the Qt5 port, so a modal
//! `runModalForWindow:` loop can keep dispatching while the outer call is
//! still on the stack.
//!
//! Retina: layout is in points, as AppKit and Qt both define them, so none of
//! the geometry below is scaled. `backingScaleFactor` only matters to code
//! that allocates its own pixel buffers — see [`crate::canvas`] consumers.

mod chrome;
mod dialogs;
mod support;
mod targets;
mod widgets;

use crate::menu::MenuItem;
use crate::ports::{Backend, MsgBoxKind, Services};
use crate::tree::{EltId, Event, EventKind, InboundUpdate, OutboundUpdate, WidgetKind};
use crate::types::*;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{MainThreadMarker, Message};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

extern "C" {
    /// The main dispatch queue. `dispatch_get_main_queue()` is an inline C
    /// function in `<dispatch/dispatch.h>`, so the symbol it stands for is the
    /// queue itself.
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(queue: *mut c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_after_f(
        when: u64,
        queue: *mut c_void,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
    fn dispatch_time(when: u64, delta: i64) -> u64;
}

/// The cross-thread half of `wake()`.
///
/// `backend` is an `Option<usize>` rather than a raw pointer so the waker can
/// be `Send + Sync`. It is cleared in `Drop`, which is what stops a queued
/// wake-up from touching a backend that is already gone.
struct WakeState {
    pending: AtomicBool,
    backend: Mutex<usize>,
}

/// One open window: the native window, the content view its widgets are
/// parented to, and whether it has been put on screen yet. Before that the
/// layout falls back to the declared size.
struct WindowEntry {
    window: Retained<NSWindow>,
    content: Retained<NSView>,
    on_screen: bool,
}

pub struct AppKitBackend {
    app: Retained<NSApplication>,
    mtm: MainThreadMarker,
    main_window: Retained<NSWindow>,
    main_content: Retained<NSView>,
    main_registered: bool,
    windows: HashMap<EltId, WindowEntry>,
    /// Window nodes from the main window outwards, one entry per open dialog.
    /// New widgets are parented to the top entry, and `exec_modal`/`end_modal`
    /// act on it, so nested dialogs unwind in order.
    window_stack: Vec<EltId>,
    widgets: HashMap<EltId, Retained<NSView>>,
    kinds: HashMap<EltId, WidgetKind>,
    /// Last text sent to each widget. An unchanged `setStringValue` moves the
    /// caret to the end, so text fields compare against this before writing.
    texts: HashMap<EltId, String>,
    /// Widget-scoped shortcut bindings keyed by target node.
    widget_shortcuts: HashMap<EltId, Vec<crate::shortcut::Shortcut>>,
    /// Native target/delegate objects, kept alive for as long as the widget
    /// exists: `target` and `delegate` are weak properties.
    targets: HashMap<EltId, Vec<Retained<AnyObject>>>,
    /// The node each retained target belongs to, keyed by its address. Native
    /// callbacks only get the object, not the element id.
    object_ids: HashMap<usize, EltId>,
    event_handler: Option<Box<dyn FnMut(&mut AppKitBackend, EltId, Event)>>,
    pending_outbound: Vec<OutboundUpdate>,
    /// Set while a programmatic text write runs, so the field's delegate does
    /// not report the echo back as a user edit.
    suppress_echo: bool,
    /// An explicit `focus` request waiting for its window to be shown.
    pending_focus: Option<EltId>,
    wake_state: Arc<WakeState>,
    root_id: Option<EltId>,
    quitting: bool,
    /// The window each widget belongs to, so a content-height change can be
    /// applied to the views in that window only.
    window_of: HashMap<EltId, EltId>,
    /// Last window-absolute layout rectangle written for each widget and the
    /// content height it was flipped against. `Rect`s are top-left based while
    /// AppKit frames are bottom-left, so an unchanged rectangle still needs a
    /// new frame when its window's height changes.
    applied_geometry: HashMap<EltId, (EltId, Rect, f64)>,
}

fn appkit_palette() -> Option<crate::theme::Palette> {
    fn rgba_of(color: Retained<NSColor>) -> Option<(f64, f64, f64, f64)> {
        let srgb = color.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
        let (mut r, mut g, mut b, mut a) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        unsafe {
            srgb.getRed_green_blue_alpha(&mut r, &mut g, &mut b, &mut a);
        }
        Some((r, g, b, a))
    }
    fn byte(v: f64) -> u8 {
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    }
    fn color_of(color: Retained<NSColor>, backdrop: (f64, f64, f64)) -> Option<Color> {
        let (r, g, b, a) = rgba_of(color)?;
        let a = a.clamp(0.0, 1.0);
        let blend = |fg: f64, bg: f64| byte(fg * a + bg * (1.0 - a));
        Some(Color::Custom(
            blend(r, backdrop.0),
            blend(g, backdrop.1),
            blend(b, backdrop.2),
        ))
    }
    // Resolve the opaque window backdrop first so translucent dynamic AppKit
    // colors (separatorColor, secondaryLabelColor, labelColor) are composited
    // over it instead of having their alpha discarded. Discarding alpha turns
    // the ~10%-black light-mode separator into opaque black, which makes the
    // app misclassify normal Aqua as a high-contrast theme.
    let (bg_r, bg_g, bg_b, bg_a) = rgba_of(NSColor::windowBackgroundColor())?;
    let bg_a = bg_a.clamp(0.0, 1.0);
    let backdrop = (
        bg_r * bg_a + (1.0 - bg_a),
        bg_g * bg_a + (1.0 - bg_a),
        bg_b * bg_a + (1.0 - bg_a),
    );
    let background = Color::Custom(byte(backdrop.0), byte(backdrop.1), byte(backdrop.2));
    Some(crate::theme::Palette {
        foreground: color_of(NSColor::labelColor(), backdrop)?,
        background,
        surface: color_of(NSColor::textBackgroundColor(), backdrop)?,
        border: color_of(NSColor::separatorColor(), backdrop)?,
        muted_foreground: color_of(NSColor::secondaryLabelColor(), backdrop)?,
        accent: color_of(NSColor::controlAccentColor(), backdrop)?,
        selection: color_of(NSColor::selectedTextBackgroundColor(), backdrop)?,
        link: color_of(NSColor::linkColor(), backdrop)?,
        error: color_of(NSColor::systemRedColor(), backdrop)?,
        success: color_of(NSColor::systemGreenColor(), backdrop)?,
    })
}

fn appkit_measure_text(font: &crate::canvas::FontSpec, text: &str) -> (i32, i32) {
    widgets::measure_text_canvas(font, text)
}

fn appkit_font_metrics(font: &crate::canvas::FontSpec) -> crate::canvas::FontMetrics {
    widgets::font_metrics_canvas(font)
}

fn resolve_theme() -> crate::theme::Theme {
    let Some(mtm) = MainThreadMarker::new() else {
        return crate::theme::Theme::light();
    };
    let app = NSApplication::sharedApplication(mtm);
    let appearance = app.effectiveAppearance();
    let name = appearance.name().to_string();
    let dark = name.contains("Dark");
    let mut theme = if dark {
        crate::theme::Theme::dark()
    } else {
        crate::theme::Theme::light()
    };

    let result = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&result);
    let block: block2::RcBlock<dyn Fn()> = block2::RcBlock::new(move || {
        *slot.lock().expect("theme palette lock poisoned") = appkit_palette();
    });
    appearance.performAsCurrentDrawingAppearance(&block);
    if let Some(palette) = result.lock().expect("theme palette lock poisoned").take() {
        theme.palette = palette;
    }

    let system_font = NSFont::systemFontOfSize(NSFont::systemFontSize());
    let family = system_font
        .familyName()
        .map(|name| name.to_string())
        .unwrap_or_default();
    let size = system_font.pointSize().round().max(1.0) as i32;
    theme.ui_font = crate::canvas::FontSpec {
        family,
        size,
        bold: false,
        italic: false,
        underline: false,
    };
    theme.monospace_font = crate::canvas::FontSpec {
        family: "Menlo".to_string(),
        size,
        bold: false,
        italic: false,
        underline: false,
    };
    theme.dark = dark;
    theme
}

impl AppKitBackend {
    pub fn new() -> Self {
        let mtm =
            MainThreadMarker::new().expect("the AppKit backend must be created on the main thread");
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Regular);

        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                mtm.alloc(),
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(400.0, 300.0)),
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Miniaturizable
                    | NSWindowStyleMask::Resizable,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) };
        let content = window.contentView().expect("NSWindow has a content view");

        Self {
            app,
            mtm,
            main_window: window,
            main_content: content,
            main_registered: false,
            windows: HashMap::new(),
            window_stack: Vec::new(),
            widgets: HashMap::new(),
            kinds: HashMap::new(),
            texts: HashMap::new(),
            widget_shortcuts: HashMap::new(),
            targets: HashMap::new(),
            object_ids: HashMap::new(),
            event_handler: None,
            pending_outbound: Vec::new(),
            suppress_echo: false,
            pending_focus: None,
            wake_state: Arc::new(WakeState {
                pending: AtomicBool::new(false),
                backend: Mutex::new(0),
            }),
            root_id: None,
            quitting: false,
            window_of: HashMap::new(),
            applied_geometry: HashMap::new(),
        }
    }

    pub(crate) fn mtm(&self) -> MainThreadMarker {
        self.mtm
    }

    pub(crate) fn kind_of(&self, id: EltId) -> Option<WidgetKind> {
        self.kinds.get(&id).copied()
    }

    /// True while a programmatic text write runs. A text field's delegate uses
    /// this to ignore the change notification the write itself produces.
    pub(crate) fn is_echoing(&self) -> bool {
        self.suppress_echo
    }

    /// Keep a native target or delegate alive for `id` and teach the callback
    /// dispatcher which node it belongs to.
    pub(crate) fn retain_target<T: Message>(&mut self, id: EltId, obj: Retained<T>) {
        let ptr = Retained::as_ptr(&obj) as usize;
        self.object_ids.insert(ptr, id);
        let any: Retained<AnyObject> = unsafe { Retained::cast_unchecked(obj) };
        self.targets.entry(id).or_default().push(any);
    }

    /// The node a retained target belongs to, for callbacks that only carry
    /// the native object.
    pub(crate) fn id_of_target(&self, object: usize) -> Option<EltId> {
        self.object_ids.get(&object).copied()
    }

    /// Invoke the installed event handler.
    ///
    /// The handler is owned by `self` yet needs `&mut self` to push updates
    /// back, so it is called through a raw pointer rather than moved out. This
    /// has to stay re-entrant: `runModalForWindow:` dispatches every click and
    /// keystroke of the dialog from inside this call, and taking the handler
    /// out would silently drop them.
    pub fn fire_event(&mut self, id: EltId, event: Event) {
        let Some(handler) = self.event_handler.as_mut() else {
            return;
        };
        let handler: *mut Box<dyn FnMut(&mut AppKitBackend, EltId, Event)> = handler;
        unsafe { (*handler)(self, id, event) };
    }

    /// Fire `event` on the node whose native target `object` is.
    pub fn fire_target_event(&mut self, object: usize, event: Event) {
        if let Some(id) = self.id_of_target(object) {
            self.fire_event(id, event);
        }
    }

    fn native_parent(&self) -> Option<Retained<NSView>> {
        self.window_stack
            .last()
            .and_then(|id| self.windows.get(id))
            .map(|entry| entry.content.clone())
    }

    /// Make the native responder behind `id` the key window's first responder.
    /// Text areas and tables live inside an `NSScrollView`, and spin boxes wrap
    /// their editable field in a composite view, so unwrap to the view AppKit
    /// actually accepts as a responder.
    fn focus_widget(&mut self, id: EltId) {
        let Some(view) = self.widgets.get(&id).cloned() else {
            return;
        };
        let mut responder = view.clone();
        if let Some(scroll) = view.downcast_ref::<NSScrollView>() {
            if let Some(document) = scroll.documentView() {
                responder = document;
            }
        } else {
            let subviews = view.subviews();
            for index in 0..subviews.count() {
                let child = subviews.objectAtIndex(index);
                if child.downcast_ref::<NSTextField>().is_some() {
                    responder = child;
                    break;
                }
            }
        }
        if let Some(window) = responder.window() {
            let _ = window.makeFirstResponder(Some(&responder));
        }
    }

    /// Focus the widget named by the latest pending `focus` request when its
    /// native view exists. Returns whether a request was applied.
    fn apply_pending_focus(&mut self) -> bool {
        let Some(id) = self.pending_focus.take() else {
            return false;
        };
        if !self.widgets.contains_key(&id) {
            return false;
        }
        self.focus_widget(id);
        true
    }

    fn view_window_on_screen(&self, view: &NSView) -> bool {
        let Some(window) = view.window() else {
            return false;
        };
        let ptr = Retained::as_ptr(&window) as usize;
        self.windows
            .values()
            .any(|entry| entry.on_screen && Retained::as_ptr(&entry.window) as usize == ptr)
    }

    /// The height of the innermost window's content view, used to flip the
    /// top-left coordinates the layout emits into AppKit's bottom-left space.
    fn content_height(&self) -> f64 {
        self.window_stack
            .last()
            .and_then(|id| self.windows.get(id))
            .map(|entry| entry.content.bounds().size.height)
            .unwrap_or(0.0)
    }

    fn window_content_height(&self, window: EltId) -> f64 {
        self.windows
            .get(&window)
            .map(|entry| entry.content.bounds().size.height)
            .unwrap_or(0.0)
    }

    /// Re-flip every rectangle in the top window whose content height changed
    /// since it was last sent to AppKit. The layout is top-left based and
    /// omits unchanged rectangles, while AppKit frames are bottom-left: without
    /// this, top-anchored siblings keep frames computed against the old height
    /// (for example when the window manager clamps a newly shown window).
    fn refresh_stale_geometry(&mut self) {
        let Some(window) = self.window_stack.last().copied() else {
            return;
        };
        let height = self.window_content_height(window);
        let mut stale: Vec<(EltId, Rect)> = self
            .applied_geometry
            .iter()
            .filter_map(|(&id, &(owner, rect, applied_height))| {
                if owner != window || !self.widgets.contains_key(&id) {
                    return None;
                }
                ((applied_height - height).abs() > 0.5).then_some((id, rect))
            })
            .collect();
        if stale.is_empty() {
            return;
        }
        stale.sort_by_key(|(id, _)| id.raw());
        // Splitters first: their panes are positioned from the split view's
        // new frame, and pane geometry is consumed rather than set directly.
        widgets::refresh_splitter_frames(self);
        for (id, rect) in stale {
            self.apply_prop(id, PropKind::Geometry, PropValue::Rect(rect));
        }
        widgets::refresh_splitter_frames(self);
    }

    fn create_window(&mut self, id: EltId) {
        if self.main_registered {
            let window = unsafe {
                NSWindow::initWithContentRect_styleMask_backing_defer(
                    self.mtm.alloc(),
                    NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(320.0, 200.0)),
                    NSWindowStyleMask::Titled | NSWindowStyleMask::Resizable,
                    NSBackingStoreType::Buffered,
                    false,
                )
            };
            unsafe { window.setReleasedWhenClosed(false) };
            // Deliberately not shown here: the dialog's children arrive in
            // later updates, and `exec_modal` is what puts it on screen.
            window.center();
            let content = window.contentView().expect("dialog has a content view");
            self.windows.insert(
                id,
                WindowEntry {
                    window: window.clone(),
                    content: content.clone(),
                    on_screen: false,
                },
            );
            self.window_stack.push(id);
            self.kinds.insert(id, WidgetKind::Window);
            self.widgets.insert(id, content);
            self.window_of.insert(id, id);
            self.attach_window_delegate(id, &window);
        } else {
            self.main_registered = true;
            self.windows.insert(
                id,
                WindowEntry {
                    window: self.main_window.clone(),
                    content: self.main_content.clone(),
                    on_screen: false,
                },
            );
            self.window_stack.push(id);
            self.kinds.insert(id, WidgetKind::Window);
            self.widgets.insert(id, self.main_content.clone());
            self.window_of.insert(id, id);
            let window = self.main_window.clone();
            self.attach_window_delegate(id, &window);
        }
    }

    fn attach_window_delegate(&mut self, id: EltId, window: &NSWindow) {
        let delegate = targets::WindowDelegate::new(self.mtm, self as *mut Self, id);
        window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        self.retain_target(id, delegate);
    }

    fn create_widget(&mut self, id: EltId, parent: Option<EltId>, kind: WidgetKind) {
        if kind == WidgetKind::Window {
            widgets::create_window(self, id);
            return;
        }
        let Some(native_parent) = self.native_parent() else {
            return;
        };
        let view = widgets::create(self, id, &native_parent, kind);
        self.widgets.insert(id, view);
        self.kinds.insert(id, kind);
        if let Some(window) = parent
            .and_then(|parent| self.window_of.get(&parent).copied())
            .or_else(|| self.window_stack.last().copied())
        {
            self.window_of.insert(id, window);
        }

        // An `NSSplitView` has to own its panes; the flat hierarchy cannot
        // provide that. Reparent every direct logical child of a splitter.
        if let Some(parent) = parent {
            if self.kinds.get(&parent) == Some(&WidgetKind::Splitter) {
                widgets::adopt_splitter_child(self, parent, id);
            }
        }
    }

    fn destroy_widget(&mut self, id: EltId) {
        widgets::forget_splitter_widget(self, id);
        let was_window = self.kinds.get(&id) == Some(&WidgetKind::Window);
        if was_window {
            if let Some(entry) = self.windows.remove(&id) {
                entry.window.close();
            }
            self.window_stack.retain(|&entry| entry != id);
        }
        if let Some(view) = self.widgets.remove(&id) {
            widgets::forget_self_drawn_widget(&view);
            view.removeFromSuperview();
        }
        self.kinds.remove(&id);
        self.texts.remove(&id);
        self.widget_shortcuts.remove(&id);
        self.window_of.remove(&id);
        self.applied_geometry.remove(&id);
        if let Some(objects) = self.targets.remove(&id) {
            for object in objects {
                let ptr = Retained::as_ptr(&object) as usize;
                self.object_ids.remove(&ptr);
            }
        }
    }

    fn apply_prop(&mut self, id: EltId, prop: PropKind, value: PropValue) {
        let Some(kind) = self.kinds.get(&id).copied() else {
            return;
        };
        let Some(view) = self.widgets.get(&id).cloned() else {
            return;
        };

        if let (PropKind::Geometry, PropValue::Rect(rect)) = (&prop, &value) {
            if kind != WidgetKind::Window {
                if let Some(window) = self.window_of.get(&id).copied() {
                    self.applied_geometry
                        .insert(id, (window, *rect, self.window_content_height(window)));
                }
            }
            widgets::refresh_splitter_frames(self);
        }

        // A split view's panes are sized by `NSSplitView`, not by the layout:
        // their rectangles are window-absolute while their frames live in the
        // split view's coordinates. Turn the first complete set into divider
        // positions and consume the rest.
        if let (PropKind::Geometry, PropValue::Rect(rect)) = (&prop, &value) {
            if widgets::layout_splitter_pane(self, id, *rect) {
                return;
            }
        }

        // A pane hidden through `Visible` gives its space back to the rest of
        // the split and gets it back when it is shown. The shared handler below
        // still does the actual hiding: the splitter hook only changes which
        // panes take part in the division.
        if let (PropKind::Visible, PropValue::Bool(visible)) = (&prop, &value) {
            widgets::set_splitter_pane_visible(self, id, *visible);
        }

        // Each widget module consumes the props whose meaning is specific to
        // it; the shared match below covers the vocabulary every view shares.
        if widgets::apply(self, id, &view, prop, &value) {
            return;
        }

        match (&prop, &value) {
            (PropKind::Text, PropValue::Text(text)) => {
                let unchanged = self.texts.get(&id) == Some(text);
                self.texts.insert(id, text.clone());
                match kind {
                    WidgetKind::Button | WidgetKind::RadioButton | WidgetKind::CheckBox => {
                        if let Some(button) = view.downcast_ref::<NSButton>() {
                            button.setTitle(&support::ns_string(text));
                            if kind == WidgetKind::Button {
                                widgets::button::sync_image_position(button);
                            }
                        }
                    }
                    WidgetKind::Text | WidgetKind::Hyperlink | WidgetKind::Image => {
                        if let Some(label) = view.downcast_ref::<NSTextField>() {
                            label.setStringValue(&support::ns_string(text));
                        }
                    }
                    WidgetKind::TextField => {
                        // Writing the same text back into an editor would move
                        // the caret to the end mid-typing.
                        if unchanged {
                            return;
                        }
                        if let Some(field) = view.downcast_ref::<NSTextField>() {
                            self.suppress_echo = true;
                            field.setStringValue(&support::ns_string(text));
                            self.suppress_echo = false;
                        }
                    }
                    _ => {}
                }
            }
            (PropKind::Title, PropValue::Text(title)) => {
                if kind == WidgetKind::Window {
                    if let Some(entry) = self.windows.get(&id) {
                        entry.window.setTitle(&support::ns_string(title));
                    }
                }
            }
            (PropKind::Geometry, PropValue::Rect(rect)) => {
                if kind == WidgetKind::Window {
                    if let Some(entry) = self.windows.get(&id) {
                        entry.window.setContentSize(NSSize::new(
                            rect.width.max(0) as f64,
                            rect.height.max(0) as f64,
                        ));
                    }
                } else {
                    let frame = support::ns_rect(*rect, self.content_height());
                    view.setFrame(frame);
                }
            }
            (PropKind::MinimumSize, PropValue::Rect(rect)) => {
                if kind == WidgetKind::Window {
                    if let Some(entry) = self.windows.get(&id) {
                        entry.window.setContentMinSize(NSSize::new(
                            rect.width.max(0) as f64,
                            rect.height.max(0) as f64,
                        ));
                    }
                }
            }
            (PropKind::Enabled, PropValue::Bool(enabled)) => {
                if let Some(control) = view.downcast_ref::<NSControl>() {
                    control.setEnabled(*enabled);
                }
            }
            (PropKind::Visible, PropValue::Bool(visible)) => {
                view.setHidden(!visible);
            }
            (PropKind::Tooltip, PropValue::Text(text)) => {
                view.setToolTip(Some(&support::ns_string(text)));
            }
            (PropKind::Placeholder, PropValue::Text(text)) => {
                if let Some(field) = view.downcast_ref::<NSTextField>() {
                    field.setPlaceholderString(Some(&support::ns_string(text)));
                }
            }
            (PropKind::Focus, PropValue::Bool(focused)) => {
                if !matches!(
                    kind,
                    WidgetKind::Window | WidgetKind::Container | WidgetKind::Spacer
                ) {
                    if *focused {
                        if self.view_window_on_screen(&view) {
                            self.focus_widget(id);
                        } else {
                            self.pending_focus = Some(id);
                        }
                    } else if self.pending_focus == Some(id) {
                        self.pending_focus = None;
                    }
                }
            }
            _ => {}
        }
    }

    fn window_id_of(&self, ptr: usize) -> Option<EltId> {
        self.windows
            .iter()
            .find(|(_, entry)| Retained::as_ptr(&entry.window) as usize == ptr)
            .map(|(id, _)| *id)
    }

    /// `windowDidResize:` — the layout re-runs on any event, so all this has to
    /// do is tell the runner that the client area changed.
    pub(crate) fn on_window_resize(&mut self, window: usize) {
        if let Some(id) = self.window_id_of(window) {
            self.fire_event(id, Event::Resized);
        }
    }

    /// `windowWillClose:` — closing the main window quits, like `QApplication`
    /// does when its last window goes away.
    pub(crate) fn on_window_close(&mut self, window: usize) {
        if let Some(id) = self.window_id_of(window) {
            if self.window_stack.first() == Some(&id) {
                self.quit();
            }
        }
    }

    fn on_wake(&mut self) {
        if let Some(root) = self.root_id {
            self.fire_event(root, Event::Tick);
        }
    }

    fn post_wake(&self) {
        let state = Arc::clone(&self.wake_state);
        let context = Arc::into_raw(state) as *mut c_void;
        let queue = unsafe { &_dispatch_main_q as *const c_void as *mut c_void };
        unsafe { dispatch_async_f(queue, context, wake_trampoline) };
    }
}

/// One pending screenshot request, owned by the main-queue timer that fires it.
struct SnapshotRequest {
    backend: *mut AppKitBackend,
    path: PathBuf,
}

/// Takes the capture and stops the loop, so `NSApplication::run` returns and
/// the process can exit.
extern "C" fn snapshot_trampoline(context: *mut c_void) {
    let request = unsafe { Box::from_raw(context as *mut SnapshotRequest) };
    let backend = unsafe { &mut *request.backend };
    backend.write_snapshot(&request.path);
    backend.app.stop(None);
}

/// Runs on the main queue. Rebuilds the `Arc` the sender leaked into the
/// dispatch context and hands the wake-up to the backend, if it is still alive.
extern "C" fn wake_trampoline(context: *mut c_void) {
    let state = unsafe { Arc::from_raw(context as *const WakeState) };
    state.pending.store(false, Ordering::SeqCst);
    let backend = *state.backend.lock().expect("wake mutex poisoned");
    if backend != 0 {
        unsafe { (*(backend as *mut AppKitBackend)).on_wake() };
    }
}

impl Drop for AppKitBackend {
    fn drop(&mut self) {
        // Detach every native view from this backend before its storage goes
        // away; AppKit can still deliver draw/input callbacks while the
        // window's view hierarchy is being torn down.
        for view in self.widgets.values() {
            widgets::forget_self_drawn_widget(view);
        }
        widgets::clear_self_drawn();
        chrome::shortcuts::clear_backend();
        *self.wake_state.backend.lock().expect("wake mutex poisoned") = 0;
    }
}

impl Default for AppKitBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl Services for AppKitBackend {
    fn push_updates(&mut self, updates: Vec<InboundUpdate>) {
        self.refresh_stale_geometry();
        for update in updates {
            match update {
                InboundUpdate::Create { id, parent, kind } => {
                    if self.root_id.is_none() {
                        self.root_id = Some(id);
                    }
                    self.create_widget(id, parent, kind);
                }
                InboundUpdate::Destroy { id } => {
                    // Cell widgets belong to their table's side tables, which
                    // have to let go before the native views do.
                    widgets::forget_table_widget(self, id);
                    self.destroy_widget(id);
                }
                InboundUpdate::SetProp {
                    id,
                    prop: (kind, value),
                } => self.apply_prop(id, kind, value),
                InboundUpdate::SetCell {
                    table,
                    child,
                    row,
                    column,
                } => widgets::set_table_cell(self, table, child, row, column),
                InboundUpdate::SetShortcuts { id, shortcuts } => {
                    if shortcuts.is_empty() {
                        self.widget_shortcuts.remove(&id);
                    } else {
                        self.widget_shortcuts.insert(id, shortcuts);
                        chrome::shortcuts::ensure_installed(self);
                    }
                }
            }
        }
        // A window geometry update in this batch can change the content height
        // before the unchanged rectangles are processed.
        self.refresh_stale_geometry();
    }

    fn pull_updates(&mut self) -> Vec<OutboundUpdate> {
        std::mem::take(&mut self.pending_outbound)
    }

    fn process_events(&mut self) {
        // `NSApplication::run` owns the loop. This single-step entry point is
        // only meaningful to backends that poll; there is nothing to do here.
    }

    fn query(&self, id: EltId, what: QueryKind) -> (i32, i32) {
        let kind = self.kinds.get(&id).copied();
        let Some(view) = self.widgets.get(&id) else {
            return support::fallback_query(kind, what);
        };

        // A widget may know better than AppKit's generic measurement; the
        // scroll bar's axis, for one, is invisible to the native view.
        if let Some(size) = widgets::query(self, id, view, what) {
            return size;
        }

        if kind == Some(WidgetKind::Container) || kind == Some(WidgetKind::Window) {
            return (0, 0);
        }

        let fitting = view.fittingSize();
        let intrinsic = view.intrinsicContentSize();
        let (mut width, mut height) = match what {
            QueryKind::SizeHint => (fitting.width, fitting.height),
            QueryKind::MinSizeHint => (intrinsic.width, intrinsic.height),
        };
        // AppKit uses -1 for "no opinion on this axis".
        if width < 0.0 {
            width = fitting.width;
        }
        if height < 0.0 {
            height = fitting.height;
        }

        match kind {
            Some(
                WidgetKind::TextField
                | WidgetKind::SpinBox
                | WidgetKind::DoubleSpinBox
                | WidgetKind::DatePicker
                | WidgetKind::TimePicker,
            ) => {
                // An editable field reports no width at all: its fitting size
                // is (0, line height). Qt's hint is a fixed 150; keep that as
                // the size hint and a narrower floor for squeezing layouts.
                width = match what {
                    QueryKind::SizeHint => fitting.width.max(150.0),
                    QueryKind::MinSizeHint => 50.0,
                };
                if height <= 0.0 {
                    height = 22.0;
                }
            }
            Some(WidgetKind::Spacer) => return (0, 0),
            Some(WidgetKind::HLine) => return (0, 2),
            Some(WidgetKind::VLine) => return (2, 0),
            _ => {}
        }

        if width <= 0.0 && height <= 0.0 {
            return support::fallback_query(kind, what);
        }
        (width.round() as i32, height.round() as i32)
    }

    fn msgbox(&mut self, kind: MsgBoxKind, title: &str, msg: &str) {
        if in_snapshot_mode() {
            eprintln!("rsfusion: snapshot: msgbox {title}: {msg}");
            return;
        }
        let alert = NSAlert::new(self.mtm);
        alert.setMessageText(&support::ns_string(title));
        alert.setInformativeText(&support::ns_string(msg));
        alert.addButtonWithTitle(&support::ns_string("OK"));
        alert.setAlertStyle(match kind {
            MsgBoxKind::Info => NSAlertStyle::Informational,
            MsgBoxKind::Warning => NSAlertStyle::Warning,
            MsgBoxKind::Error => NSAlertStyle::Critical,
        });
        alert.runModal();
    }

    fn confirm(&mut self, title: &str, msg: &str) -> bool {
        if in_snapshot_mode() {
            eprintln!("rsfusion: snapshot: confirm {title}: {msg}");
            return false;
        }
        let alert = NSAlert::new(self.mtm);
        alert.setMessageText(&support::ns_string(title));
        alert.setInformativeText(&support::ns_string(msg));
        alert.addButtonWithTitle(&support::ns_string("OK"));
        alert.addButtonWithTitle(&support::ns_string("Cancel"));
        alert.runModal() == NSAlertFirstButtonReturn
    }

    fn open_file_dialog(&mut self, title: &str, filter: &str) -> Option<PathBuf> {
        dialogs::open_file(self, title, filter)
    }

    fn save_file_dialog(&mut self, title: &str, filter: &str) -> Option<PathBuf> {
        dialogs::save_file(self, title, filter)
    }

    fn pick_directory_dialog(&mut self, title: &str) -> Option<PathBuf> {
        dialogs::pick_directory(self, title)
    }

    fn set_clipboard_text(&mut self, text: &str) {
        dialogs::set_clipboard_text(text);
    }

    fn get_clipboard_text(&mut self) -> Option<String> {
        dialogs::get_clipboard_text()
    }

    fn show_context_menu(&mut self, items: &[MenuItem]) -> Option<usize> {
        dialogs::show_context_menu(self, items)
    }

    fn color_dialog(&mut self, initial: Color) -> Option<Color> {
        dialogs::color_dialog(self, initial)
    }

    fn font_dialog(&mut self, initial: Font) -> Option<Font> {
        dialogs::font_dialog(self, initial)
    }

    fn input_text(
        &mut self,
        title: &str,
        label: &str,
        initial: &str,
        password: bool,
    ) -> Option<String> {
        dialogs::input_text(self, title, label, initial, password)
    }

    fn input_int(
        &mut self,
        title: &str,
        label: &str,
        initial: i64,
        min: i64,
        max: i64,
        step: i64,
    ) -> Option<i64> {
        dialogs::input_int(self, title, label, initial, min, max, step)
    }

    fn input_double(
        &mut self,
        title: &str,
        label: &str,
        initial: f64,
        min: f64,
        max: f64,
        decimals: i32,
    ) -> Option<f64> {
        dialogs::input_double(self, title, label, initial, min, max, decimals)
    }

    fn input_item(
        &mut self,
        title: &str,
        label: &str,
        items: &[String],
        current: usize,
        editable: bool,
    ) -> Option<usize> {
        dialogs::input_item(self, title, label, items, current, editable)
    }

    fn progress_dialog_open(
        &mut self,
        title: &str,
        label: &str,
        min: i64,
        max: i64,
        cancelable: bool,
    ) -> u64 {
        dialogs::progress_open(self, title, label, min, max, cancelable)
    }

    fn progress_dialog_set_value(&mut self, id: u64, value: i64, label: &str) {
        dialogs::progress_set_value(id, value, label);
    }

    fn progress_dialog_cancelled(&self, id: u64) -> bool {
        dialogs::progress_cancelled(id)
    }

    fn progress_dialog_close(&mut self, id: u64) -> bool {
        dialogs::progress_close(id)
    }

    fn window_handle(&self) -> WindowHandle {
        WindowHandle(Retained::as_ptr(&self.main_window) as usize)
    }

    fn theme(&self) -> crate::theme::Theme {
        resolve_theme()
    }

    fn theme_refresher(&self) -> Option<fn() -> crate::theme::Theme> {
        Some(resolve_theme)
    }

    fn style_name(&self) -> String {
        let name = self.app.effectiveAppearance().name().to_string();
        if name.contains("Dark") {
            "dark-aqua".to_string()
        } else {
            "aqua".to_string()
        }
    }

    fn natural_button_size(
        &self,
        text: Option<&str>,
        _icon: Option<&str>,
        _icon_size: i32,
        _flat: bool,
    ) -> (i32, i32) {
        let button = unsafe {
            NSButton::buttonWithTitle_target_action(
                &support::ns_string(text.unwrap_or("")),
                None,
                None,
                self.mtm,
            )
        };
        let size = button.fittingSize();
        (size.width.round() as i32, size.height.round() as i32)
    }

    fn text_metrics_resolver(&self) -> Option<crate::canvas::TextMetricsResolver> {
        Some((appkit_measure_text, appkit_font_metrics))
    }

    fn measure_text(
        &self,
        font: &crate::canvas::FontSpec,
        text: &str,
    ) -> (i32, i32) {
        appkit_measure_text(font, text)
    }

    fn font_metrics(
        &self,
        font: &crate::canvas::FontSpec,
    ) -> crate::canvas::FontMetrics {
        appkit_font_metrics(font)
    }

    fn content_size(&self) -> Option<(i32, i32)> {
        let entry = self
            .window_stack
            .last()
            .and_then(|id| self.windows.get(id))?;
        if !entry.on_screen {
            return None;
        }
        let size = entry.content.bounds().size;
        let (width, height) = (size.width.round() as i32, size.height.round() as i32);
        (width > 0 && height > 0).then_some((width, height))
    }

    fn wake(&self) {
        if self.wake_state.pending.swap(true, Ordering::SeqCst) {
            return;
        }
        self.post_wake();
    }

    fn waker(&self) -> crate::mpsc::Waker {
        let state = Arc::clone(&self.wake_state);
        crate::mpsc::Waker::new(move || {
            // Coalesce a burst of sends into one main-queue hop: the single
            // Tick that follows drains the whole channel.
            if state.pending.swap(true, Ordering::SeqCst) {
                return;
            }
            let context = Arc::into_raw(Arc::clone(&state)) as *mut c_void;
            let queue = unsafe { &_dispatch_main_q as *const c_void as *mut c_void };
            unsafe { dispatch_async_f(queue, context, wake_trampoline) };
        })
    }

    fn exec_modal(&mut self, id: EltId) -> bool {
        let Some(entry) = self.windows.get_mut(&id) else {
            return false;
        };
        if in_snapshot_mode() {
            // A modal loop would never be dismissed by the harness; leave the
            // dialog unshown so the run can still be captured and exit.
            eprintln!("rsfusion: snapshot: exec_modal skipped");
            return false;
        }
        // From here on the real size is the one to lay out in: a re-layout
        // during the modal loop must not fall back to the declared size.
        entry.on_screen = true;
        let window = entry.window.clone();
        window.makeKeyAndOrderFront(None);
        self.apply_pending_focus();
        self.app.runModalForWindow(&window) == NSModalResponseOK
    }

    fn end_modal(&mut self, accept: bool) {
        let code = if accept {
            NSModalResponseOK
        } else {
            NSModalResponseCancel
        };
        self.app.stopModalWithCode(code);
    }

    fn install_shortcuts(&mut self, root: EltId, shortcuts: &[crate::shortcut::Shortcut]) {
        chrome::shortcuts::install(self, root, shortcuts);
    }

    fn install_menu_bar(&mut self, root: EltId, entries: &[crate::menu::MenuBarEntry]) {
        chrome::menu_bar::install(self, root, entries);
    }

    fn install_tool_bar(&mut self, root: EltId, config: &crate::toolbar::ToolBarConfig) {
        chrome::tool_bar::install(self, root, config);
    }

    fn install_tray_icon(&mut self, root: EltId, config: &crate::tray::TrayIconConfig) {
        chrome::tray::install(self, root, config);
    }

    fn quit(&mut self) {
        // Status items belong to the system status bar, not to a window, so
        // they have to be taken down by hand. Menus, toolbars, targets and the
        // key monitor are left for process teardown; see `chrome::shutdown`.
        chrome::shutdown();
        dialogs::close_progress_dialogs();
        self.quitting = true;
        self.app.stop(None);
    }
}

impl Backend for AppKitBackend {
    fn set_event_handler<F>(&mut self, f: F)
    where
        F: FnMut(&mut AppKitBackend, EltId, Event) + 'static,
    {
        // This runs inside `runner::run_with`, after the backend has come to rest
        // in its final stack slot, so the address is safe to hand to native
        // callbacks and to the waker.
        *self.wake_state.backend.lock().expect("wake mutex poisoned") = self as *mut Self as usize;
        self.event_handler = Some(Box::new(f));
    }

    fn unmask_event(&mut self, _id: EltId, _kind: EventKind) {}

    fn set_window_icon(&mut self, name: &str) {
        // The icon table is installed by the view macro; an unknown name (or a
        // headless example) leaves the application icon untouched.
        let Some(bytes) = crate::icon::icon_bytes(name) else {
            return;
        };
        let data = NSData::with_bytes(bytes);
        let Some(image) = NSImage::initWithData(self.mtm.alloc(), &data) else {
            return;
        };
        unsafe { self.app.setApplicationIconImage(Some(&image)) };
    }

    fn show_window(&mut self) {
        // A view that declares no `<MenuBar>` still needs the application
        // menu, or Command-Q and the Dock's Quit do nothing.
        chrome::menu_bar::install_default(self);
        let Some(&id) = self.window_stack.first() else {
            return;
        };
        if let Some(entry) = self.windows.get_mut(&id) {
            entry.on_screen = true;
            entry.window.makeKeyAndOrderFront(None);
        }
        self.app.activate();
        self.apply_pending_focus();
    }

    fn run_event_loop(&mut self) {
        // Screenshot harness: `open --args --rsfusion-snapshot <png>` runs the
        // real event loop for a moment, captures the window and quits. A real
        // run (rather than a hand-pumped run loop) is what gives AppKit the
        // display pass a scroll bar's knob needs before it paints.
        if let Some(path) = snapshot_path() {
            let request = Box::into_raw(Box::new(SnapshotRequest {
                backend: self as *mut Self,
                path,
            })) as *mut c_void;
            let queue = unsafe { &_dispatch_main_q as *const c_void as *mut c_void };
            unsafe {
                let when = dispatch_time(0, 400_000_000);
                dispatch_after_f(when, queue, request, snapshot_trampoline);
            }
            self.app.run();
            return;
        }
        if self.quitting {
            return;
        }
        self.app.run();
    }
}

impl AppKitBackend {
    fn write_snapshot(&self, path: &std::path::Path) {
        let Some(entry) = self.window_stack.last().and_then(|id| self.windows.get(id)) else {
            eprintln!("rsfusion: snapshot: no window");
            return;
        };
        let view = &entry.content;
        let rect = view.bounds();
        let Some(rep) = view.bitmapImageRepForCachingDisplayInRect(rect) else {
            eprintln!("rsfusion: snapshot: no bitmap representation");
            return;
        };
        view.cacheDisplayInRect_toBitmapImageRep(rect, &rep);
        let properties: Retained<NSDictionary<NSBitmapImageRepPropertyKey, AnyObject>> =
            NSDictionary::new();
        let data = unsafe {
            rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &properties)
        };
        let Some(data) = data else {
            eprintln!("rsfusion: snapshot: PNG encoding failed");
            return;
        };
        let wrote = data.writeToFile_atomically(&support::ns_string(&path.to_string_lossy()), true);
        eprintln!(
            "rsfusion: snapshot {} ({} bytes, {} widgets, content {}x{}) wrote={}",
            path.display(),
            data.length(),
            self.widgets.len(),
            rect.size.width,
            rect.size.height,
            wrote
        );
    }
}

/// Whether this run is the screenshot harness.
fn in_snapshot_mode() -> bool {
    snapshot_path().is_some()
}

/// `--rsfusion-snapshot <path>` / `--rsfusion-snapshot=<path>` on the command
/// line. Read directly because the harness passes it through LaunchServices,
/// which does not forward the caller's environment.
fn snapshot_path() -> Option<PathBuf> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if let Some(path) = arg.strip_prefix("--rsfusion-snapshot=") {
            return Some(PathBuf::from(path));
        }
        if arg == "--rsfusion-snapshot" {
            return args.next().map(PathBuf::from);
        }
    }
    None
}
