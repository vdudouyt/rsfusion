//! UIKit native backend for rsfusion on iOS.
//!
//! Like the AppKit port, every widget is a native `UIView` and all of them are
//! siblings under the root window's content view: the layout pass hands out
//! window-absolute rectangles in top-left UIKit points, so no coordinate flip is
//! needed. The content view is inset to the root view controller's safe area
//! (and any keyboard/home-indicator reservation) and reports that available
//! size as the window's content size.
//!
//! Threading and lifecycle: UIKit is main-thread-only. [`run`] stores the view
//! runner in a thread-local, lets a small Rust `UIApplicationDelegate` finish
//! launch, and then schedules the runner as a one-shot CoreFoundation timer
//! callout on the main run loop once `UIApplicationMain` is running its main
//! loop. All other main-thread scheduling also uses main-run-loop callouts
//! (a pre-created `CFRunLoopSource` for cross-thread wakes and one-shot
//! `CFRunLoopTimer`s for deferred UIKit jobs, snapshots and stress runs) rather
//! than libdispatch main-queue blocks: the serial main queue cannot drain a
//! block while another block is executing, which would starve nested modal
//! loops. The runner owns `IosBackend` on its stack while `run_event_loop`
//! pumps the main run loop in nested slices; `quit()` and the snapshot timer
//! stop it cleanly through `CFRunLoopStop`, and the keyboard notification
//! observer is removed in `IosBackend::drop`. Native callbacks carry a raw
//! backend pointer that is always cleared before the backend or its widget goes
//! away, and every callback body catches panics so they never unwind into
//! Objective-C.
//!
//! Retina: geometry is in points, matching both the layout pass and UIKit, so
//! nothing here scales coordinates. Trait changes refresh the active theme and
//! repaint both native and self-drawn widgets; snapshot mode and the optional
//! `--rsfusion-ios-stress` lifecycle check are diagnostics only and do not
//! change normal runs.
//!
//! Callback safety: native callbacks retain their Objective-C receiver for the
//! duration of the method frame and run inside a thread-local callback-depth
//! scope. Detached targets/views are queued and only released when both the
//! callback depth and backend-call depth are zero; there is no main-queue drain
//! that a nested `CFRunLoop` could run while a callback is still on the stack.
//! Synchronous UIKit callbacks that could otherwise re-enter an active
//! `&mut IosBackend` borrow (layout, keyboard notifications, focus/selection
//! changes) are queued as deferred main-run-loop timer callouts carrying the
//! backend's alive flag.
//!
//! Remaining caveat: the shared runner re-enters the installed event handler via
//! a raw `*mut IosBackend` during native callbacks and nested modal loops. That
//! is the same intentional re-entrancy contract used by the AppKit/Qt ports; the
//! port must not hold ordinary Rust references into backend state across code
//! that can dispatch a callback or pump a run loop.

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
use objc2::runtime::AnyObject;
use objc2::{ClassType, MainThreadMarker, Message};
use objc2_core_foundation::{
    kCFRunLoopCommonModes, kCFRunLoopDefaultMode, CFAbsoluteTimeGetCurrent, CFRetained, CFRunLoop,
    CFRunLoopRunResult, CFRunLoopSource, CFRunLoopSourceContext, CFRunLoopTimer,
    CFRunLoopTimerContext, CGFloat, CGPoint, CGRect, CGSize,
};
use objc2_foundation::{NSData, NSNotificationCenter, NSString, NSTemporaryDirectory, NSURL};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIApplication, UIButton, UIButtonConfiguration, UIButtonType, UIColor,
    UIControl, UIControlContentHorizontalAlignment, UIControlState, UIGraphicsImageRenderer,
    UIGraphicsImageRendererContext, UIKeyModifierFlags, UIKeyboardDidChangeFrameNotification,
    UIKeyboardDidHideNotification, UIKeyboardDidShowNotification,
    UIKeyboardWillChangeFrameNotification, UIKeyboardWillHideNotification,
    UIKeyboardWillShowNotification, UILabel, UIPasteboard, UIScreen, UITextField, UITextView,
    UITraitCollection, UITraitEnvironment, UIUserInterfaceStyle, UIView, UIViewController,
    UIWindow,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

thread_local! {
    /// The view runner waiting for UIKit to finish launching.
    static PENDING_RUN: RefCell<Option<Box<dyn FnOnce()>>> = RefCell::new(None);
    /// Keeps the application delegate alive for the whole process; UIKit's
    /// `delegate` property is unretained.
    static APP_DELEGATE: RefCell<Option<Retained<targets::AppDelegate>>> = RefCell::new(None);
    /// Set by `quit()` / the snapshot timer so nested dialog loops and modal
    /// slices unwind promptly instead of keeping the process alive.
    static QUIT_REQUESTED: Cell<bool> = const { Cell::new(false) };
    /// Trait collection of the active window, used to resolve the palette even
    /// when UIKit's notion of the "current" trait collection is not available.
    static ACTIVE_TRAITS: RefCell<Option<Retained<UITraitCollection>>> =
        const { RefCell::new(None) };
    /// Number of native callback frames currently on this thread's stack.
    static CALLBACK_DEPTH: Cell<usize> = const { Cell::new(0) };
    /// Number of short backend entry points currently borrowing `&mut IosBackend`.
    static BACKEND_BUSY: Cell<usize> = const { Cell::new(0) };
    /// Detached callback objects/targets queued until no callback or backend
    /// frame is active. A native action may still be executing on the Objective-C
    /// stack when its widget is destroyed from inside the action handler.
    static RETIRED_CALLBACKS: RefCell<Vec<Box<dyn targets::BackendCallback>>> =
        RefCell::new(Vec::new());
    /// Retired Objective-C objects (views, controllers, toolbar targets) held for
    /// the same reason. Keeping them here prevents a nested run loop from freeing
    /// a receiver while its method frame is still active.
    static RETIRED_OBJECTS: RefCell<Vec<Retained<AnyObject>>> = RefCell::new(Vec::new());
    static DRAINING_RETIRED: Cell<bool> = const { Cell::new(false) };
    /// UIKit callbacks that arrived while a backend call was active.
    static DEFERRED_JOBS: RefCell<Vec<DeferredJob>> = RefCell::new(Vec::new());
    static DEFERRED_SCHEDULED: Cell<bool> = const { Cell::new(false) };
    /// Live backend handle registered by `set_event_handler`; used to stamp
    /// deferred main-run-loop jobs with an alive flag.
    static ACTIVE_BACKEND: RefCell<Option<(usize, Arc<AtomicBool>)>> = RefCell::new(None);
}

/// A callback frame on the Objective-C stack. Dropping the scope at depth zero
/// runs deferred teardown/scheduling at a safe top-level point.
pub(super) struct CallbackScope {
    _private: (),
}

impl CallbackScope {
    pub(super) fn enter() -> Self {
        CALLBACK_DEPTH.with(|depth| depth.set(depth.get().saturating_add(1)));
        Self { _private: () }
    }
}

impl Drop for CallbackScope {
    fn drop(&mut self) {
        let outermost = CALLBACK_DEPTH.with(|depth| {
            let next = depth.get().saturating_sub(1);
            depth.set(next);
            next == 0
        });
        if outermost {
            maybe_schedule_deferred();
            drain_retired_if_safe();
        }
    }
}

/// Marks a short `&mut IosBackend` entry point. Synchronous UIKit callbacks that
/// arrive inside it are deferred instead of aliasing the backend borrow.
pub(super) struct BackendBusyGuard {
    _private: (),
}

impl BackendBusyGuard {
    pub(super) fn enter() -> Self {
        BACKEND_BUSY.with(|depth| depth.set(depth.get().saturating_add(1)));
        Self { _private: () }
    }
}

impl Drop for BackendBusyGuard {
    fn drop(&mut self) {
        let outermost = BACKEND_BUSY.with(|depth| {
            let next = depth.get().saturating_sub(1);
            depth.set(next);
            next == 0
        });
        if outermost {
            maybe_schedule_deferred();
            drain_retired_if_safe();
        }
    }
}

pub(super) fn quit_requested() -> bool {
    QUIT_REQUESTED.with(Cell::get)
}

fn clear_active_traits() {
    ACTIVE_TRAITS.with(|slot| {
        slot.borrow_mut().take();
    });
}

fn store_active_traits(traits: &UITraitCollection) {
    ACTIVE_TRAITS.with(|slot| {
        *slot.borrow_mut() = Some(traits.retain());
    });
}

fn update_active_traits_from_view(view: &UIView) {
    let traits = UITraitEnvironment::traitCollection(view);
    store_active_traits(&traits);
}

/// A pre-created main-run-loop source plus the main run loop it is attached to.
///
/// Only `CFRunLoopSourceSignal` and `CFRunLoopWakeUp` are ever called from
/// other threads (both are thread-safe); creation, attachment, removal and
/// invalidation all happen on the main thread. Access from other threads is
/// serialized by the `Mutex` in [`WakeState`], and the backend takes this out
/// of that mutex before invalidating it so its CoreFoundation references are
/// released on the main thread.
struct MainLoopWake {
    source: CFRetained<CFRunLoopSource>,
    run_loop: CFRetained<CFRunLoop>,
}

// SAFETY: see the type comment: cross-thread access is mutex-serialized and
// only invokes the documented thread-safe signal/wake-up APIs.
unsafe impl Send for MainLoopWake {}

impl MainLoopWake {
    fn signal(&self) {
        self.source.signal();
        self.run_loop.wake_up();
    }

    fn detach(&self) {
        let mode = unsafe { kCFRunLoopCommonModes };
        if let Some(run_loop) = CFRunLoop::main() {
            run_loop.remove_source(Some(&self.source), mode);
        }
        self.source.invalidate();
    }
}

impl Drop for MainLoopWake {
    fn drop(&mut self) {
        // Normally `WakeState::detach_source` drops this on the main thread
        // after taking it out of the mutex. The fallback keeps the source from
        // outliving its owner (and from staying attached to the run loop) if a
        // panic path ever releases it without an explicit detach.
        self.detach();
    }
}

/// The cross-thread half of `wake()`.
///
/// `backend` is an `Option<usize>`/`usize` rather than a raw pointer so the
/// waker can be `Send + Sync`. It is cleared in `Drop`, which is what stops a
/// queued wake-up from touching a backend that is already gone.
struct WakeState {
    pending: AtomicBool,
    backend: Mutex<usize>,
    alive: Arc<AtomicBool>,
    /// Source attached to the main run loop in common modes. `None` before
    /// setup or after the backend's drop invalidates it.
    wake: Mutex<Option<MainLoopWake>>,
}

impl WakeState {
    fn signal(&self) {
        let wake = match self.wake.lock() {
            Ok(slot) => slot,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(wake) = wake.as_ref() {
            wake.signal();
        }
    }

    fn detach_source(&self) {
        let wake = {
            let mut slot = match self.wake.lock() {
                Ok(slot) => slot,
                Err(poisoned) => poisoned.into_inner(),
            };
            slot.take()
        };
        // `MainLoopWake::drop` removes and invalidates the source and then
        // releases both CoreFoundation references here, on the main thread.
        drop(wake);
    }
}

/// One open window: the root or dialog content view, its modal controller for
/// dialog windows and whether it has been put on screen yet.
struct WindowEntry {
    content: Retained<UIView>,
    controller: Option<Retained<targets::DialogViewController>>,
    on_screen: bool,
    /// Declared content size of a dialog window (also the preferred size of
    /// its form sheet), kept separate from the layout bounds in `content.frame`.
    /// The main window uses the safe-area content view instead.
    declared_size: (i32, i32),
    /// Upward offset of the content view inside its window's root view for
    /// focused-widget keyboard avoidance. Zero for an unfocused window.
    keyboard_shift: f64,
}

/// One running `exec_modal` loop. Nested dialogs push onto this stack.
struct ModalState {
    window: EltId,
    controller: Retained<targets::DialogViewController>,
    done: bool,
    accepted: bool,
}

/// Apply a dialog's declared content size and choose a presentation style:
/// small dialogs use a form sheet, while dialogs nearly as large as the screen
/// present full screen. `preferredContentSize` lets iPad/compact presentations
/// size themselves. This deliberately does not touch `content.frame`:
/// `layout_dialog_window` is the sole writer of the content view's layout
/// bounds (safe-area origin, size and keyboard shrink).
#[allow(deprecated)]
fn configure_dialog_content(
    controller: &targets::DialogViewController,
    size: (i32, i32),
    mtm: MainThreadMarker,
) {
    let width = size.0.max(1) as CGFloat;
    let height = size.1.max(1) as CGFloat;
    let vc: &UIViewController = controller.as_super();
    vc.setPreferredContentSize(CGSize::new(width, height));
    let screen = UIScreen::mainScreen(mtm).bounds();
    let full_screen = width >= screen.size.width * 0.9 || height >= screen.size.height * 0.9;
    vc.setModalPresentationStyle(if full_screen {
        objc2_ui_kit::UIModalPresentationStyle::FullScreen
    } else {
        objc2_ui_kit::UIModalPresentationStyle::FormSheet
    });
}

pub struct IosBackend {
    mtm: MainThreadMarker,
    main_window: Retained<UIWindow>,
    root_controller: Retained<targets::RootViewController>,
    main_content: Retained<UIView>,
    main_registered: bool,
    windows: HashMap<EltId, WindowEntry>,
    /// Window nodes from the main window outwards. New widgets are parented to
    /// the top entry; dialog windows sit above the main window and run their
    /// own modal controller in `exec_modal`.
    window_stack: Vec<EltId>,
    /// Nested modal dialog loops currently executing.
    modals: Vec<ModalState>,
    /// Widget-scoped shortcut bindings keyed by target node.
    widget_shortcuts: HashMap<EltId, Vec<crate::shortcut::Shortcut>>,
    /// Window-scoped shortcut bindings keyed by window node.
    window_shortcuts: HashMap<EltId, (EltId, Vec<crate::shortcut::Shortcut>)>,
    /// Unique hardware key-command specs, indexed by `UIKeyCommand.propertyList`.
    key_command_specs: Vec<(crate::shortcut::Key, crate::shortcut::Modifiers)>,
    /// The widget currently holding keyboard focus for widget shortcuts.
    focused_widget: Option<EltId>,
    widgets: HashMap<EltId, Retained<UIView>>,
    kinds: HashMap<EltId, WidgetKind>,
    /// Logical parent of each widget. UIKit parents are flat siblings under the
    /// window content view, so this is what lets visibility propagate down to
    /// every descendant of a hidden container/page.
    widget_parents: HashMap<EltId, Option<EltId>>,
    /// Logical children of each widget, mirroring `widget_parents`.
    widget_children: HashMap<EltId, Vec<EltId>>,
    /// Each node's own `Visible` prop (missing means `true`).
    widget_visible: HashMap<EltId, bool>,
    /// Last text sent to each widget, kept for future text controls and to
    /// avoid redundant writes to labels/buttons.
    texts: HashMap<EltId, String>,
    /// Native targets/delegates kept alive while their widget exists;
    /// `UIControl` targets and UIKit delegates are unretained.
    targets: HashMap<EltId, Vec<Box<dyn targets::BackendCallback>>>,
    /// The node each retained target belongs to, keyed by its address.
    object_ids: HashMap<usize, EltId>,
    /// Set while a programmatic text write runs, so a field's callback does
    /// not report the echo back as a user edit.
    suppress_echo: bool,
    /// The selection each text field was last told to show. Kept because the
    /// model's text can arrive after `selrange=`, and setting text drops the
    /// native selection.
    sel_ranges: HashMap<EltId, SelRange>,
    /// A `focus` request waiting for its window to be shown.
    pending_focus: Option<EltId>,
    event_handler: Option<Box<dyn FnMut(&mut IosBackend, EltId, Event)>>,
    pending_outbound: Vec<OutboundUpdate>,
    wake_state: Arc<WakeState>,
    /// Shared with main-run-loop callouts so a late timer/source callback never
    /// dereferences a dropped backend.
    alive: Arc<AtomicBool>,
    root_id: Option<EltId>,
    quitting: bool,
    /// The window each widget belongs to.
    window_of: HashMap<EltId, EltId>,
    /// Last reported safe-area content size, used to detect rotations/resizes.
    content_size_cache: Option<(i32, i32)>,
    /// Suppresses resize notifications during the initial `show_window` layout.
    main_showing: bool,
    /// Keyboard frame currently covering the window, in screen coordinates.
    keyboard_frame: Option<CGRect>,
    /// Reentrancy guard for `viewDidLayoutSubviews` feedback.
    laying_out_content: bool,
    keyboard_observer: Retained<targets::KeyboardObserver>,
}

/// Launch the rsfusion runner with the UIKit backend.
///
/// Must be called on the main thread (every example's `main` is). The view is
/// held until `application:didFinishLaunchingWithOptions:` schedules it as a
/// main-run-loop timer callout, after which `IosBackend::new()` runs with a
/// live `UIApplication`.
pub fn run<V: crate::runner::IntoView + 'static>(view: V) {
    let Some(mtm) = MainThreadMarker::new() else {
        panic!("rsfusion: iOS run() must be called on the main thread");
    };
    PENDING_RUN.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(move || {
            crate::runner::run_with(view, IosBackend::new());
        }));
    });

    let delegate_class = NSString::from_class(targets::AppDelegate::class());
    UIApplication::main(None, Some(&delegate_class), mtm);
}

/// Called from the application delegate once UIKit has finished launching.
///
/// The runner is scheduled as an immediate one-shot `CFRunLoopTimer` callout on
/// the main run loop rather than a libdispatch main-queue block. Once
/// `application:didFinishLaunchingWithOptions:` returns, `UIApplicationMain`
/// enters its main run loop; the timer fires there and calls `run_with`, whose
/// nested `run_event_loop` slices then service the other main-run-loop callouts
/// (snapshot/stress timers, mpsc wake sources, deferred UIKit jobs) as well as
/// UIKit event sources.
fn dispatch_pending_run() {
    let pending = PENDING_RUN.with(|slot| slot.borrow_mut().take());
    let Some(run) = pending else {
        return;
    };
    let Some(run_loop) = CFRunLoop::main() else {
        eprintln!("rsfusion: iOS main run loop is unavailable");
        std::process::exit(1);
    };

    let boxed: Box<Box<dyn FnOnce()>> = Box::new(run);
    let context = Box::into_raw(boxed) as *mut c_void;
    let mut timer_context = CFRunLoopTimerContext {
        version: 0,
        info: context,
        retain: None,
        release: None,
        copyDescription: None,
    };
    // `interval == 0.0` makes this a one-shot timer. Firing in the past (now)
    // runs it on the first timer pass after `UIApplicationMain` starts its loop.
    let timer = unsafe {
        CFRunLoopTimer::new(
            None,
            CFAbsoluteTimeGetCurrent(),
            0.0,
            0,
            0,
            Some(start_trampoline),
            &mut timer_context,
        )
    };
    let Some(timer) = timer else {
        // SAFETY: timer creation failed, so neither CoreFoundation nor the
        // callout owns `context`; reclaim the boxed runner exactly once here.
        drop(unsafe { Box::from_raw(context as *mut Box<dyn FnOnce()>) });
        eprintln!("rsfusion: failed to create the iOS startup run-loop timer");
        std::process::exit(1);
    };

    // SAFETY: immutable CoreFoundation common-modes constant for the main
    // thread's run loop. Common modes include the default mode, so the timer is
    // serviced both by `CFRunLoopRunInMode(kCFRunLoopDefaultMode, ...)` and by
    // UIKit's tracking/main modes without registering the timer twice.
    unsafe {
        run_loop.add_timer(Some(&timer), kCFRunLoopCommonModes);
    }
    // The run loop retains scheduled timers, so dropping `timer` after adding
    // it is safe. Wake a main loop that may already be waiting.
    drop(timer);
    run_loop.wake_up();
}

/// Runs the stored runner closure from the main run loop's timer phase. The
/// guard prevents a panic from unwinding across the C callback boundary; the
/// process exits after the event loop returns (or after a panic is reported).
unsafe extern "C-unwind" fn start_trampoline(_timer: *mut CFRunLoopTimer, context: *mut c_void) {
    let result = crate::panic_guard::guard(|| {
        // SAFETY: `context` came from `Box::into_raw` in `dispatch_pending_run`;
        // the one-shot timer fires at most once, so this reclaims it exactly
        // once and never double-frees.
        let run = unsafe { Box::from_raw(context as *mut Box<dyn FnOnce()>) };
        (*run)();
    });
    match result {
        Some(()) => std::process::exit(0),
        None => std::process::exit(1),
    }
}

/// Retain the application delegate for the process lifetime.
fn keep_delegate_alive(delegate: Retained<targets::AppDelegate>) {
    APP_DELEGATE.with(|slot| {
        *slot.borrow_mut() = Some(delegate);
    });
}

/// Open a URL with the system handler. Called from `rsfusion::open_url` on iOS.
pub fn open_url(url: &str) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(ns_url) = NSURL::URLWithString(&support::ns_string(url)) else {
        return;
    };
    let app = UIApplication::sharedApplication(mtm);
    #[allow(deprecated)]
    let _ = app.openURL(&ns_url);
}

/// Resolve a UIKit system color to an opaque sRGB byte triple over `backdrop`.
fn resolved_rgba(
    color: &UIColor,
    traits: &UITraitCollection,
) -> Option<(CGFloat, CGFloat, CGFloat, CGFloat)> {
    let resolved = color.resolvedColorWithTraitCollection(traits);
    let (mut r, mut g, mut b, mut a) = (0.0, 0.0, 0.0, 0.0);
    // SAFETY: main-thread UIKit call with valid out-pointers; the binding marks
    // the property getter unsafe because UIKit types have no locking.
    if unsafe { resolved.getRed_green_blue_alpha(&mut r, &mut g, &mut b, &mut a) } {
        return Some((r, g, b, a));
    }
    let (mut white, mut alpha) = (0.0, 0.0);
    if unsafe { resolved.getWhite_alpha(&mut white, &mut alpha) } {
        return Some((white, white, white, alpha));
    }
    None
}

fn ios_palette(traits: &UITraitCollection) -> Option<crate::theme::Palette> {
    fn byte(v: f64) -> u8 {
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    }
    fn color_of(
        color: &UIColor,
        traits: &UITraitCollection,
        backdrop: (f64, f64, f64),
    ) -> Option<Color> {
        let (r, g, b, a) = resolved_rgba(color, traits)?;
        let a = a.clamp(0.0, 1.0);
        let blend = |fg: f64, bg: f64| byte(fg * a + bg * (1.0 - a));
        Some(Color::Custom(
            blend(r, backdrop.0),
            blend(g, backdrop.1),
            blend(b, backdrop.2),
        ))
    }

    let (bg_r, bg_g, bg_b, bg_a) = resolved_rgba(&UIColor::systemBackgroundColor(), traits)?;
    let bg_a = bg_a.clamp(0.0, 1.0);
    let backdrop = (
        bg_r * bg_a + (1.0 - bg_a),
        bg_g * bg_a + (1.0 - bg_a),
        bg_b * bg_a + (1.0 - bg_a),
    );
    let background = Color::Custom(byte(backdrop.0), byte(backdrop.1), byte(backdrop.2));
    let selection_color = UIColor::tintColor().colorWithAlphaComponent(0.25);
    Some(crate::theme::Palette {
        foreground: color_of(&UIColor::labelColor(), traits, backdrop)?,
        background,
        surface: color_of(&UIColor::secondarySystemBackgroundColor(), traits, backdrop)?,
        border: color_of(&UIColor::separatorColor(), traits, backdrop)?,
        muted_foreground: color_of(&UIColor::secondaryLabelColor(), traits, backdrop)?,
        accent: color_of(&UIColor::tintColor(), traits, backdrop)?,
        selection: color_of(&selection_color, traits, backdrop)?,
        link: color_of(&UIColor::linkColor(), traits, backdrop)?,
        error: color_of(&UIColor::systemRedColor(), traits, backdrop)?,
        success: color_of(&UIColor::systemGreenColor(), traits, backdrop)?,
    })
}

fn resolve_theme() -> crate::theme::Theme {
    let Some(_mtm) = MainThreadMarker::new() else {
        return crate::theme::Theme::light();
    };
    let traits = ACTIVE_TRAITS
        .with(|slot| slot.borrow().as_ref().map(|traits| traits.retain()))
        // SAFETY: main thread and UIKit call; the trait collection is a
        // snapshot owned by the returned Retained value.
        .unwrap_or_else(|| unsafe { UITraitCollection::currentTraitCollection() });
    // SAFETY: main thread; the binding marks UIKit property getters unsafe.
    let dark = unsafe { traits.userInterfaceStyle() } == UIUserInterfaceStyle::Dark;
    let mut theme = if dark {
        crate::theme::Theme::dark()
    } else {
        crate::theme::Theme::light()
    };
    if let Some(palette) = ios_palette(&traits) {
        theme.palette = palette;
    }

    let system_font = objc2_ui_kit::UIFont::systemFontOfSize(17.0);
    // SAFETY: main thread; UIFont lazily resolves its family name.
    let family = unsafe { system_font.familyName() }.to_string();
    let size = unsafe { system_font.pointSize() }.round().max(1.0) as i32;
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

fn ios_measure_text(font: &crate::canvas::FontSpec, text: &str) -> (i32, i32) {
    widgets::measure_text_canvas(font, text)
}

fn ios_font_metrics(font: &crate::canvas::FontSpec) -> crate::canvas::FontMetrics {
    widgets::font_metrics_canvas(font)
}

/// Queue a detached native callback for safe release. It is dropped only when
/// both the callback-depth and backend-busy counters reach zero, so a nested
/// run loop cannot deallocate the receiver while its method frame is still
/// active.
fn retire_callback(object: Box<dyn targets::BackendCallback>) {
    RETIRED_CALLBACKS.with(|retired| retired.borrow_mut().push(object));
    drain_retired_if_safe();
}

/// Queue a retired Objective-C object (view, controller, toolbar target) using
/// the same safe-point policy as [`retire_callback`].
pub(super) fn retire_native_object<T: Message>(object: Retained<T>) {
    // SAFETY: every Objective-C object is layout-compatible with `AnyObject`;
    // the vector only owns it and never downcasts it back.
    let object: Retained<AnyObject> = unsafe { Retained::cast_unchecked(object) };
    RETIRED_OBJECTS.with(|retired| retired.borrow_mut().push(object));
    drain_retired_if_safe();
}

fn drain_retired_if_safe() {
    if CALLBACK_DEPTH.with(Cell::get) != 0 || BACKEND_BUSY.with(Cell::get) != 0 {
        return;
    }
    if DRAINING_RETIRED.with(Cell::get) {
        return;
    }
    DRAINING_RETIRED.with(|flag| flag.set(true));
    let _ = crate::panic_guard::guard(|| {
        let callbacks =
            RETIRED_CALLBACKS.with(|retired| std::mem::take(&mut *retired.borrow_mut()));
        let objects = RETIRED_OBJECTS.with(|retired| std::mem::take(&mut *retired.borrow_mut()));
        drop(callbacks);
        drop(objects);
    });
    DRAINING_RETIRED.with(|flag| flag.set(false));
}

fn clear_retired() {
    let callbacks = RETIRED_CALLBACKS.with(|retired| std::mem::take(&mut *retired.borrow_mut()));
    let objects = RETIRED_OBJECTS.with(|retired| std::mem::take(&mut *retired.borrow_mut()));
    drop(callbacks);
    drop(objects);
}

struct DeferredJob {
    backend: usize,
    alive: Arc<AtomicBool>,
    run: Box<dyn FnOnce(&mut IosBackend)>,
}

struct DeferredContext {
    backend: usize,
    alive: Arc<AtomicBool>,
}

thread_local! {
    /// The one-shot main-run-loop timer currently carrying a deferred batch.
    static DEFERRED_TIMER: RefCell<Option<OneShotTimer<DeferredContext>>> =
        RefCell::new(None);
}

/// Shared context of an owned one-shot main-run-loop timer. The callback and
/// the timer's owner both hold an `Arc`; whichever takes the payload first
/// frees it exactly once, and the `fired` flag decides which side still owns
/// the raw callback reference.
struct TimerSlot<T> {
    payload: Mutex<Option<Box<T>>>,
    fired: AtomicBool,
}

/// A one-shot `CFRunLoopTimer` attached to the main run loop in common modes.
///
/// Contexts are owned/freed exactly once: when the timer fires, its callback
/// reconstructs the raw `Arc` clone and takes the payload; if the owner drops
/// the timer before it fires, `Drop` removes/invalidates the timer, reclaims
/// the raw `Arc`, and drops the payload. `fired` prevents double reclamation.
struct OneShotTimer<T> {
    timer: CFRetained<CFRunLoopTimer>,
    slot: Arc<TimerSlot<T>>,
    raw: *const TimerSlot<T>,
}

impl<T> OneShotTimer<T> {
    fn schedule(
        delay: f64,
        payload: T,
        callback: unsafe extern "C-unwind" fn(*mut CFRunLoopTimer, *mut c_void),
    ) -> Option<Self> {
        let run_loop = CFRunLoop::main()?;
        let slot = Arc::new(TimerSlot {
            payload: Mutex::new(Some(Box::new(payload))),
            fired: AtomicBool::new(false),
        });
        let raw = Arc::into_raw(Arc::clone(&slot));
        let mut timer_context = CFRunLoopTimerContext {
            version: 0,
            info: raw as *mut c_void,
            retain: None,
            release: None,
            copyDescription: None,
        };
        let fire_date = CFAbsoluteTimeGetCurrent() + delay.max(0.0);
        // SAFETY: `timer_context` is valid for the duration of the create call
        // and the callback signature matches `CFRunLoopTimerCallBack`.
        let timer = unsafe {
            CFRunLoopTimer::new(
                None,
                fire_date,
                0.0,
                0,
                0,
                Some(callback),
                &mut timer_context,
            )
        };
        let Some(timer) = timer else {
            // SAFETY: the raw Arc clone was never handed to a timer, so reclaim
            // it exactly once.
            drop(unsafe { Arc::from_raw(raw) });
            return None;
        };
        // SAFETY: immutable CoreFoundation common-modes constant; attaching on
        // the main thread is required and every caller runs there.
        let mode = unsafe { kCFRunLoopCommonModes };
        run_loop.add_timer(Some(&timer), mode);
        // A newly added timer with an immediate fire date should not wait for a
        // sleeping run loop pass.
        run_loop.wake_up();
        Some(Self { timer, slot, raw })
    }
}

impl<T> Drop for OneShotTimer<T> {
    fn drop(&mut self) {
        let mode = unsafe { kCFRunLoopCommonModes };
        if self.timer.is_valid() {
            if let Some(run_loop) = CFRunLoop::main() {
                run_loop.remove_timer(Some(&self.timer), mode);
            }
            self.timer.invalidate();
        }
        if !self.slot.fired.swap(true, Ordering::SeqCst) {
            // SAFETY: the timer callback never ran, so this owner still holds
            // the raw Arc clone handed to the timer context.
            drop(unsafe { Arc::from_raw(self.raw) });
        }
        let payload = match self.slot.payload.lock() {
            Ok(mut slot) => slot.take(),
            Err(poisoned) => poisoned.into_inner().take(),
        };
        drop(payload);
    }
}

/// Invalidate a one-shot timer from inside its own callback so it can never
/// fire again, even if CoreFoundation's interval handling changes.
fn invalidate_timer(timer: *mut CFRunLoopTimer) {
    // SAFETY: CoreFoundation passes the live timer that invoked the callback.
    if let Some(timer) = unsafe { timer.as_ref() } {
        timer.invalidate();
    }
}

/// Reconstruct the raw `Arc` clone passed as timer context, mark the timer as
/// fired, and move its payload out (if any). The local `Arc` is dropped before
/// returning while the owner keeps the slot alive.
unsafe fn take_timer_payload<T>(context: *mut c_void) -> Option<T> {
    if context.is_null() {
        return None;
    }
    // SAFETY: `context` came from `Arc::into_raw(Arc::clone(&slot))` in
    // `OneShotTimer::schedule` and is consumed exactly once here.
    let slot = unsafe { Arc::from_raw(context as *const TimerSlot<T>) };
    slot.fired.store(true, Ordering::SeqCst);
    let payload = match slot.payload.lock() {
        Ok(mut slot) => slot.take(),
        Err(poisoned) => poisoned.into_inner().take(),
    };
    payload.map(|boxed| *boxed)
}

/// Run `job` against the backend unless a short backend call is currently on
/// the stack or deferred jobs are already queued/scheduled. In those cases it
/// is appended to preserve FIFO ordering and scheduled as a main-run-loop timer
/// callout, stamped with the backend's alive flag so a late callback can never
/// dereference a dropped backend.
pub(super) fn defer_backend_call(
    backend: *mut IosBackend,
    job: impl FnOnce(&mut IosBackend) + 'static,
) {
    if backend.is_null() {
        return;
    }
    let pending =
        DEFERRED_SCHEDULED.with(Cell::get) || DEFERRED_JOBS.with(|jobs| !jobs.borrow().is_empty());
    if BACKEND_BUSY.with(Cell::get) == 0 && !pending {
        let _busy = BackendBusyGuard::enter();
        // SAFETY: callers only pass a non-null pointer obtained from a live
        // callback context on the main thread.
        unsafe { job(&mut *backend) };
        return;
    }
    let active = ACTIVE_BACKEND.with(|slot| slot.borrow().clone());
    let Some((ptr, alive)) = active else {
        return;
    };
    if ptr != backend as usize || !alive.load(Ordering::SeqCst) {
        return;
    }
    DEFERRED_JOBS.with(|jobs| {
        jobs.borrow_mut().push(DeferredJob {
            backend: ptr,
            alive,
            run: Box::new(job),
        });
    });
    maybe_schedule_deferred();
}

fn maybe_schedule_deferred() {
    // Only a short backend borrow prevents executing a deferred job; a nested
    // run-loop slice keeps its own callback scope for retirement safety, but a
    // main-run-loop timer callout may still drain the queue.
    if BACKEND_BUSY.with(Cell::get) != 0 {
        return;
    }
    if DEFERRED_SCHEDULED.with(Cell::get) {
        return;
    }
    let next = DEFERRED_JOBS.with(|jobs| {
        let mut jobs = jobs.borrow_mut();
        jobs.retain(|job| job.alive.load(Ordering::SeqCst));
        jobs.first()
            .map(|job| (job.backend, Arc::clone(&job.alive)))
    });
    let Some((backend, alive)) = next else {
        return;
    };
    DEFERRED_SCHEDULED.with(|scheduled| scheduled.set(true));
    let timer =
        OneShotTimer::schedule(0.0, DeferredContext { backend, alive }, deferred_trampoline);
    match timer {
        Some(timer) => {
            DEFERRED_TIMER.with(|slot| {
                *slot.borrow_mut() = Some(timer);
            });
        }
        None => {
            DEFERRED_SCHEDULED.with(|scheduled| scheduled.set(false));
            eprintln!("rsfusion: failed to schedule the deferred main-run-loop timer");
        }
    }
}

fn take_deferred_jobs(backend: usize) -> Vec<DeferredJob> {
    DEFERRED_JOBS.with(|queue| {
        let mut queue = queue.borrow_mut();
        let mut ready = Vec::new();
        let mut rest = Vec::new();
        for job in queue.drain(..) {
            if !job.alive.load(Ordering::SeqCst) {
                continue;
            }
            if job.backend == backend {
                ready.push(job);
            } else {
                rest.push(job);
            }
        }
        *queue = rest;
        ready
    })
}

fn requeue_deferred_jobs(rest: Vec<DeferredJob>) {
    if rest.is_empty() {
        return;
    }
    DEFERRED_JOBS.with(|queue| {
        let mut queue = queue.borrow_mut();
        let mut combined: Vec<DeferredJob> = rest
            .into_iter()
            .filter(|job| job.alive.load(Ordering::SeqCst))
            .collect();
        combined.extend(queue.drain(..));
        *queue = combined;
    });
}

fn run_deferred_jobs(backend: &mut IosBackend, backend_addr: usize, jobs: Vec<DeferredJob>) {
    let mut iter = jobs.into_iter();
    while let Some(job) = iter.next() {
        if !job.alive.load(Ordering::SeqCst) {
            continue;
        }
        if job.backend != backend_addr {
            let mut rest = vec![job];
            rest.extend(iter);
            requeue_deferred_jobs(rest);
            return;
        }
        let run = job.run;
        // Catch a panic per job so the remaining jobs are re-queued instead of
        // being dropped by the unwinding frame.
        let result = crate::panic_guard::guard(|| run(&mut *backend));
        if result.is_none() {
            requeue_deferred_jobs(iter.collect());
            return;
        }
    }
}

unsafe extern "C-unwind" fn deferred_trampoline(timer: *mut CFRunLoopTimer, context: *mut c_void) {
    invalidate_timer(timer);
    // SAFETY: `context` is the timer slot installed by `OneShotTimer::schedule`.
    let Some(request) = (unsafe { take_timer_payload::<DeferredContext>(context) }) else {
        return;
    };
    support::guard_callback(|| {
        DEFERRED_SCHEDULED.with(|scheduled| scheduled.set(false));
        if !request.alive.load(Ordering::SeqCst) {
            return;
        }
        if BACKEND_BUSY.with(Cell::get) != 0 {
            // The active backend guard will reschedule once it drops.
            return;
        }
        let jobs = take_deferred_jobs(request.backend);
        if jobs.is_empty() {
            maybe_schedule_deferred();
            return;
        }
        let _busy = BackendBusyGuard::enter();
        // SAFETY: the alive flag is cleared only in `IosBackend::drop` on the
        // same main thread, so a true flag guarantees the pointer is live.
        let backend = unsafe { &mut *(request.backend as *mut IosBackend) };
        run_deferred_jobs(backend, request.backend, jobs);
    });
}

fn clear_deferred_jobs() {
    DEFERRED_JOBS.with(|jobs| jobs.borrow_mut().clear());
    DEFERRED_SCHEDULED.with(|scheduled| scheduled.set(false));
    DEFERRED_TIMER.with(|slot| {
        slot.borrow_mut().take();
    });
}

/// One pending screenshot request owned by its main-run-loop timer.
struct SnapshotRequest {
    backend: usize,
    alive: Arc<AtomicBool>,
    path: PathBuf,
}

/// Takes the capture and stops the run loop, so `run_event_loop` returns and
/// the startup timer callout exits the process. A panic in the capture still
/// stops the loop cleanly.
unsafe extern "C-unwind" fn snapshot_trampoline(timer: *mut CFRunLoopTimer, context: *mut c_void) {
    invalidate_timer(timer);
    // SAFETY: `context` is the timer slot installed by `OneShotTimer::schedule`.
    let Some(request) = (unsafe { take_timer_payload::<SnapshotRequest>(context) }) else {
        return;
    };
    support::guard_callback(|| {
        if !request.alive.load(Ordering::SeqCst) || request.backend == 0 {
            return;
        }
        let _busy = BackendBusyGuard::enter();
        // SAFETY: the alive flag is cleared in `IosBackend::drop` on this
        // same main thread, and snapshot callbacks only run on the main
        // thread, so a true flag guarantees the backend is still alive.
        let backend = unsafe { &mut *(request.backend as *mut IosBackend) };
        let _ = crate::panic_guard::guard(|| backend.write_snapshot(&request.path));
        backend.request_stop();
    });
}

/// One pending lifecycle-stress timer, enabled only by
/// `--rsfusion-ios-stress` / `RSFUSION_IOS_STRESS`.
struct StressRequest {
    backend: usize,
    alive: Arc<AtomicBool>,
}

unsafe extern "C-unwind" fn stress_trampoline(timer: *mut CFRunLoopTimer, context: *mut c_void) {
    invalidate_timer(timer);
    // SAFETY: `context` is the timer slot installed by `OneShotTimer::schedule`.
    let Some(request) = (unsafe { take_timer_payload::<StressRequest>(context) }) else {
        return;
    };
    support::guard_callback(|| {
        if request.alive.load(Ordering::SeqCst) && request.backend != 0 {
            // SAFETY: same main-thread liveness contract as the snapshot timer.
            let backend = unsafe { &mut *(request.backend as *mut IosBackend) };
            backend.request_stop();
        }
    });
}

/// Runs from the pre-created main-run-loop wake source. The source context is
/// the backend-owned `WakeState`; worker threads only signal the source and
/// wake the main run loop.
unsafe extern "C-unwind" fn wake_source_perform(info: *mut c_void) {
    support::guard_callback(|| {
        if info.is_null() {
            return;
        }
        // SAFETY: `info` points at the backend's `WakeState`, which stays alive
        // until `IosBackend::drop` detaches and invalidates this source.
        let state = unsafe { &*(info as *const WakeState) };
        if !state.alive.load(Ordering::SeqCst) {
            state.pending.store(false, Ordering::SeqCst);
            return;
        }
        state.pending.store(false, Ordering::SeqCst);
        let backend = match state.backend.lock() {
            Ok(slot) => *slot,
            Err(poisoned) => *poisoned.into_inner(),
        };
        if backend != 0 && state.alive.load(Ordering::SeqCst) {
            // If a short backend call is active, defer the Tick instead of
            // aliasing its `&mut self`. Normal run-loop wake-ups run immediately.
            defer_backend_call(backend as *mut IosBackend, |backend| backend.on_wake());
        }
    });
}

/// Build the wake state and attach its pre-created source to the main run loop.
/// Must run on the main thread while `IosBackend` is being constructed.
fn new_wake_state(alive: &Arc<AtomicBool>) -> Arc<WakeState> {
    let state = Arc::new(WakeState {
        pending: AtomicBool::new(false),
        backend: Mutex::new(0),
        alive: Arc::clone(alive),
        wake: Mutex::new(None),
    });
    let run_loop = CFRunLoop::main().expect("the iOS main run loop must exist");
    let mut context = CFRunLoopSourceContext {
        version: 0,
        info: Arc::as_ptr(&state) as *mut c_void,
        retain: None,
        release: None,
        copyDescription: None,
        equal: None,
        hash: None,
        schedule: None,
        cancel: None,
        perform: Some(wake_source_perform),
    };
    // SAFETY: `context.info` points at `state`'s stable Arc allocation, which
    // stays alive until after `detach_source` removes and invalidates the
    // source in `IosBackend::drop`; `perform` matches the callback type.
    let source = unsafe { CFRunLoopSource::new(None, 0, &mut context) }
        .expect("failed to create the iOS main-run-loop wake source");
    // SAFETY: immutable CoreFoundation common-modes constant; attaching on the
    // main thread is required and `new_wake_state` runs there.
    let mode = unsafe { kCFRunLoopCommonModes };
    run_loop.add_source(Some(&source), mode);
    {
        let mut slot = match state.wake.lock() {
            Ok(slot) => slot,
            Err(poisoned) => poisoned.into_inner(),
        };
        *slot = Some(MainLoopWake { source, run_loop });
    }
    state
}

impl IosBackend {
    #[allow(deprecated)]
    pub fn new() -> Self {
        let mtm =
            MainThreadMarker::new().expect("the iOS backend must be created on the main thread");
        QUIT_REQUESTED.with(|flag| flag.set(false));
        let _app = UIApplication::sharedApplication(mtm);
        let screen = UIScreen::mainScreen(mtm);
        let bounds = screen.bounds();
        // SAFETY: UIWindow is main-thread-only and we hold a MainThreadMarker.
        // `initWithFrame:` is deprecated in favour of scene-based windows, but
        // the minimal bundle has no UIWindowScene scene manifest.
        #[allow(deprecated)]
        let window = UIWindow::initWithFrame(mtm.alloc::<UIWindow>(), bounds);
        window.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
        window.setOpaque(true);
        let root_controller = targets::RootViewController::new(mtm);
        let root_view = root_controller
            .view()
            .expect("UIViewController creates a default view");
        root_view.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
        root_view.setOpaque(true);
        let content = UIView::initWithFrame(mtm.alloc::<UIView>(), bounds);
        content.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
        content.setOpaque(true);
        content.setAutoresizingMask(objc2_ui_kit::UIViewAutoresizing::None);
        content.setClipsToBounds(true);
        root_view.addSubview(&content);
        window.setRootViewController(Some(&root_controller));
        update_active_traits_from_view(&window);

        let keyboard_observer = targets::KeyboardObserver::new(mtm);
        let center = NSNotificationCenter::defaultCenter();
        for name in [
            // SAFETY: all of these are immutable UIKit notification constants.
            unsafe { UIKeyboardWillChangeFrameNotification },
            unsafe { UIKeyboardDidChangeFrameNotification },
            unsafe { UIKeyboardWillShowNotification },
            unsafe { UIKeyboardDidShowNotification },
        ] {
            // SAFETY: the observer implements `keyboardFrameChanged:` and stays
            // retained by the backend for the whole run; selector-based
            // notification observers are unretained.
            unsafe {
                center.addObserver_selector_name_object(
                    support::as_object(&*keyboard_observer),
                    objc2::sel!(keyboardFrameChanged:),
                    Some(name),
                    None,
                );
            }
        }
        for name in [
            // SAFETY: immutable UIKit notification constants.
            unsafe { UIKeyboardWillHideNotification },
            unsafe { UIKeyboardDidHideNotification },
        ] {
            // SAFETY: as above; `keyboardHidden:` is implemented on the observer.
            unsafe {
                center.addObserver_selector_name_object(
                    support::as_object(&*keyboard_observer),
                    objc2::sel!(keyboardHidden:),
                    Some(name),
                    None,
                );
            }
        }

        let alive = Arc::new(AtomicBool::new(true));
        let wake_state = new_wake_state(&alive);
        Self {
            mtm,
            main_window: window,
            root_controller,
            main_content: content,
            main_registered: false,
            windows: HashMap::new(),
            window_stack: Vec::new(),
            modals: Vec::new(),
            widget_shortcuts: HashMap::new(),
            window_shortcuts: HashMap::new(),
            key_command_specs: Vec::new(),
            focused_widget: None,
            widgets: HashMap::new(),
            kinds: HashMap::new(),
            widget_parents: HashMap::new(),
            widget_children: HashMap::new(),
            widget_visible: HashMap::new(),
            texts: HashMap::new(),
            targets: HashMap::new(),
            object_ids: HashMap::new(),
            suppress_echo: false,
            sel_ranges: HashMap::new(),
            pending_focus: None,
            event_handler: None,
            pending_outbound: Vec::new(),
            wake_state,
            alive,
            root_id: None,
            quitting: false,
            window_of: HashMap::new(),
            content_size_cache: None,
            main_showing: false,
            keyboard_frame: None,
            laying_out_content: false,
            keyboard_observer,
        }
    }

    pub(crate) fn mtm(&self) -> MainThreadMarker {
        self.mtm
    }

    pub(crate) fn kind_of(&self, id: EltId) -> Option<WidgetKind> {
        self.kinds.get(&id).copied()
    }

    /// Keep a native target/delegate object alive for `id` and teach the
    /// callback dispatcher which node it belongs to.
    fn retain_target<T: targets::BackendCallback + 'static>(&mut self, id: EltId, target: T) {
        let ptr = target.callback_ptr();
        self.object_ids.insert(ptr, id);
        self.targets.entry(id).or_default().push(Box::new(target));
    }

    pub(crate) fn is_echoing(&self) -> bool {
        self.suppress_echo
    }

    /// The node a retained target belongs to, for callbacks that only carry the
    /// native object.
    pub(crate) fn id_of_target(&self, object: usize) -> Option<EltId> {
        self.object_ids.get(&object).copied()
    }

    /// Invoke the installed event handler.
    ///
    /// The handler is owned by `self` yet needs `&mut self` to push updates
    /// back, so it is called through a raw pointer rather than moved out. This
    /// must stay re-entrant because a native callback can trigger a layout or
    /// another event before it returns.
    pub fn fire_event(&mut self, id: EltId, event: Event) {
        let Some(handler) = self.event_handler.as_mut() else {
            return;
        };
        let handler: *mut Box<dyn FnMut(&mut IosBackend, EltId, Event)> = handler;
        // SAFETY: `handler` points into `self.event_handler`, which is not
        // moved or replaced for the duration of this call.
        unsafe { (*handler)(self, id, event) };
    }

    /// Fire `event` on the node whose native target `object` is.
    pub fn fire_target_event(&mut self, object: usize, event: Event) {
        if let Some(id) = self.id_of_target(object) {
            self.fire_event(id, event);
        }
    }

    /// The responder behind a widget: text areas and composite controls keep
    /// their editable view in a child, so unwrap to the view UIKit accepts.
    fn focus_target(&self, view: &Retained<UIView>) -> Retained<UIView> {
        if view.downcast_ref::<UITextField>().is_some()
            || view.downcast_ref::<UITextView>().is_some()
        {
            return view.clone();
        }
        let subviews = view.subviews();
        for index in 0..subviews.count() {
            let child = subviews.objectAtIndex(index);
            if child.downcast_ref::<UITextField>().is_some()
                || child.downcast_ref::<UITextView>().is_some()
            {
                return child;
            }
        }
        view.clone()
    }

    fn focus_widget(&mut self, id: EltId) {
        let Some(view) = self.widgets.get(&id).cloned() else {
            return;
        };
        let window = self.window_of.get(&id).copied();
        if self.focused_widget != Some(id) {
            self.release_previous_window_shift(window);
        }
        self.focused_widget = Some(id);
        let responder = self.focus_target(&view);
        let _ = responder.becomeFirstResponder();
        self.ensure_focused_visible();
    }

    /// Release the keyboard shift of the previously focused widget's window when
    /// focus moves to a widget in another window.
    fn release_previous_window_shift(&mut self, new_window: Option<EltId>) {
        let Some(previous) = self.focused_widget else {
            return;
        };
        let Some(previous_window) = self.window_of.get(&previous).copied() else {
            return;
        };
        if Some(previous_window) == new_window {
            return;
        }
        if self.window_shift(previous_window) != 0.0 {
            self.set_window_shift(previous_window, 0.0);
            self.relayout_window(previous_window, false);
        }
    }

    /// Called by native text controls when editing begins.
    pub(crate) fn on_widget_focus_begin(&mut self, id: EltId) {
        if !self.widgets.contains_key(&id) {
            return;
        }
        let window = self.window_of.get(&id).copied();
        if self.focused_widget != Some(id) {
            self.release_previous_window_shift(window);
        }
        self.focused_widget = Some(id);
        self.ensure_focused_visible();
    }

    /// Called when an editor loses focus; release that widget window's
    /// keyboard-induced shift so the next layout starts from the normal origin.
    pub(crate) fn on_widget_focus_end(&mut self, id: EltId) {
        if self.focused_widget == Some(id) {
            self.focused_widget = None;
            if let Some(window_id) = self.window_of.get(&id).copied() {
                if self.window_shift(window_id) != 0.0 {
                    self.set_window_shift(window_id, 0.0);
                    self.relayout_window(window_id, false);
                }
            }
        }
    }

    fn main_window_id(&self) -> Option<EltId> {
        self.window_stack.iter().copied().find(|id| {
            self.windows
                .get(id)
                .is_some_and(|entry| entry.controller.is_none())
        })
    }

    fn window_shift(&self, id: EltId) -> f64 {
        self.windows
            .get(&id)
            .map_or(0.0, |entry| entry.keyboard_shift)
    }

    fn set_window_shift(&mut self, id: EltId, shift: f64) -> bool {
        let Some(entry) = self.windows.get_mut(&id) else {
            return false;
        };
        if (entry.keyboard_shift - shift).abs() <= f64::EPSILON {
            return false;
        }
        entry.keyboard_shift = shift;
        true
    }

    fn relayout_window(&mut self, window_id: EltId, notify: bool) {
        let is_dialog = self
            .windows
            .get(&window_id)
            .is_some_and(|entry| entry.controller.is_some());
        if is_dialog {
            self.layout_dialog_window(window_id, notify);
        } else {
            let _ = self.layout_content_view();
        }
    }

    fn has_on_screen_dialog(&self) -> bool {
        self.windows
            .values()
            .any(|entry| entry.on_screen && entry.controller.is_some())
    }

    fn view_window_on_screen(&self, view: &UIView) -> bool {
        let Some(window) = view.window() else {
            return false;
        };
        if Retained::as_ptr(&window) as usize != Retained::as_ptr(&self.main_window) as usize {
            return false;
        }
        self.windows.values().any(|entry| {
            entry.on_screen
                && (Retained::as_ptr(&entry.content) as usize == view as *const UIView as usize
                    || view.isDescendantOfView(&entry.content))
        })
    }

    fn apply_pending_focus(&mut self) {
        let Some(id) = self.pending_focus else {
            return;
        };
        if !self.widgets.contains_key(&id) {
            self.pending_focus = None;
            return;
        }
        let Some(window_id) = self.window_of.get(&id).copied() else {
            return;
        };
        let Some(entry) = self.windows.get(&window_id) else {
            return;
        };
        if !entry.on_screen {
            return;
        }
        let ready = if let Some(controller) = &entry.controller {
            // A dialog must have its view attached to a window before we
            // consume its pending focus; consuming early loses the responder.
            controller
                .as_super()
                .viewIfLoaded()
                .and_then(|view| view.window())
                .is_some()
        } else {
            self.main_content.window().is_some()
        };
        if !ready {
            return;
        }
        self.pending_focus = None;
        self.focus_widget(id);
    }

    fn native_parent(&self) -> Option<Retained<UIView>> {
        self.window_stack
            .last()
            .and_then(|id| self.windows.get(id))
            .map(|entry| entry.content.clone())
    }

    fn create_window(&mut self, id: EltId) {
        if self.main_registered {
            let mtm = self.mtm;
            let controller = targets::DialogViewController::new(mtm, self as *mut IosBackend, id);
            let vc: &UIViewController = controller.as_super();
            let root_view = vc.view().expect("UIViewController creates a default view");
            root_view.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
            root_view.setOpaque(true);
            let content = UIView::initWithFrame(
                mtm.alloc::<UIView>(),
                CGRect::new(CGPoint::ZERO, CGSize::new(320.0, 200.0)),
            );
            content.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
            content.setOpaque(true);
            content.setAutoresizingMask(objc2_ui_kit::UIViewAutoresizing::None);
            root_view.addSubview(&content);
            configure_dialog_content(&controller, (320, 200), mtm);
            self.windows.insert(
                id,
                WindowEntry {
                    content: content.clone(),
                    controller: Some(controller),
                    on_screen: false,
                    declared_size: (320, 200),
                    keyboard_shift: 0.0,
                },
            );
            self.window_stack.push(id);
            self.kinds.insert(id, WidgetKind::Window);
            self.widgets.insert(id, content);
            self.window_of.insert(id, id);
            chrome::shortcuts::refresh(self);
        } else {
            self.main_registered = true;
            self.windows.insert(
                id,
                WindowEntry {
                    content: self.main_content.clone(),
                    controller: None,
                    on_screen: false,
                    declared_size: (0, 0),
                    keyboard_shift: 0.0,
                },
            );
            self.window_stack.push(id);
            self.kinds.insert(id, WidgetKind::Window);
            self.widgets.insert(id, self.main_content.clone());
            self.window_of.insert(id, id);
        }
    }

    fn create_widget(&mut self, id: EltId, parent: Option<EltId>, kind: WidgetKind) {
        if kind == WidgetKind::Window {
            widgets::create_window(self, id);
            self.register_widget_parent(id, parent);
            return;
        }
        let Some(native_parent) = self.native_parent() else {
            return;
        };
        let view = widgets::create(self, id, &native_parent, kind);
        self.widgets.insert(id, view);
        self.kinds.insert(id, kind);
        self.register_widget_parent(id, parent);
        if let Some(window) = parent
            .and_then(|parent| self.window_of.get(&parent).copied())
            .or_else(|| self.window_stack.last().copied())
        {
            self.window_of.insert(id, window);
        }

        // Splitters own their pane subviews; reparent direct logical children
        // the same way the AppKit port does.
        if let Some(parent) = parent {
            if self.kinds.get(&parent) == Some(&WidgetKind::Splitter) {
                widgets::adopt_splitter_child(self, parent, id);
            }
        }
        self.apply_widget_visibility(id);
    }

    fn register_widget_parent(&mut self, id: EltId, parent: Option<EltId>) {
        self.widget_parents.insert(id, parent);
        self.widget_visible.insert(id, true);
        if let Some(parent) = parent {
            self.widget_children.entry(parent).or_default().push(id);
        }
    }

    fn unregister_widget(&mut self, id: EltId) {
        if let Some(Some(parent)) = self.widget_parents.remove(&id) {
            if let Some(children) = self.widget_children.get_mut(&parent) {
                children.retain(|&child| child != id);
            }
        }
        if let Some(children) = self.widget_children.remove(&id) {
            for child in children {
                if let Some(parent) = self.widget_parents.get_mut(&child) {
                    *parent = None;
                }
            }
        }
        self.widget_visible.remove(&id);
    }

    /// Whether `id` and every logical ancestor currently have `Visible = true`.
    pub(crate) fn widget_effectively_visible(&self, id: EltId) -> bool {
        let mut current = Some(id);
        while let Some(node) = current {
            if !self.widget_visible.get(&node).copied().unwrap_or(true) {
                return false;
            }
            current = self.widget_parents.get(&node).copied().flatten();
        }
        true
    }

    /// Push effective visibility down from `root`: a node is shown only when it
    /// and all of its logical ancestors are visible. This hides descendants of
    /// a hidden page/container even though their native views are flat
    /// siblings under the window content view.
    fn apply_widget_visibility(&self, root: EltId) {
        let parent_visible = self
            .widget_parents
            .get(&root)
            .copied()
            .flatten()
            .is_none_or(|parent| self.widget_effectively_visible(parent));
        let mut stack = vec![(root, parent_visible)];
        while let Some((id, ancestors_visible)) = stack.pop() {
            let own_visible = self.widget_visible.get(&id).copied().unwrap_or(true);
            let visible = ancestors_visible && own_visible;
            if let Some(view) = self.widgets.get(&id) {
                view.setHidden(!visible);
            }
            if let Some(children) = self.widget_children.get(&id) {
                for &child in children.iter().rev() {
                    stack.push((child, visible));
                }
            }
        }
    }

    fn set_widget_visible(&mut self, id: EltId, visible: bool) {
        self.widget_visible.insert(id, visible);
        self.apply_widget_visibility(id);
    }

    fn destroy_widget(&mut self, id: EltId) {
        // Let a splitter give a destroyed pane's space back while both views
        // are still reachable through `widgets`.
        widgets::forget_splitter_widget(self, id);
        // Detach the callback contexts first so no late action can re-enter a
        // backend whose widget is being torn down. Keep the objects alive in
        // `removed_targets` until the view has been disarmed below.
        let removed_targets = if let Some(objects) = self.targets.remove(&id) {
            for object in &objects {
                let ptr = object.callback_ptr();
                object.detach_backend();
                self.object_ids.remove(&ptr);
            }
            objects
        } else {
            Vec::new()
        };
        // Clear native delegates/targets/gesture recognizers and per-view
        // backend pointers.
        if let Some(view) = self.widgets.get(&id).cloned() {
            widgets::detach_view(&view);
        }
        let was_window = self.kinds.get(&id) == Some(&WidgetKind::Window);
        if was_window {
            if let Some(entry) = self.windows.remove(&id) {
                if let Some(controller) = entry.controller {
                    for modal in &mut self.modals {
                        if modal.window == id && !modal.done {
                            modal.done = true;
                            modal.accepted = false;
                        }
                    }
                    controller.clear_backend();
                    controller.set_key_commands(Vec::new());
                    let vc: &UIViewController = controller.as_super();
                    if vc.presentingViewController().is_some() {
                        vc.dismissViewControllerAnimated_completion(false, None);
                    }
                    retire_native_object(controller);
                }
            }
            self.window_stack.retain(|&entry| entry != id);
            self.window_shortcuts.remove(&id);
            if self.content_size_cache.is_some() {
                self.content_size_cache = None;
            }
        }
        let had_widget_shortcuts = self.widget_shortcuts.remove(&id).is_some();
        if self.focused_widget == Some(id) {
            self.focused_widget = None;
            if let Some(window_id) = self.window_of.get(&id).copied() {
                self.set_window_shift(window_id, 0.0);
            }
        }
        if let Some(view) = self.widgets.remove(&id) {
            view.removeFromSuperview();
            retire_native_object(view);
        }
        self.kinds.remove(&id);
        self.unregister_widget(id);
        self.texts.remove(&id);
        self.sel_ranges.remove(&id);
        self.window_of.remove(&id);
        if self.pending_focus == Some(id) {
            self.pending_focus = None;
        }
        widgets::forget_widget(self, id);
        for object in removed_targets {
            retire_callback(object);
        }
        if was_window || had_widget_shortcuts {
            chrome::shortcuts::refresh(self);
        }
    }

    fn apply_prop(&mut self, id: EltId, prop: PropKind, value: PropValue) {
        let Some(kind) = self.kinds.get(&id).copied() else {
            return;
        };
        let Some(view) = self.widgets.get(&id).cloned() else {
            return;
        };

        if kind == WidgetKind::Window {
            match (&prop, &value) {
                (PropKind::Title, PropValue::Text(title)) => {
                    if self.window_stack.first() == Some(&id) {
                        self.root_controller
                            .setTitle(Some(&support::ns_string(title)));
                    } else if let Some(entry) = self.windows.get(&id) {
                        if let Some(controller) = &entry.controller {
                            controller
                                .as_super()
                                .setTitle(Some(&support::ns_string(title)));
                        }
                    }
                }
                (PropKind::Geometry, PropValue::Rect(rect)) => {
                    if self.window_stack.first() != Some(&id) {
                        let presented = self.windows.get(&id).is_some_and(|entry| {
                            entry.on_screen
                                || entry.controller.as_ref().is_some_and(|controller| {
                                    controller.as_super().presentingViewController().is_some()
                                })
                        });
                        // Once a dialog has been presented, layout-driven root
                        // Geometry must not overwrite its declared size,
                        // preferredContentSize/presentation style or the
                        // safe-area/keyboard frame owned by layout_dialog_window.
                        if !presented {
                            let mtm = self.mtm;
                            let size = (rect.width.max(1), rect.height.max(1));
                            let controller = self.windows.get_mut(&id).and_then(|entry| {
                                entry.declared_size = size;
                                entry.controller.clone()
                            });
                            if let Some(controller) = controller {
                                configure_dialog_content(&controller, size, mtm);
                            }
                        }
                    }
                }
                // The main window fills the screen; MinimumSize is satisfied
                // by the safe-area content view / modal sheet constraints.
                (PropKind::MinimumSize, _) => {}
                _ => {}
            }
            return;
        }

        // A split view's panes are sized by the splitter, not by the layout:
        // their window-absolute rectangles become shares and are consumed.
        if let (PropKind::Geometry, PropValue::Rect(_)) = (&prop, &value) {
            widgets::refresh_splitter_frames(self);
        }
        if let (PropKind::Geometry, PropValue::Rect(rect)) = (&prop, &value) {
            if widgets::layout_splitter_pane(self, id, *rect) {
                return;
            }
        }
        if let (PropKind::Visible, PropValue::Bool(visible)) = (&prop, &value) {
            widgets::set_splitter_pane_visible(self, id, *visible);
            self.set_widget_visible(id, *visible);
            return;
        }

        if widgets::apply(self, id, &view, prop, &value) {
            return;
        }

        match (&prop, &value) {
            (PropKind::Text, PropValue::Text(text)) => {
                let unchanged = self.texts.get(&id) == Some(text);
                self.texts.insert(id, text.clone());
                match kind {
                    WidgetKind::Button => {
                        if let Some(button) = view.downcast_ref::<UIButton>() {
                            widgets::button::set_title(button, text);
                        }
                    }
                    WidgetKind::Text => {
                        if let Some(label) = view.downcast_ref::<UILabel>() {
                            if !unchanged || label.text().is_none() {
                                label.setText(Some(&support::ns_string(text)));
                            }
                            widgets::refresh_text(id, &view);
                        }
                    }
                    _ => {}
                }
            }
            (PropKind::Geometry, PropValue::Rect(rect)) => {
                view.setFrame(support::ui_rect(*rect));
            }
            (PropKind::Enabled, PropValue::Bool(enabled)) => {
                if let Some(control) = view.downcast_ref::<UIControl>() {
                    control.setEnabled(*enabled);
                } else if let Some(text_view) = view.downcast_ref::<UITextView>() {
                    text_view.setEditable(*enabled);
                    text_view.setSelectable(*enabled);
                    text_view.setUserInteractionEnabled(*enabled);
                } else if let Some(label) = view.downcast_ref::<UILabel>() {
                    label.setEnabled(*enabled);
                } else {
                    view.setUserInteractionEnabled(*enabled);
                }
            }
            (PropKind::FgColor, PropValue::Color(color)) => {
                let ui_color = if *color == Color::Inherit {
                    None
                } else {
                    Some(support::ui_color(*color))
                };
                if let Some(label) = view.downcast_ref::<UILabel>() {
                    // SAFETY: main-thread UIKit call; UILabel has no locking.
                    unsafe { label.setTextColor(ui_color.as_deref()) };
                } else if let Some(field) = view.downcast_ref::<UITextField>() {
                    field.setTextColor(ui_color.as_deref());
                } else if let Some(text_view) = view.downcast_ref::<UITextView>() {
                    text_view.setTextColor(ui_color.as_deref());
                } else if let Some(button) = view.downcast_ref::<UIButton>() {
                    if let Some(config) = button.configuration() {
                        config.setBaseForegroundColor(ui_color.as_deref());
                        button.setConfiguration(Some(&config));
                    } else {
                        button.setTitleColor_forState(ui_color.as_deref(), UIControlState::Normal);
                    }
                }
            }
            (PropKind::BgColor, PropValue::Color(color)) => {
                if *color == Color::Inherit {
                    view.setBackgroundColor(None);
                } else {
                    view.setBackgroundColor(Some(&support::ui_color(*color)));
                }
            }
            (PropKind::Align, PropValue::Text(align)) => {
                let text_alignment = support::parse_alignment(align);
                if let Some(label) = view.downcast_ref::<UILabel>() {
                    label.setTextAlignment(text_alignment);
                } else if let Some(field) = view.downcast_ref::<UITextField>() {
                    field.setTextAlignment(text_alignment);
                } else if let Some(text_view) = view.downcast_ref::<UITextView>() {
                    text_view.setTextAlignment(text_alignment);
                } else if let Some(control) = view.downcast_ref::<UIControl>() {
                    let horizontal = match align.trim().to_ascii_lowercase().as_str() {
                        "center" | "centre" => UIControlContentHorizontalAlignment::Center,
                        "right" | "end" => UIControlContentHorizontalAlignment::Right,
                        _ => UIControlContentHorizontalAlignment::Left,
                    };
                    control.setContentHorizontalAlignment(horizontal);
                }
            }
            (PropKind::Tooltip, PropValue::Text(text)) => {
                if let Some(control) = view.downcast_ref::<UIControl>() {
                    control.setToolTip(Some(&support::ns_string(text)));
                }
                view.setAccessibilityHint(Some(&support::ns_string(text)), self.mtm);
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
                    } else {
                        if self.pending_focus == Some(id) {
                            self.pending_focus = None;
                        }
                        if self.focused_widget == Some(id) {
                            self.on_widget_focus_end(id);
                        }
                        let responder = self.focus_target(&view);
                        if responder.isFirstResponder() {
                            let _ = responder.resignFirstResponder();
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn top_content_inset(&self, root_view: &UIView) -> f64 {
        let mut top = root_view.safeAreaInsets().top.max(0.0);
        if let Some((true, toolbar_height)) = chrome::toolbar_layout() {
            top += toolbar_height;
        }
        top
    }

    fn keyboard_overlap(&self, root_view: &UIView) -> f64 {
        let Some(frame) = self.keyboard_frame else {
            return 0.0;
        };
        let bounds = root_view.bounds();
        if bounds.size.width <= 0.0 || bounds.size.height <= 0.0 {
            return 0.0;
        }
        // Keyboard notification frames are in screen coordinates; convert
        // screen -> window -> root view instead of assuming window == screen.
        let in_root = support::screen_rect_to_view(frame, root_view);
        let keyboard_top = in_root.origin.y.max(bounds.origin.y);
        let bottom = bounds.origin.y + bounds.size.height;
        let overlap = bottom - keyboard_top;
        if overlap.is_finite() {
            overlap.clamp(0.0, bounds.size.height)
        } else {
            0.0
        }
    }

    fn layout_content_view(&mut self) -> (i32, i32) {
        if self.laying_out_content {
            return self.content_size_cache.unwrap_or((0, 0));
        }
        self.laying_out_content = true;
        let result = self.layout_content_view_inner();
        self.laying_out_content = false;
        result
    }

    fn layout_content_view_inner(&mut self) -> (i32, i32) {
        let Some(root_view) = self.root_controller.view() else {
            return (0, 0);
        };
        let bounds = root_view.bounds();
        let insets = root_view.safeAreaInsets();
        let width = (bounds.size.width - insets.left - insets.right).max(0.0);
        let mut top_inset = insets.top.max(0.0);
        let mut bottom_inset = insets.bottom.max(0.0);
        if let Some((is_top, toolbar_height)) = chrome::toolbar_layout() {
            if is_top {
                top_inset += toolbar_height;
            } else {
                bottom_inset += toolbar_height;
            }
        }
        let keyboard_overlap = self.keyboard_overlap(&root_view);
        if keyboard_overlap > 0.0 {
            bottom_inset = bottom_inset.max(keyboard_overlap);
        }
        let height = (bounds.size.height - top_inset - bottom_inset).max(0.0);
        let max_shift = top_inset.max(0.0);
        let main_window = self.main_window_id();
        let current_shift = main_window.map_or(0.0, |id| self.window_shift(id));
        let shift = current_shift.clamp(0.0, max_shift);
        if let Some(id) = main_window {
            self.set_window_shift(id, shift);
        }
        let origin = CGPoint::new(
            bounds.origin.x + insets.left,
            bounds.origin.y + top_inset - shift,
        );
        let target = CGRect::new(origin, CGSize::new(width, height));
        let current = self.main_content.frame();
        if (current.origin.x - target.origin.x).abs() > 0.01
            || (current.origin.y - target.origin.y).abs() > 0.01
            || (current.size.width - target.size.width).abs() > 0.01
            || (current.size.height - target.size.height).abs() > 0.01
        {
            self.main_content.setFrame(target);
        }
        chrome::layout_toolbar(&root_view);
        (width.round() as i32, height.round() as i32)
    }

    /// Recompute the available content area and emit `Resized` when its size
    /// changed. The frame is always updated even if the size did not change.
    pub(crate) fn refresh_content_layout(&mut self, notify: bool) {
        let size = self.layout_content_view();
        if self.content_size_cache != Some(size) {
            let had_size = self.content_size_cache.is_some();
            self.content_size_cache = Some(size);
            if notify && had_size {
                if let Some(root) = self.root_id {
                    self.fire_event(root, Event::Resized);
                }
            }
        }
        if self.keyboard_frame.is_some() {
            self.ensure_focused_visible();
        }
    }

    /// Fit a presented dialog's content view inside its controller's safe area
    /// and above the keyboard. Unlike the main window, the dialog controller's
    /// root view is the presented sheet/full-screen surface, so its own bounds
    /// and safe-area insets define the available rectangle. This is the sole
    /// writer of a dialog content view's frame: the safe-area origin is always
    /// recomputed on the main thread and keyboard avoidance shifts it upward
    /// without resetting it to the root origin.
    pub(crate) fn layout_dialog_window(&mut self, id: EltId, notify: bool) {
        let Some((content, controller, current_shift)) = self.windows.get(&id).and_then(|entry| {
            entry.controller.as_ref().map(|controller| {
                (
                    entry.content.clone(),
                    controller.clone(),
                    entry.keyboard_shift,
                )
            })
        }) else {
            return;
        };
        let Some(root_view) = controller.as_super().viewIfLoaded() else {
            return;
        };
        let bounds = root_view.bounds();
        if bounds.size.width <= 0.0 || bounds.size.height <= 0.0 {
            return;
        }
        let insets = root_view.safeAreaInsets();
        let keyboard_overlap = self.keyboard_overlap(&root_view);
        let max_shift = insets.top.max(0.0);
        let shift = current_shift.clamp(0.0, max_shift);
        self.set_window_shift(id, shift);
        let x = bounds.origin.x + insets.left.max(0.0);
        let y = bounds.origin.y + insets.top.max(0.0) - shift;
        let width = (bounds.size.width - insets.left.max(0.0) - insets.right.max(0.0)).max(0.0);
        let bottom = insets.bottom.max(0.0).max(keyboard_overlap);
        let height = (bounds.size.height - insets.top.max(0.0) - bottom).max(0.0);
        let target = CGRect::new(CGPoint::new(x, y), CGSize::new(width, height));
        let old = content.frame();
        let size_changed = (old.size.width - target.size.width).abs() > 0.5
            || (old.size.height - target.size.height).abs() > 0.5;
        if (old.origin.x - target.origin.x).abs() > 0.01
            || (old.origin.y - target.origin.y).abs() > 0.01
            || size_changed
        {
            content.setFrame(target);
        }
        if notify && size_changed && self.windows.get(&id).is_some_and(|entry| entry.on_screen) {
            self.fire_event(id, Event::Resized);
        }
    }

    pub(crate) fn on_dialog_layout_change(&mut self, id: EltId) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        self.layout_dialog_window(id, true);
    }

    /// Keep the focused native responder above the keyboard. Layout normally
    /// makes room by shrinking the content view; if a fixed/large widget still
    /// extends below the keyboard, shift the content view of the window that
    /// owns the focused widget (main window or presented dialog controller
    /// root), leaving the other windows untouched.
    pub(crate) fn ensure_focused_visible(&mut self) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        let Some(focused_id) = self.focused_widget else {
            return;
        };
        let Some(view) = self.widgets.get(&focused_id).cloned() else {
            return;
        };
        let Some(window_id) = self
            .window_of
            .get(&focused_id)
            .copied()
            .or_else(|| self.main_window_id())
        else {
            return;
        };
        let Some(entry) = self.windows.get(&window_id) else {
            return;
        };
        if !entry.on_screen {
            return;
        }
        let controller = entry.controller.clone();
        let is_dialog = controller.is_some();
        if !is_dialog && self.has_on_screen_dialog() {
            // Keep the main content behind a modal dialog unaffected while
            // the dialog owns focus/keyboard avoidance.
            return;
        }
        let root_view = if let Some(controller) = controller {
            match controller.as_super().viewIfLoaded() {
                Some(view) => view,
                None => return,
            }
        } else {
            match self.root_controller.view() {
                Some(view) => view,
                None => return,
            }
        };
        let overlap = self.keyboard_overlap(&root_view);
        let current_shift = self.window_shift(window_id);
        if overlap <= 0.0 {
            if current_shift != 0.0 {
                self.set_window_shift(window_id, 0.0);
                self.relayout_window(window_id, false);
            }
            return;
        }
        let responder = self.focus_target(&view);
        let frame = responder.convertRect_toView(responder.bounds(), Some(&root_view));
        let root_bounds = root_view.bounds();
        let visible_bottom = root_bounds.origin.y + root_bounds.size.height - overlap;
        // `frame` already includes the current content shift; undo it to find
        // where the widget would sit in the unshifted content view.
        let unshifted_bottom = frame.origin.y + current_shift + frame.size.height;
        let overflow = unshifted_bottom - visible_bottom;
        let max_shift = if is_dialog {
            root_view.safeAreaInsets().top.max(0.0)
        } else {
            self.top_content_inset(&root_view).max(0.0)
        };
        let desired = if overflow.is_finite() && overflow > 0.0 {
            overflow.min(max_shift)
        } else {
            0.0
        };
        if (desired - current_shift).abs() > 0.5 {
            self.set_window_shift(window_id, desired);
            self.relayout_window(window_id, false);
        }
    }

    /// Called from the keyboard notification observer (main thread).
    pub(crate) fn on_keyboard_frame(&mut self, frame: Option<CGRect>) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        self.keyboard_frame = frame;
        let dialogs: Vec<EltId> = self
            .windows
            .iter()
            .filter(|(_, entry)| entry.on_screen && entry.controller.is_some())
            .map(|(&id, _)| id)
            .collect();
        if !dialogs.is_empty() {
            // A presented dialog owns the keyboard and avoidance. Re-layout
            // only the dialogs so the main content behind the modal stays put.
            for id in dialogs {
                let overlap = self
                    .windows
                    .get(&id)
                    .and_then(|entry| entry.controller.as_ref())
                    .and_then(|controller| controller.as_super().viewIfLoaded())
                    .map(|view| self.keyboard_overlap(&view))
                    .unwrap_or(0.0);
                if overlap <= 0.0 {
                    self.set_window_shift(id, 0.0);
                }
                self.layout_dialog_window(id, true);
            }
            if self.keyboard_frame.is_some() {
                self.ensure_focused_visible();
            } else if self.main_showing {
                // Keyboard hid while the dialog is up: restore the main content
                // area if an earlier keyboard state had shrunk it.
                if let Some(main) = self.main_window_id() {
                    self.set_window_shift(main, 0.0);
                }
                self.refresh_content_layout(true);
            }
            return;
        }
        if self.keyboard_overlap_for_root() <= 0.0 {
            if let Some(main) = self.main_window_id() {
                self.set_window_shift(main, 0.0);
            }
        }
        if self.main_showing {
            self.refresh_content_layout(true);
        } else if self.keyboard_frame.is_some() {
            self.ensure_focused_visible();
        }
    }

    fn keyboard_overlap_for_root(&self) -> f64 {
        self.root_controller
            .view()
            .map(|view| self.keyboard_overlap(&view))
            .unwrap_or(0.0)
    }

    /// `viewDidLayoutSubviews:` — the safe area or screen size changed.
    pub(crate) fn on_layout_change(&mut self) {
        if !self.main_showing || self.laying_out_content {
            return;
        }
        self.refresh_content_layout(true);
        let dialogs: Vec<EltId> = self
            .windows
            .iter()
            .filter(|(_, entry)| entry.on_screen && entry.controller.is_some())
            .map(|(&id, _)| id)
            .collect();
        for id in dialogs {
            self.layout_dialog_window(id, true);
        }
    }

    /// `viewWillTransitionToSize:withTransitionCoordinator:` — orientation or
    /// multitasking resize. UIKit delivers the final layout through
    /// `viewDidLayoutSubviews`; refresh here as well so cached metrics are not
    /// left stale for the transition's first frame.
    pub(crate) fn on_interface_orientation_change(&mut self) {
        if MainThreadMarker::new().is_none() || !self.main_showing {
            return;
        }
        if let Some(root_view) = self.root_controller.view() {
            update_active_traits_from_view(&root_view);
            root_view.setNeedsLayout();
            let _ = crate::theme::current();
        }
        self.refresh_content_layout(true);
    }

    /// `traitCollectionDidChange:` — refresh the active traits and theme
    /// snapshot, repaint appearance-aware views and trigger a layout flush.
    pub(crate) fn on_trait_collection_change(&mut self, traits: Option<&UITraitCollection>) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        if let Some(traits) = traits {
            store_active_traits(traits);
        } else if let Some(root_view) = self.root_controller.view() {
            update_active_traits_from_view(&root_view);
        }
        let _ = crate::theme::current();
        let background = UIColor::systemBackgroundColor();
        self.main_window.setBackgroundColor(Some(&background));
        if let Some(root_view) = self.root_controller.view() {
            root_view.setBackgroundColor(Some(&background));
            root_view.setNeedsDisplay();
        }
        self.main_content.setBackgroundColor(Some(&background));
        for entry in self.windows.values() {
            entry.content.setBackgroundColor(Some(&background));
            entry.content.setNeedsDisplay();
        }
        for view in self.widgets.values() {
            view.setNeedsDisplay();
        }
        for entry in self.windows.values() {
            if let Some(controller) = &entry.controller {
                if let Some(view) = controller.as_super().viewIfLoaded() {
                    view.setBackgroundColor(Some(&background));
                    view.setNeedsDisplay();
                }
            }
        }
        let dialogs: Vec<EltId> = self
            .windows
            .iter()
            .filter(|(_, entry)| entry.on_screen && entry.controller.is_some())
            .map(|(&id, _)| id)
            .collect();
        if !self.main_showing {
            for id in dialogs {
                self.layout_dialog_window(id, true);
            }
            return;
        }
        if let Some(root) = self.root_id {
            self.fire_event(root, Event::Resized);
        }
        for id in dialogs {
            self.layout_dialog_window(id, true);
        }
        self.ensure_focused_visible();
    }

    /// The innermost presented view controller, or `None` when the root view
    /// is not in a window yet.
    pub(crate) fn top_presenter(&self) -> Option<Retained<UIViewController>> {
        let root_view = self.root_controller.viewIfLoaded()?;
        if root_view.window().is_none() {
            return None;
        }
        let mut top: Retained<UIViewController> = self.root_controller.clone().into_super();
        while let Some(presented) = top.presentedViewController() {
            top = presented;
        }
        if top.viewIfLoaded().and_then(|view| view.window()).is_none() {
            return None;
        }
        Some(top)
    }

    pub(crate) fn main_content_view(&self) -> Retained<UIView> {
        self.main_content.clone()
    }

    pub(crate) fn on_key_command(&mut self, token: usize, flags: UIKeyModifierFlags) {
        chrome::shortcuts::handle_key_command(self, token, flags);
    }

    fn on_wake(&mut self) {
        // A dialog swaps the active view/tree; route the Tick to the innermost
        // modal window so its mpsc messages are drained while it is up.
        let target = self
            .modals
            .last()
            .map(|modal| modal.window)
            .or(self.root_id);
        if let Some(root) = target {
            self.fire_event(root, Event::Tick);
        }
    }

    fn post_wake(&self) {
        if !self.alive.load(Ordering::SeqCst) {
            return;
        }
        self.wake_state.signal();
    }

    /// Force a fresh main-run-loop Tick even if the coalescing latch is set.
    /// Used at modal boundaries so a dialog's initial drain and the main view's
    /// post-dialog drain cannot be swallowed by an earlier pending wake.
    fn force_wake(&self) {
        if !self.alive.load(Ordering::SeqCst) {
            return;
        }
        self.wake_state.pending.store(true, Ordering::SeqCst);
        self.post_wake();
    }

    fn write_snapshot(&self, path: &Path) {
        let Some(root_view) = self.root_controller.view() else {
            eprintln!("rsfusion: snapshot: no root view");
            return;
        };
        self.main_window.layoutIfNeeded();
        root_view.layoutIfNeeded();
        let bounds = root_view.bounds();
        if bounds.size.width <= 0.0 || bounds.size.height <= 0.0 {
            eprintln!("rsfusion: snapshot: empty root view");
            return;
        }
        let renderer = UIGraphicsImageRenderer::initWithSize(
            self.mtm.alloc::<UIGraphicsImageRenderer>(),
            bounds.size,
        );
        let view = root_view.clone();
        let block: block2::RcBlock<dyn Fn(NonNull<UIGraphicsImageRendererContext>)> =
            block2::RcBlock::new(move |_ctx: NonNull<UIGraphicsImageRendererContext>| {
                support::guard_callback(|| {
                    let _ = view.drawViewHierarchyInRect_afterScreenUpdates(bounds, true);
                });
            });
        // SAFETY: the block is alive for the duration of the synchronous
        // `PNGDataWithActions:` call and has the exact expected signature.
        let data: Retained<NSData> =
            unsafe { renderer.PNGDataWithActions(block2::RcBlock::as_ptr(&block)) };
        let (wrote, written_path) = write_png_robustly(&data, path);
        eprintln!(
            "rsfusion: snapshot {} ({} bytes, {} widgets, content {}x{}) wrote={}",
            written_path.display(),
            data.length(),
            self.widgets.len(),
            bounds.size.width,
            bounds.size.height,
            wrote
        );
    }

    fn request_stop(&mut self) {
        self.quitting = true;
        QUIT_REQUESTED.with(|flag| flag.set(true));
        // Stop the currently active main-loop invocation so a nested
        // `run_in_mode` slice wakes immediately instead of waiting out its
        // timeout. Also wake the main loop in case the stop request arrived
        // while it was waiting.
        if let Some(run_loop) = CFRunLoop::current() {
            run_loop.stop();
        }
        if let Some(run_loop) = CFRunLoop::main() {
            run_loop.stop();
            run_loop.wake_up();
        }
    }
}

/// Write `data` to `path`, creating missing parent directories. If that fails,
/// fall back to the app's temporary directory so the harness still receives a
/// PNG even when the caller passed a bad or unwritable path.
fn write_png_robustly(data: &NSData, path: &Path) -> (bool, PathBuf) {
    fn write_to(data: &NSData, path: &Path) -> bool {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        data.writeToFile_atomically(&support::ns_string(&path.to_string_lossy()), true)
    }
    if write_to(data, path) {
        return (true, path.to_path_buf());
    }
    let mut fallback = snapshot_fallback_path();
    if fallback == path {
        fallback = fallback.with_file_name("rsfusion-snapshot-fallback.png");
    }
    if write_to(data, &fallback) {
        eprintln!(
            "rsfusion: snapshot: could not write {}, wrote {} instead",
            path.display(),
            fallback.display()
        );
        return (true, fallback);
    }
    eprintln!(
        "rsfusion: snapshot: could not write {} or fallback {}",
        path.display(),
        fallback.display()
    );
    (false, path.to_path_buf())
}

impl Drop for IosBackend {
    fn drop(&mut self) {
        let _ = crate::panic_guard::guard(|| self.drop_inner());
    }
}

impl IosBackend {
    fn drop_inner(&mut self) {
        // Detach the cross-thread wake source first, on the main thread.
        // Dropping `event_handler` or native views below can panic; doing this
        // first guarantees no live run-loop source can still reference the
        // backend's `WakeState` or keep CoreFoundation objects alive after an
        // interrupted teardown.
        self.wake_state.detach_source();
        // No callback or queued main-run-loop callout may reach the backend
        // after this point.
        self.alive.store(false, Ordering::SeqCst);
        match self.wake_state.backend.lock() {
            Ok(mut slot) => *slot = 0,
            Err(poisoned) => *poisoned.into_inner() = 0,
        }
        self.event_handler = None;
        let own_ptr = self as *mut IosBackend as usize;
        ACTIVE_BACKEND.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.as_ref().is_some_and(|(ptr, _)| *ptr == own_ptr) {
                *slot = None;
            }
        });
        clear_deferred_jobs();
        let center = NSNotificationCenter::defaultCenter();
        // SAFETY: the observer was registered on the default center above and
        // is still alive here; removeObserver detaches all its registrations.
        unsafe { center.removeObserver(support::as_object(&*self.keyboard_observer)) };
        self.keyboard_observer.clear_backend();
        // Clear controller/page pointers before mutating the window hierarchy.
        self.root_controller.clear_backend();
        self.root_controller.set_key_commands(Vec::new());
        for entry in self.windows.values() {
            if let Some(controller) = &entry.controller {
                controller.clear_backend();
                controller.set_key_commands(Vec::new());
            }
        }
        // Clear every raw backend pointer first, then disarm native callbacks
        // and only afterwards drop the retained callback objects.
        for objects in self.targets.values() {
            for object in objects {
                object.detach_backend();
            }
        }
        for view in self.widgets.values() {
            widgets::detach_view(view);
        }
        self.targets.clear();
        self.object_ids.clear();
        // Remove modeless progress overlays and native chrome while the window
        // hierarchy is still valid, and detach their targets.
        dialogs::close_progress_dialogs();
        chrome::shutdown();
        for entry in self.windows.values() {
            if let Some(controller) = &entry.controller {
                if controller.as_super().presentingViewController().is_some() {
                    controller
                        .as_super()
                        .dismissViewControllerAnimated_completion(false, None);
                }
            }
        }
        widgets::clear_side_tables();
        self.widget_parents.clear();
        self.widget_children.clear();
        self.widget_visible.clear();
        clear_retired();
        clear_active_traits();
        self.modals.clear();
        self.main_window.setHidden(true);
        if self.main_window.rootViewController().is_some() {
            self.main_window.setRootViewController(None);
        }
    }
}

impl Default for IosBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl Services for IosBackend {
    fn push_updates(&mut self, updates: Vec<InboundUpdate>) {
        let _busy = BackendBusyGuard::enter();
        widgets::refresh_splitter_frames(self);
        for update in updates {
            match update {
                InboundUpdate::Create { id, parent, kind } => {
                    if self.root_id.is_none() {
                        self.root_id = Some(id);
                    }
                    self.create_widget(id, parent, kind);
                }
                InboundUpdate::Destroy { id } => self.destroy_widget(id),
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
                    }
                    chrome::shortcuts::refresh(self);
                }
            }
        }
        widgets::refresh_splitter_frames(self);
    }

    fn pull_updates(&mut self) -> Vec<OutboundUpdate> {
        std::mem::take(&mut self.pending_outbound)
    }

    fn process_events(&mut self) {
        // `CFRunLoopRun` owns the loop; there is no single-step entry point.
    }

    fn query(&self, id: EltId, what: QueryKind) -> (i32, i32) {
        let kind = self.kinds.get(&id).copied();
        let Some(view) = self.widgets.get(&id) else {
            return support::fallback_query(kind, what);
        };
        if let Some(size) = widgets::query(self, id, view, what) {
            return size;
        }
        match kind {
            Some(WidgetKind::Container | WidgetKind::Window) => (0, 0),
            Some(WidgetKind::Spacer) => (0, 0),
            Some(WidgetKind::HLine) => (0, 2),
            Some(WidgetKind::VLine) => (2, 0),
            _ => support::fallback_query(kind, what),
        }
    }

    fn msgbox(&mut self, kind: MsgBoxKind, title: &str, msg: &str) {
        dialogs::msgbox(self, kind, title, msg);
    }

    fn confirm(&mut self, title: &str, msg: &str) -> bool {
        dialogs::confirm(self, title, msg)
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
        let pasteboard = UIPasteboard::generalPasteboard();
        // SAFETY: main-thread UIKit call; UIPasteboard is marked unsafe only
        // because its properties are not thread-safe.
        unsafe { pasteboard.setString(Some(&support::ns_string(text))) };
    }

    fn get_clipboard_text(&mut self) -> Option<String> {
        let pasteboard = UIPasteboard::generalPasteboard();
        // SAFETY: main-thread UIKit call, as above.
        unsafe { pasteboard.string() }.map(|text| text.to_string())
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

    fn style_name(&self) -> String {
        "ios".to_string()
    }

    fn layout_shares_surplus_without_expanding(&self) -> bool {
        // iPhones are full-screen windows: compact stacks should stay compact
        // at the top/left instead of stretching every button and label to fill
        // the window. Expanding widgets (tables, text areas, spacers) still
        // take the surplus.
        false
    }

    fn layout_shrinks_unexpanded_tracks(&self) -> bool {
        // When content is wider than the phone viewport, shrink non-expanding
        // tracks toward their queried min hints so text wraps/truncates and
        // buttons remain on-screen.
        true
    }

    fn natural_button_size(
        &self,
        text: Option<&str>,
        _icon: Option<&str>,
        _icon_size: i32,
        flat: bool,
    ) -> (i32, i32) {
        let button = UIButton::buttonWithType(UIButtonType::System, self.mtm);
        let config = if flat {
            UIButtonConfiguration::plainButtonConfiguration(self.mtm)
        } else {
            UIButtonConfiguration::filledButtonConfiguration(self.mtm)
        };
        widgets::button::configure_title(&config, text.unwrap_or(""));
        button.setConfiguration(Some(&config));
        let size = button.sizeThatFits(CGSize::new(10_000.0, 10_000.0));
        widgets::size_of(size, QueryKind::SizeHint, 0, widgets::BUTTON_WIDTH_SLACK)
            .unwrap_or((100, 32))
    }

    fn theme(&self) -> crate::theme::Theme {
        resolve_theme()
    }

    fn theme_refresher(&self) -> Option<fn() -> crate::theme::Theme> {
        Some(resolve_theme)
    }

    fn text_metrics_resolver(&self) -> Option<crate::canvas::TextMetricsResolver> {
        Some((ios_measure_text, ios_font_metrics))
    }

    fn measure_text(&self, font: &crate::canvas::FontSpec, text: &str) -> (i32, i32) {
        widgets::measure_text_canvas(font, text)
    }

    fn font_metrics(&self, font: &crate::canvas::FontSpec) -> crate::canvas::FontMetrics {
        widgets::font_metrics_canvas(font)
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
        if !self.alive.load(Ordering::SeqCst) {
            return;
        }
        if self.wake_state.pending.swap(true, Ordering::SeqCst) {
            return;
        }
        self.post_wake();
    }

    fn waker(&self) -> crate::mpsc::Waker {
        let state = Arc::clone(&self.wake_state);
        crate::mpsc::Waker::new(move || {
            if !state.alive.load(Ordering::SeqCst) {
                return;
            }
            if state.pending.swap(true, Ordering::SeqCst) {
                return;
            }
            // The pre-created source is attached to the main run loop; the
            // waker only uses the thread-safe signal + wake-up pair.
            state.signal();
        })
    }

    fn exec_modal(&mut self, id: EltId) -> bool {
        if in_snapshot_mode() {
            eprintln!("rsfusion: snapshot: exec_modal skipped");
            return false;
        }
        if self.quitting || quit_requested() {
            return false;
        }
        let mtm = self.mtm;
        let configured = self.windows.get_mut(&id).and_then(|entry| {
            let controller = entry.controller.clone()?;
            entry.on_screen = true;
            entry.keyboard_shift = 0.0;
            Some((controller, entry.declared_size))
        });
        let Some((controller, size)) = configured else {
            return false;
        };
        let Some(presenter) = self.top_presenter() else {
            if let Some(entry) = self.windows.get_mut(&id) {
                entry.on_screen = false;
            }
            return false;
        };
        {
            let _busy = BackendBusyGuard::enter();
            configure_dialog_content(&controller, size, mtm);
            if controller.as_super().presentingViewController().is_some() {
                if let Some(entry) = self.windows.get_mut(&id) {
                    entry.on_screen = false;
                }
                return false;
            }
            controller.as_super().setModalInPresentation(true);
            presenter.presentViewController_animated_completion(controller.as_super(), true, None);
            self.modals.push(ModalState {
                window: id,
                controller: controller.clone(),
                done: false,
                accepted: false,
            });
        }
        self.layout_dialog_window(id, false);
        // The dialog's initial layout pass ran while it was not yet on_screen,
        // so `content_size()` returned None and used the declared/natural size.
        // Notify it once now that the presented controller's real safe-area
        // content size is available.
        self.fire_event(id, Event::Resized);
        // Guarantee a first Tick inside the dialog even if the main view had a
        // coalesced wake pending before the dialog opened.
        self.force_wake();
        if controller
            .as_super()
            .viewIfLoaded()
            .and_then(|view| view.window())
            .is_some()
        {
            self.apply_pending_focus();
        }

        let started = CFAbsoluteTimeGetCurrent();
        let mut saw_presented = false;
        loop {
            let done = self
                .modals
                .iter()
                .rev()
                .find(|modal| modal.window == id)
                .map_or(true, |modal| modal.done);
            if done || !self.windows.contains_key(&id) || self.quitting || quit_requested() {
                break;
            }
            let attached = controller.as_super().presentingViewController().is_some()
                || presenter
                    .presentedViewController()
                    .is_some_and(|presented| {
                        &*presented as *const UIViewController
                            == controller.as_super() as *const UIViewController
                    });
            if attached {
                saw_presented = true;
            } else if saw_presented {
                // Dismissed externally (parent dismissal, system gesture, ...):
                // treat the dialog as cancelled so the spin loop always exits.
                for modal in &mut self.modals {
                    if modal.window == id && !modal.done {
                        modal.done = true;
                        modal.accepted = false;
                    }
                }
                break;
            } else if CFAbsoluteTimeGetCurrent() - started >= 0.5 {
                // Presentation itself failed; do not spin forever.
                for modal in &mut self.modals {
                    if modal.window == id && !modal.done {
                        modal.done = true;
                        modal.accepted = false;
                    }
                }
                break;
            }
            dialogs::modal_slice();
            if self.windows.contains_key(&id) && self.modals.iter().any(|m| m.window == id) {
                self.layout_dialog_window(id, true);
            }
            let has_window = controller
                .as_super()
                .viewIfLoaded()
                .and_then(|view| view.window())
                .is_some();
            if self.pending_focus.is_some() && attached && has_window {
                self.apply_pending_focus();
            }
        }

        let state = self
            .modals
            .iter()
            .rposition(|modal| modal.window == id)
            .map(|position| self.modals.remove(position));
        let accepted = state.as_ref().is_some_and(|modal| modal.accepted);
        if let Some(entry) = self.windows.get_mut(&id) {
            entry.on_screen = false;
            entry.keyboard_shift = 0.0;
        }
        dialogs::dismiss_controller(controller.as_super(), &presenter);
        // Re-post a wake after the dialog unwinds; the runner restores the main
        // active view before this main-run-loop wake callback runs, so worker
        // messages sent to the main view during the modal are not stranded.
        self.force_wake();
        accepted
    }

    fn end_modal(&mut self, accept: bool) {
        let Some(modal) = self.modals.last_mut() else {
            return;
        };
        if modal.done {
            return;
        }
        modal.done = true;
        modal.accepted = accept;
        let controller = modal.controller.clone();
        let vc: &UIViewController = controller.as_super();
        if vc.presentingViewController().is_some() {
            vc.dismissViewControllerAnimated_completion(false, None);
        }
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
        dialogs::close_progress_dialogs();
        if self.quitting {
            return;
        }
        self.request_stop();
    }
}

impl Backend for IosBackend {
    fn set_event_handler<F>(&mut self, f: F)
    where
        F: FnMut(&mut IosBackend, EltId, Event) + 'static,
    {
        // This runs inside `runner::run_with`, after the backend has come to
        // rest in its final stack slot, so its address is stable for the run.
        let ptr = self as *mut Self;
        self.root_controller.set_backend(ptr);
        self.keyboard_observer.set_backend(ptr);
        for entry in self.windows.values() {
            if let Some(controller) = &entry.controller {
                controller.set_backend(ptr);
            }
        }
        for objects in self.targets.values() {
            for object in objects {
                object.attach_backend(ptr);
            }
        }
        match self.wake_state.backend.lock() {
            Ok(mut slot) => *slot = ptr as usize,
            Err(poisoned) => *poisoned.into_inner() = ptr as usize,
        }
        let alive = Arc::clone(&self.alive);
        ACTIVE_BACKEND.with(|slot| {
            *slot.borrow_mut() = Some((ptr as usize, alive));
        });
        self.event_handler = Some(Box::new(f));
    }

    fn unmask_event(&mut self, _id: EltId, _kind: EventKind) {}

    #[allow(deprecated)]
    fn show_window(&mut self) {
        let Some(&id) = self.window_stack.first() else {
            return;
        };
        let _busy = BackendBusyGuard::enter();
        if let Some(entry) = self.windows.get_mut(&id) {
            entry.on_screen = true;
        }
        let screen_bounds = UIScreen::mainScreen(self.mtm).bounds();
        if screen_bounds.size.width > 0.0 && screen_bounds.size.height > 0.0 {
            self.main_window.setFrame(screen_bounds);
        }
        self.main_window.makeKeyAndVisible();
        self.main_window.setNeedsLayout();
        self.main_window.layoutIfNeeded();
        if let Some(root_view) = self.root_controller.view() {
            root_view.setNeedsLayout();
            root_view.layoutIfNeeded();
            update_active_traits_from_view(&root_view);
        }
        let _ = crate::theme::current();
        self.refresh_content_layout(false);
        self.main_showing = true;
        self.apply_pending_focus();
    }

    fn run_event_loop(&mut self) {
        if self.quitting || quit_requested() {
            return;
        }
        // Delayed harness callouts are one-shot timers on the main run loop;
        // these local owners cancel and free unfired timers on early exit.
        let mut snapshot_timer = None;
        let mut stress_timer = None;
        if let Some(path) = snapshot_path() {
            snapshot_timer = OneShotTimer::schedule(
                0.5,
                SnapshotRequest {
                    backend: self as *mut Self as usize,
                    alive: Arc::clone(&self.alive),
                    path,
                },
                snapshot_trampoline,
            );
            if snapshot_timer.is_none() {
                eprintln!("rsfusion: failed to schedule the snapshot main-run-loop timer");
            }
        } else if stress_mode() {
            stress_timer = OneShotTimer::schedule(
                0.5,
                StressRequest {
                    backend: self as *mut Self as usize,
                    alive: Arc::clone(&self.alive),
                },
                stress_trampoline,
            );
            if stress_timer.is_none() {
                eprintln!("rsfusion: failed to schedule the stress main-run-loop timer");
            }
            // Exercise the cross-thread wake path while the main loop runs.
            // Keep signaling until teardown clears `alive`, so the backend is
            // dropped while a worker may still be posting a wake; the worker
            // owns an `Arc<WakeState>` and never touches the backend pointer.
            // The deadline bounds the thread if the loop cannot be stopped.
            let waker = self.waker();
            let alive = Arc::clone(&self.alive);
            std::thread::spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(5);
                while alive.load(Ordering::SeqCst) && Instant::now() < deadline {
                    waker.wake();
                    std::thread::sleep(Duration::from_millis(1));
                }
            });
        }
        let _keep_timers = (snapshot_timer, stress_timer);
        // Run the main run loop in nested, short slices so main-run-loop
        // callouts (snapshot/stress/deferred timers and cross-thread wake
        // source) and UIKit event sources keep running. `kCFRunLoopCommonModes`
        // is a pseudo-mode that CFRunLoopRunInMode rejects, but the default mode
        // is one of the common modes, so sources registered for common modes are
        // serviced here too. `CFRunLoopStop()` from `quit()` / the snapshot timer
        // wakes a waiting slice immediately.
        // SAFETY: `kCFRunLoopDefaultMode` is an immutable CoreFoundation mode
        // constant for the current (main) run loop.
        let mode = unsafe { kCFRunLoopDefaultMode };
        while !self.quitting && !quit_requested() {
            let result = {
                let _scope = CallbackScope::enter();
                CFRunLoop::run_in_mode(mode, 0.25, false)
            };
            if result == CFRunLoopRunResult::Finished && !self.quitting && !quit_requested() {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

/// Whether this run is the screenshot harness.
fn in_snapshot_mode() -> bool {
    snapshot_argument().is_some()
}

/// Parse the optional `--rsfusion-snapshot` command-line switch. The outer
/// `None` means snapshot mode is not requested; `Some(None)` means the switch
/// was present without a path, so the app-tmp fallback is used.
fn snapshot_argument() -> Option<Option<PathBuf>> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if let Some(path) = arg.strip_prefix("--rsfusion-snapshot=") {
            return Some((!path.is_empty()).then(|| PathBuf::from(path)));
        }
        if arg == "--rsfusion-snapshot" {
            return Some(
                args.next()
                    .filter(|path| !path.is_empty())
                    .map(PathBuf::from),
            );
        }
    }
    None
}

fn snapshot_fallback_path() -> PathBuf {
    let directory = NSTemporaryDirectory().to_string();
    let base = if directory.is_empty() {
        std::env::temp_dir()
    } else {
        PathBuf::from(directory)
    };
    base.join("rsfusion-snapshot.png")
}

/// `--rsfusion-snapshot <path>` / `--rsfusion-snapshot=<path>` on the command
/// line, or an app-temporary-directory fallback when the path is omitted.
fn snapshot_path() -> Option<PathBuf> {
    snapshot_argument().map(|path| path.unwrap_or_else(snapshot_fallback_path))
}

/// Optional lifecycle stress mode (`--rsfusion-ios-stress` or a non-empty
/// `RSFUSION_IOS_STRESS` environment variable): wakes the backend from a worker
/// thread until the stress timer stops the loop and teardown clears `alive`,
/// exercising queued wake source signals and concurrent teardown without
/// changing normal runs.
fn stress_mode() -> bool {
    if std::env::args()
        .skip(1)
        .any(|arg| arg == "--rsfusion-ios-stress")
    {
        return true;
    }
    std::env::var_os("RSFUSION_IOS_STRESS").is_some_and(|value| !value.is_empty() && value != "0")
}
