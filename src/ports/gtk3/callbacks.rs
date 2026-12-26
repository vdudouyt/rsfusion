//! GTK signal trampolines for the GTK3 backend.
//!
//! Every C -> Rust callback is wrapped in `crate::panic_guard::guard` and
//! reaches the backend through a raw pointer captured when the widget was
//! created (the same re-entrant pattern used by the Qt5 and Win32 ports).

use super::ffi::*;
use super::widgets;
use super::Gtk3Backend;
use crate::input::InputEvent;
use crate::ports::Services;
use crate::tree::{EltId, Event};
use std::ffi::c_void;
use std::os::raw::{c_char, c_int, c_uint};

pub(super) struct SignalCtx {
    pub backend: *mut Gtk3Backend,
    pub id: EltId,
}

pub(super) struct WindowCtx {
    pub backend: *mut Gtk3Backend,
    pub is_main: bool,
    pub node: Option<EltId>,
}

pub(super) struct SnapshotCtx {
    pub backend: *mut Gtk3Backend,
    pub path: std::path::PathBuf,
}

unsafe extern "C" fn drop_boxed_ctx(data: *mut c_void, _closure: *mut c_void) {
    crate::panic_guard::guard(|| {
        if !data.is_null() {
            drop(Box::from_raw(data as *mut SignalCtx));
        }
    });
}

unsafe extern "C" fn drop_window_ctx(data: *mut c_void, _closure: *mut c_void) {
    crate::panic_guard::guard(|| {
        if !data.is_null() {
            drop(Box::from_raw(data as *mut WindowCtx));
        }
    });
}

unsafe extern "C" fn drop_self_drawn_ctx(data: *mut c_void, _closure: *mut c_void) {
    crate::panic_guard::guard(|| {
        if !data.is_null() {
            drop(Box::from_raw(data as *mut SignalCtx));
        }
    });
}

unsafe extern "C" fn drop_snapshot_ctx(data: *mut c_void) {
    crate::panic_guard::guard(|| {
        if !data.is_null() {
            drop(Box::from_raw(data as *mut SnapshotCtx));
        }
    });
}

unsafe fn connect_with_flags(
    object: *mut c_void,
    signal: &[u8],
    callback: GCallback,
    data: *mut c_void,
    destroy: GClosureNotify,
    flags: c_int,
) {
    let mut name = signal.to_vec();
    if name.last() != Some(&0) {
        name.push(0);
    }
    g_signal_connect_data(
        object,
        name.as_ptr() as *const c_char,
        callback,
        data,
        destroy,
        flags,
    );
}

unsafe fn connect(
    obj: *mut GtkWidget,
    signal: &[u8],
    callback: GCallback,
    data: *mut c_void,
    destroy: GClosureNotify,
) {
    connect_with_flags(
        obj as *mut c_void,
        signal,
        callback,
        data,
        destroy,
        G_CONNECT_DEFAULT,
    );
}

unsafe fn connect_after(
    obj: *mut GtkWidget,
    signal: &[u8],
    callback: GCallback,
    data: *mut c_void,
    destroy: GClosureNotify,
) {
    connect_with_flags(
        obj as *mut c_void,
        signal,
        callback,
        data,
        destroy,
        G_CONNECT_AFTER,
    );
}

unsafe fn connect_signal(
    obj: *mut GtkWidget,
    signal: &[u8],
    callback: GCallback,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let ctx = Box::into_raw(Box::new(SignalCtx { backend, id }));
    connect(
        obj,
        signal,
        callback,
        ctx as *mut c_void,
        Some(drop_boxed_ctx),
    );
}

pub(super) unsafe fn connect_clicked(widget: *mut GtkWidget, backend: *mut Gtk3Backend, id: EltId) {
    let ctx = Box::into_raw(Box::new(SignalCtx { backend, id }));
    let f: unsafe extern "C" fn(*mut GtkWidget, *mut c_void) = on_clicked;
    let cb: GCallback = std::mem::transmute(f);
    connect(
        widget,
        b"clicked",
        cb,
        ctx as *mut c_void,
        Some(drop_boxed_ctx),
    );
}

unsafe extern "C" fn on_clicked(_widget: *mut GtkWidget, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.suppress_echo || backend.dropping {
            return;
        }
        backend.fire_event(ctx.id, Event::Clicked);
    });
}

pub(super) unsafe fn connect_check_toggled(
    widget: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let ctx = Box::into_raw(Box::new(SignalCtx { backend, id }));
    let f: unsafe extern "C" fn(*mut GtkWidget, *mut c_void) = on_check_toggled;
    let cb: GCallback = std::mem::transmute(f);
    connect(
        widget,
        b"toggled",
        cb,
        ctx as *mut c_void,
        Some(drop_boxed_ctx),
    );
}

unsafe extern "C" fn on_check_toggled(widget: *mut GtkWidget, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.suppress_echo || backend.dropping {
            return;
        }
        let active = gtk_toggle_button_get_active(widget) != 0;
        backend.fire_event(ctx.id, Event::CheckToggled(active));
    });
}

pub(super) unsafe fn connect_activate_link(
    widget: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let ctx = Box::into_raw(Box::new(SignalCtx { backend, id }));
    let f: unsafe extern "C" fn(*mut GtkWidget, *const c_char, *mut c_void) -> c_int = on_activate_link;
    let cb: GCallback = std::mem::transmute(f);
    connect(
        widget,
        b"activate-link",
        cb,
        ctx as *mut c_void,
        Some(drop_boxed_ctx),
    );
}

unsafe extern "C" fn on_activate_link(
    _widget: *mut GtkWidget,
    _uri: *const c_char,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if !backend.suppress_echo && !backend.dropping {
            backend.fire_event(ctx.id, Event::Clicked);
        }
        // Always block GtkLinkButton's default handler, which would open the
        // URL itself. The runner opens it only when the tree has no onclick.
        1
    })
    .unwrap_or(1)
}

pub(super) unsafe fn connect_window_signals(
    window: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    is_main: bool,
    node: Option<EltId>,
) {
    let ctx = Box::into_raw(Box::new(WindowCtx {
        backend,
        is_main,
        node,
    }));
    let f: unsafe extern "C" fn(*mut GtkWidget, *mut c_void, *mut c_void) -> c_int = on_delete_event;
    let cb: GCallback = std::mem::transmute(f);
    connect(
        window,
        b"delete-event",
        cb,
        ctx as *mut c_void,
        Some(drop_window_ctx),
    );

    let ctx = Box::into_raw(Box::new(WindowCtx {
        backend,
        is_main,
        node,
    }));
    let f: unsafe extern "C" fn(*mut GtkWidget, *mut c_void, *mut c_void) -> c_int = on_map_event;
    let cb: GCallback = std::mem::transmute(f);
    connect(
        window,
        b"map-event",
        cb,
        ctx as *mut c_void,
        Some(drop_window_ctx),
    );
}

unsafe extern "C" fn on_delete_event(
    _widget: *mut GtkWidget,
    _event: *mut c_void,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const WindowCtx);
        let backend = &mut *ctx.backend;
        if ctx.is_main {
            backend.quitting = true;
        } else if let Some(node) = ctx.node {
            backend.finish_modal_for_node(node, false);
        } else {
            backend.end_modal(false);
        }
        // Stop GTK from destroying the window; Dropping the backend owns its
        // lifetime, and dialogs are hidden/reused until their Destroy update.
        1
    })
    .unwrap_or(1)
}

unsafe extern "C" fn on_map_event(
    _widget: *mut GtkWidget,
    _event: *mut c_void,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const WindowCtx);
        let backend = &mut *ctx.backend;
        if !backend.dropping {
            backend.apply_initial_focus();
        }
        0
    })
    .unwrap_or(0)
}

/// Content container of the main window when no Window node may exist yet.
/// The context is the backend address directly (no Box, no destroy notify):
/// the backend outlives the widget, which is destroyed in its Drop.
pub(super) unsafe fn connect_main_content_signals(
    content: *mut GtkWidget,
    backend: *mut Gtk3Backend,
) {
    let f: unsafe extern "C" fn(*mut GtkWidget, *mut GtkAllocation, *mut c_void) =
        on_main_content_size_allocate;
    let cb: GCallback = std::mem::transmute(f);
    connect(
        content,
        b"size-allocate",
        cb,
        backend as *mut c_void,
        None,
    );
}

unsafe extern "C" fn on_main_content_size_allocate(
    widget: *mut GtkWidget,
    allocation: *mut GtkAllocation,
    data: *mut c_void,
) {
    crate::panic_guard::guard(|| {
        if data.is_null() {
            return;
        }
        let backend = &mut *(data as *mut Gtk3Backend);
        if backend.dropping {
            return;
        }
        let (w, h) = if allocation.is_null() {
            (
                gtk_widget_get_allocated_width(widget),
                gtk_widget_get_allocated_height(widget),
            )
        } else {
            ((*allocation).width, (*allocation).height)
        };
        backend.handle_main_content_allocated(w, h);
    });
}

pub(super) unsafe fn connect_content_signals(
    content: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    node: EltId,
) {
    let ctx = Box::into_raw(Box::new(SignalCtx { backend, id: node }));
    let f: unsafe extern "C" fn(*mut GtkWidget, *mut GtkAllocation, *mut c_void) = on_size_allocate;
    let cb: GCallback = std::mem::transmute(f);
    connect(
        content,
        b"size-allocate",
        cb,
        ctx as *mut c_void,
        Some(drop_boxed_ctx),
    );
}

unsafe extern "C" fn on_size_allocate(
    widget: *mut GtkWidget,
    allocation: *mut GtkAllocation,
    data: *mut c_void,
) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return;
        }
        let (w, h) = if allocation.is_null() {
            (
                gtk_widget_get_allocated_width(widget),
                gtk_widget_get_allocated_height(widget),
            )
        } else {
            ((*allocation).width, (*allocation).height)
        };
        backend.handle_content_allocated(ctx.id, w, h);
    });
}

pub(super) unsafe fn connect_self_drawn(
    widget: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    unsafe fn connect_one(
        widget: *mut GtkWidget,
        signal: &[u8],
        callback: GCallback,
        backend: *mut Gtk3Backend,
        id: EltId,
    ) {
        let ctx = Box::into_raw(Box::new(SignalCtx { backend, id }));
        connect(
            widget,
            signal,
            callback,
            ctx as *mut c_void,
            Some(drop_self_drawn_ctx),
        );
    }

    let draw: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut cairo_t, *mut c_void) -> c_int,
        GCallback,
    >(on_draw);
    connect_one(widget, b"draw", draw, backend, id);

    let press: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void, *mut c_void) -> c_int,
        GCallback,
    >(on_button_press);
    connect_one(widget, b"button-press-event", press, backend, id);

    let release: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void, *mut c_void) -> c_int,
        GCallback,
    >(on_button_release);
    connect_one(widget, b"button-release-event", release, backend, id);

    let motion: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void, *mut c_void) -> c_int,
        GCallback,
    >(on_motion);
    connect_one(widget, b"motion-notify-event", motion, backend, id);

    let scroll: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void, *mut c_void) -> c_int,
        GCallback,
    >(on_scroll);
    connect_one(widget, b"scroll-event", scroll, backend, id);

    let enter: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void, *mut c_void) -> c_int,
        GCallback,
    >(on_enter);
    connect_one(widget, b"enter-notify-event", enter, backend, id);

    let leave: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void, *mut c_void) -> c_int,
        GCallback,
    >(on_leave);
    connect_one(widget, b"leave-notify-event", leave, backend, id);

    let key: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void, *mut c_void) -> c_int,
        GCallback,
    >(on_key_press);
    connect_one(widget, b"key-press-event", key, backend, id);

    let key_release: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void, *mut c_void) -> c_int,
        GCallback,
    >(on_key_release);
    connect_one(widget, b"key-release-event", key_release, backend, id);

    let focus_in: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void, *mut c_void) -> c_int,
        GCallback,
    >(on_focus_in);
    connect_one(widget, b"focus-in-event", focus_in, backend, id);

    let focus_out: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void, *mut c_void) -> c_int,
        GCallback,
    >(on_focus_out);
    connect_one(widget, b"focus-out-event", focus_out, backend, id);

    let realize: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void),
        GCallback,
    >(on_self_drawn_realize);
    connect_one(widget, b"realize", realize, backend, id);

    let allocate: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut GtkAllocation, *mut c_void),
        GCallback,
    >(on_self_drawn_size_allocate);
    connect_one(widget, b"size-allocate", allocate, backend, id);
}

unsafe extern "C" fn on_self_drawn_realize(widget: *mut GtkWidget, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return;
        }
        widgets::self_drawn::attach_im_window(backend, ctx.id, widget);
    });
}

unsafe extern "C" fn on_self_drawn_size_allocate(
    widget: *mut GtkWidget,
    _allocation: *mut GtkAllocation,
    data: *mut c_void,
) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return;
        }
        widgets::self_drawn::attach_im_window(backend, ctx.id, widget);
        gtk_widget_queue_draw(widget);
    });
}

unsafe extern "C" fn on_draw(
    widget: *mut GtkWidget,
    cr: *mut cairo_t,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping || cr.is_null() {
            return 0;
        }
        widgets::self_drawn::attach_im_window(backend, ctx.id, widget);
        let w = gtk_widget_get_allocated_width(widget);
        let h = gtk_widget_get_allocated_height(widget);
        if backend.paint_self_drawn(ctx.id, cr, w, h) {
            1
        } else {
            0
        }
    })
    .unwrap_or(0)
}

unsafe fn mouse_button(button: c_int) -> crate::input::MouseButton {
    match button {
        1 => crate::input::MouseButton::Left,
        2 => crate::input::MouseButton::Middle,
        3 => crate::input::MouseButton::Right,
        _ => crate::input::MouseButton::Other,
    }
}

unsafe extern "C" fn on_button_press(
    widget: *mut GtkWidget,
    event: *mut c_void,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return 0;
        }
        let (mut x, mut y, mut button) = (0, 0, 0);
        rsf_event_button(event, &mut x, &mut y, &mut button);
        gtk_widget_grab_focus(widget);
        backend.fire_event(
            ctx.id,
            Event::Input(InputEvent::MouseDown {
                x,
                y,
                button: mouse_button(button),
            }),
        );
        1
    })
    .unwrap_or(0)
}

unsafe extern "C" fn on_button_release(
    _widget: *mut GtkWidget,
    event: *mut c_void,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return 0;
        }
        let (mut x, mut y, mut button) = (0, 0, 0);
        rsf_event_button(event, &mut x, &mut y, &mut button);
        backend.fire_event(
            ctx.id,
            Event::Input(InputEvent::MouseUp {
                x,
                y,
                button: mouse_button(button),
            }),
        );
        1
    })
    .unwrap_or(0)
}

unsafe extern "C" fn on_motion(
    _widget: *mut GtkWidget,
    event: *mut c_void,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return 0;
        }
        let (mut x, mut y) = (0, 0);
        rsf_event_motion(event, &mut x, &mut y);
        backend.fire_event(ctx.id, Event::Input(InputEvent::MouseMove { x, y }));
        1
    })
    .unwrap_or(0)
}

unsafe extern "C" fn on_scroll(
    _widget: *mut GtkWidget,
    event: *mut c_void,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return 0;
        }
        let (mut x, mut y, mut dx, mut dy) = (0, 0, 0, 0);
        rsf_event_scroll(event, &mut x, &mut y, &mut dx, &mut dy);
        backend.fire_event(
            ctx.id,
            Event::Input(InputEvent::Wheel {
                x,
                y,
                delta_x: dx,
                delta_y: dy,
            }),
        );
        1
    })
    .unwrap_or(0)
}

unsafe extern "C" fn on_enter(
    _widget: *mut GtkWidget,
    _event: *mut c_void,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return 0;
        }
        backend.fire_event(ctx.id, Event::Input(InputEvent::MouseEnter));
        0
    })
    .unwrap_or(0)
}

unsafe extern "C" fn on_leave(
    _widget: *mut GtkWidget,
    _event: *mut c_void,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return 0;
        }
        backend.fire_event(ctx.id, Event::Input(InputEvent::MouseLeave));
        0
    })
    .unwrap_or(0)
}

unsafe extern "C" fn on_key_press(
    widget: *mut GtkWidget,
    event: *mut c_void,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return 0;
        }
        widgets::self_drawn::attach_im_window(backend, ctx.id, widget);
        widgets::self_drawn::handle_key_press(backend, ctx.id, event)
    })
    .unwrap_or(0)
}

unsafe extern "C" fn on_key_release(
    _widget: *mut GtkWidget,
    event: *mut c_void,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return 0;
        }
        widgets::self_drawn::handle_key_release(backend, ctx.id, event);
        0
    })
    .unwrap_or(0)
}

unsafe extern "C" fn on_focus_in(
    _widget: *mut GtkWidget,
    _event: *mut c_void,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return 0;
        }
        widgets::self_drawn::handle_focus(backend, ctx.id, true);
        0
    })
    .unwrap_or(0)
}

unsafe extern "C" fn on_focus_out(
    _widget: *mut GtkWidget,
    _event: *mut c_void,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return 0;
        }
        widgets::self_drawn::handle_focus(backend, ctx.id, false);
        0
    })
    .unwrap_or(0)
}

pub(super) unsafe fn schedule_snapshot_timer(
    backend: *mut Gtk3Backend,
    path: std::path::PathBuf,
    delay_ms: u32,
) -> c_uint {
    let ctx = Box::into_raw(Box::new(SnapshotCtx { backend, path }));
    let f: unsafe extern "C" fn(*mut c_void) -> c_int = on_snapshot_timeout;
    let cb: GSourceFunc = std::mem::transmute(f);
    g_timeout_add_full(
        G_PRIORITY_DEFAULT,
        delay_ms,
        cb,
        ctx as *mut c_void,
        Some(drop_snapshot_ctx),
    )
}

unsafe extern "C" fn on_snapshot_timeout(data: *mut c_void) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        let ctx = &*(data as *const SnapshotCtx);
        let backend = &mut *ctx.backend;
        // A panic inside the snapshot capture must still end the event loop,
        // or the visual harness hangs forever.
        let _ = crate::panic_guard::guard(|| backend.take_snapshot(&ctx.path));
        backend.quitting = true;
        // Returning G_SOURCE_REMOVE makes GLib remove the source itself;
        // clear the bookkeeping id so Drop/run_event_loop does not remove it a
        // second time.
        backend.snapshot_source = None;
        G_SOURCE_REMOVE
    })
    .unwrap_or(G_SOURCE_REMOVE)
}

/// Idle wake source attached to the default main context. It carries only an
/// `Arc<WakeState>` (never an owned backend pointer), clears the scheduled
/// state so later wakes can attach a fresh source, and pumps Event::Tick
/// through the lifetime-safe hook while a backend is attached. Pumping here
/// keeps worker-thread mpsc messages flowing even while a nested GTK loop
/// (`gtk_dialog_run`, menu tracking, clipboard wait) is running.
unsafe extern "C" fn on_wake_idle(data: *mut c_void) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        if !data.is_null() {
            let state = &*(data as *const super::WakeState);
            {
                if let Ok(mut guard) = state.source_id.lock() {
                    *guard = None;
                }
                state.scheduled.store(false, std::sync::atomic::Ordering::SeqCst);
            }
            if !state.dead.load(std::sync::atomic::Ordering::SeqCst) {
                let ptr = state.hook.load(std::sync::atomic::Ordering::SeqCst);
                if !ptr.is_null() {
                    let backend = &mut *(ptr as *mut super::Gtk3Backend);
                    if !backend.dropping {
                        backend.pump_tick();
                    }
                }
            }
        }
        G_SOURCE_REMOVE
    })
    .unwrap_or(G_SOURCE_REMOVE)
}

unsafe extern "C" fn drop_wake_state(data: *mut c_void) {
    crate::panic_guard::guard(|| {
        if !data.is_null() {
            drop(std::sync::Arc::from_raw(
                data as *const super::WakeState,
            ));
        }
    });
}

pub(super) unsafe fn schedule_wake(state: &std::sync::Arc<super::WakeState>) {
    let mut guard = match state.source_id.lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    if state.dead.load(std::sync::atomic::Ordering::SeqCst) {
        state.scheduled.store(false, std::sync::atomic::Ordering::SeqCst);
        return;
    }
    if guard.is_some() {
        return;
    }
    let raw = std::sync::Arc::into_raw(std::sync::Arc::clone(state));
    let id = g_idle_add_full(
        G_PRIORITY_DEFAULT,
        Some(on_wake_idle),
        raw as *mut c_void,
        Some(drop_wake_state),
    );
    if id != 0 {
        *guard = Some(id);
        state.scheduled.store(true, std::sync::atomic::Ordering::SeqCst);
    } else {
        state.scheduled.store(false, std::sync::atomic::Ordering::SeqCst);
        drop(std::sync::Arc::from_raw(raw));
    }
}

// ---------------------------------------------------------------------------
// Phase 3 widget signals
// ---------------------------------------------------------------------------

pub(super) unsafe fn connect_widget_changed(
    widget: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void),
        GCallback,
    >(on_widget_changed);
    connect_signal(widget, b"changed", cb, backend, id);
}

unsafe extern "C" fn on_widget_changed(widget: *mut GtkWidget, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping || backend.suppress_echo {
            return;
        }
        let Some(&kind) = backend.kinds.get(&ctx.id) else {
            return;
        };
        use crate::tree::WidgetKind;
        match kind {
            WidgetKind::TextField => widgets::text_field::on_changed(backend, ctx.id, widget),
            WidgetKind::ComboBox => widgets::combo_box::on_changed(backend, ctx.id, widget),
            WidgetKind::DatePicker => widgets::date_picker::on_entry_changed(backend, ctx.id, widget),
            WidgetKind::TimePicker => widgets::time_picker::on_entry_changed(backend, ctx.id, widget),
            _ => {}
        }
    });
}

pub(super) unsafe fn connect_widget_activate(
    widget: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void),
        GCallback,
    >(on_widget_activate);
    connect_signal(widget, b"activate", cb, backend, id);
}

unsafe extern "C" fn on_widget_activate(widget: *mut GtkWidget, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return;
        }
        let Some(&kind) = backend.kinds.get(&ctx.id) else {
            return;
        };
        use crate::tree::WidgetKind;
        match kind {
            WidgetKind::DatePicker => {
                widgets::date_picker::on_entry_activate(backend, ctx.id, widget)
            }
            WidgetKind::TimePicker => {
                widgets::time_picker::on_entry_activate(backend, ctx.id, widget)
            }
            _ => {}
        }
    });
}

pub(super) unsafe fn connect_widget_focus_out(
    widget: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void, *mut c_void) -> c_int,
        GCallback,
    >(on_widget_focus_out);
    connect_signal(widget, b"focus-out-event", cb, backend, id);
}

unsafe extern "C" fn on_widget_focus_out(
    widget: *mut GtkWidget,
    _event: *mut c_void,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return 0;
        }
        let Some(&kind) = backend.kinds.get(&ctx.id) else {
            return 0;
        };
        use crate::tree::WidgetKind;
        match kind {
            WidgetKind::DatePicker => {
                widgets::date_picker::on_entry_focus_out(backend, ctx.id, widget)
            }
            WidgetKind::TimePicker => {
                widgets::time_picker::on_entry_focus_out(backend, ctx.id, widget)
            }
            _ => {}
        }
        0
    })
    .unwrap_or(0)
}

pub(super) unsafe fn connect_spin_value_changed(
    widget: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void),
        GCallback,
    >(on_spin_value_changed);
    connect_signal(widget, b"value-changed", cb, backend, id);
}

unsafe extern "C" fn on_spin_value_changed(widget: *mut GtkWidget, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping || backend.suppress_echo {
            return;
        }
        let Some(&kind) = backend.kinds.get(&ctx.id) else {
            return;
        };
        use crate::tree::WidgetKind;
        match kind {
            WidgetKind::SpinBox => widgets::spin_box::on_value_changed(backend, ctx.id, widget),
            WidgetKind::DoubleSpinBox => {
                widgets::double_spin_box::on_value_changed(backend, ctx.id, widget)
            }
            _ => {}
        }
    });
}

pub(super) unsafe fn connect_adjustment_changed(
    adjustment: *mut GtkAdjustment,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkAdjustment, *mut c_void),
        GCallback,
    >(on_adjustment_changed);
    connect_signal(
        adjustment as *mut GtkWidget,
        b"value-changed",
        cb,
        backend,
        id,
    );
}

unsafe extern "C" fn on_adjustment_changed(
    adjustment: *mut GtkAdjustment,
    data: *mut c_void,
) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping || backend.suppress_echo {
            return;
        }
        let value = gtk_adjustment_get_value(adjustment).round() as i64;
        backend.requested_int_values.insert(ctx.id, value);
        backend.fire_event(ctx.id, Event::ValueChanged(value));
    });
}

pub(super) unsafe fn connect_text_area_changed(
    text_view: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let buffer = gtk_text_view_get_buffer(text_view);
    if buffer.is_null() {
        return;
    }
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut c_void, *mut c_void),
        GCallback,
    >(on_text_area_changed);
    let ctx = Box::into_raw(Box::new(SignalCtx { backend, id }));
    connect_with_flags(
        buffer as *mut c_void,
        b"changed",
        cb,
        ctx as *mut c_void,
        Some(drop_boxed_ctx),
        G_CONNECT_DEFAULT,
    );
}

unsafe extern "C" fn on_text_area_changed(_buffer: *mut c_void, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return;
        }
        widgets::text_area::on_changed(backend, ctx.id);
    });
}

pub(super) unsafe fn connect_text_area_draw(
    text_view: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut crate::ports::gtk3::ffi::cairo_t, *mut c_void) -> c_int,
        GCallback,
    >(on_text_area_draw);
    let ctx = Box::into_raw(Box::new(SignalCtx { backend, id }));
    connect_after(
        text_view,
        b"draw",
        cb,
        ctx as *mut c_void,
        Some(drop_boxed_ctx),
    );
}

unsafe extern "C" fn on_text_area_draw(
    widget: *mut GtkWidget,
    cr: *mut crate::ports::gtk3::ffi::cairo_t,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping || cr.is_null() {
            return 0;
        }
        widgets::text_area::on_draw(backend, ctx.id, widget, cr);
        0
    })
    .unwrap_or(0)
}

pub(super) unsafe fn connect_rich_text_area_changed(
    text_view: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let buffer = gtk_text_view_get_buffer(text_view);
    if buffer.is_null() {
        return;
    }
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut c_void, *mut c_void),
        GCallback,
    >(on_rich_text_area_changed);
    let ctx = Box::into_raw(Box::new(SignalCtx { backend, id }));
    connect_with_flags(
        buffer as *mut c_void,
        b"changed",
        cb,
        ctx as *mut c_void,
        Some(drop_boxed_ctx),
        G_CONNECT_DEFAULT,
    );
}

unsafe extern "C" fn on_rich_text_area_changed(_buffer: *mut c_void, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return;
        }
        widgets::rich_text_area::on_changed(backend, ctx.id);
    });
}

pub(super) unsafe fn connect_rich_text_area_draw(
    text_view: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut crate::ports::gtk3::ffi::cairo_t, *mut c_void) -> c_int,
        GCallback,
    >(on_rich_text_area_draw);
    let ctx = Box::into_raw(Box::new(SignalCtx { backend, id }));
    connect_after(
        text_view,
        b"draw",
        cb,
        ctx as *mut c_void,
        Some(drop_boxed_ctx),
    );
}

unsafe extern "C" fn on_rich_text_area_draw(
    widget: *mut GtkWidget,
    cr: *mut crate::ports::gtk3::ffi::cairo_t,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping || cr.is_null() {
            return 0;
        }
        widgets::rich_text_area::on_draw(backend, ctx.id, widget, cr);
        0
    })
    .unwrap_or(0)
}

pub(super) unsafe fn connect_list_selection(
    tree_view: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let selection = gtk_tree_view_get_selection(tree_view);
    if selection.is_null() {
        return;
    }
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut c_void, *mut c_void),
        GCallback,
    >(on_list_selection_changed);
    let ctx = Box::into_raw(Box::new(SignalCtx { backend, id }));
    connect_with_flags(
        selection,
        b"changed",
        cb,
        ctx as *mut c_void,
        Some(drop_boxed_ctx),
        G_CONNECT_DEFAULT,
    );
}

unsafe extern "C" fn on_list_selection_changed(_selection: *mut c_void, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping || backend.suppress_echo {
            return;
        }
        widgets::list_box::on_selection_changed(backend, ctx.id);
    });
}

pub(super) unsafe fn connect_notebook_switch_page(
    notebook: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut GtkWidget, c_uint, *mut c_void),
        GCallback,
    >(on_notebook_switch_page);
    let ctx = Box::into_raw(Box::new(SignalCtx { backend, id }));
    connect(
        notebook,
        b"switch-page",
        cb,
        ctx as *mut c_void,
        Some(drop_boxed_ctx),
    );
}

unsafe extern "C" fn on_notebook_switch_page(
    _notebook: *mut GtkWidget,
    _page: *mut GtkWidget,
    page_num: c_uint,
    data: *mut c_void,
) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping || backend.suppress_echo {
            return;
        }
        widgets::tab_bar::on_switch_page(backend, ctx.id, page_num as usize);
    });
}

pub(super) unsafe fn connect_calendar_day_selected(
    calendar: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void),
        GCallback,
    >(on_calendar_day_selected);
    connect_signal(calendar, b"day-selected", cb, backend, id);
}

unsafe extern "C" fn on_calendar_day_selected(calendar: *mut GtkWidget, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping || backend.suppress_echo {
            return;
        }
        widgets::date_picker::on_day_selected(backend, ctx.id, calendar);
    });
}

pub(super) unsafe fn connect_line_draw(
    area: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut crate::ports::gtk3::ffi::cairo_t, *mut c_void) -> c_int,
        GCallback,
    >(on_line_draw);
    connect_signal(area, b"draw", cb, backend, id);
}

unsafe extern "C" fn on_line_draw(
    widget: *mut GtkWidget,
    cr: *mut crate::ports::gtk3::ffi::cairo_t,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping || cr.is_null() {
            return 0;
        }
        let vertical = matches!(
            backend.kinds.get(&ctx.id),
            Some(crate::tree::WidgetKind::VLine)
        );
        let w = gtk_widget_get_allocated_width(widget);
        let h = gtk_widget_get_allocated_height(widget);
        if w <= 0 || h <= 0 {
            return 1;
        }
        let theme = crate::theme::cached_shared();
        let fg = backend
            .colors
            .get(&ctx.id)
            .map(|pair| pair.0)
            .unwrap_or(crate::types::Color::Inherit);
        let color = if fg != crate::types::Color::Inherit {
            fg
        } else {
            theme.palette.border
        };
        if let Some((r, g, b)) = super::support::color_rgb(color) {
            cairo_set_source_rgba(
                cr,
                r as f64 / 255.0,
                g as f64 / 255.0,
                b as f64 / 255.0,
                1.0,
            );
        }
        cairo_set_line_width(cr, 1.0);
        cairo_new_path(cr);
        if vertical {
            let x = ((w - 1) / 2) as f64 + 0.5;
            cairo_move_to(cr, x, 0.0);
            cairo_line_to(cr, x, h as f64);
        } else {
            let y = ((h - 1) / 2) as f64 + 0.5;
            cairo_move_to(cr, 0.0, y);
            cairo_line_to(cr, w as f64, y);
        }
        cairo_stroke(cr);
        1
    })
    .unwrap_or(0)
}

pub(super) unsafe fn connect_im_context(
    im: *mut GtkIMContext,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let commit: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkIMContext, *const c_char, *mut c_void),
        GCallback,
    >(on_im_commit);
    let ctx = Box::into_raw(Box::new(SignalCtx { backend, id }));
    connect_with_flags(
        im as *mut c_void,
        b"commit",
        commit,
        ctx as *mut c_void,
        Some(drop_boxed_ctx),
        G_CONNECT_DEFAULT,
    );
    let preedit: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkIMContext, *mut c_void),
        GCallback,
    >(on_im_preedit_changed);
    let ctx = Box::into_raw(Box::new(SignalCtx { backend, id }));
    connect_with_flags(
        im as *mut c_void,
        b"preedit-changed",
        preedit,
        ctx as *mut c_void,
        Some(drop_boxed_ctx),
        G_CONNECT_DEFAULT,
    );
}

unsafe extern "C" fn on_im_commit(
    im: *mut GtkIMContext,
    text: *const c_char,
    data: *mut c_void,
) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return;
        }
        let text = super::support::cstr_to_string(text);
        widgets::self_drawn::on_im_commit(backend, ctx.id, im, &text);
    });
}

unsafe extern "C" fn on_im_preedit_changed(im: *mut GtkIMContext, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return;
        }
        widgets::self_drawn::on_im_preedit_changed(backend, ctx.id, im);
    });
}

// ---------------------------------------------------------------------------
// Phase 4 table/tree signals
// ---------------------------------------------------------------------------

unsafe fn connect_object_signal(
    object: *mut c_void,
    signal: &[u8],
    callback: GCallback,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let ctx = Box::into_raw(Box::new(SignalCtx { backend, id }));
    connect_with_flags(
        object,
        signal,
        callback,
        ctx as *mut c_void,
        Some(drop_boxed_ctx),
        G_CONNECT_DEFAULT,
    );
}

pub(super) unsafe fn connect_table_selection(
    tree_view: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let selection = gtk_tree_view_get_selection(tree_view);
    if selection.is_null() {
        return;
    }
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut c_void, *mut c_void),
        GCallback,
    >(on_table_selection_changed);
    connect_object_signal(selection, b"changed", cb, backend, id);
}

unsafe extern "C" fn on_table_selection_changed(_selection: *mut c_void, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping || backend.suppress_echo {
            return;
        }
        if backend.tables.contains_key(&ctx.id) {
            widgets::table::on_selection_changed(backend, ctx.id);
        } else if backend.trees.contains_key(&ctx.id) {
            widgets::tree::on_selection_changed(backend, ctx.id);
        }
    });
}

pub(super) unsafe fn connect_table_button(
    tree_view: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void, *mut c_void) -> c_int,
        GCallback,
    >(on_table_button_press);
    let ctx = Box::into_raw(Box::new(SignalCtx { backend, id }));
    connect(
        tree_view,
        b"button-press-event",
        cb,
        ctx as *mut c_void,
        Some(drop_boxed_ctx),
    );
}

unsafe extern "C" fn on_table_button_press(
    widget: *mut GtkWidget,
    event: *mut c_void,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping || backend.suppress_echo {
            return 0;
        }
        let (mut x, mut y, mut button) = (0, 0, 0);
        rsf_event_button(event, &mut x, &mut y, &mut button);
        let clicks = rsf_event_button_click_count(event);
        if backend.tables.contains_key(&ctx.id) {
            widgets::table::on_button_press(backend, ctx.id, widget, button, x, y, clicks);
        } else if backend.trees.contains_key(&ctx.id) {
            widgets::tree::on_button_press(backend, ctx.id, widget, button, x, y, clicks);
        }
        0
    })
    .unwrap_or(0)
}

pub(super) unsafe fn connect_table_overlay_button(
    overlay: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void, *mut c_void) -> c_int,
        GCallback,
    >(on_table_overlay_button);
    let ctx = Box::into_raw(Box::new(SignalCtx { backend, id }));
    connect(
        overlay,
        b"button-press-event",
        cb,
        ctx as *mut c_void,
        Some(drop_boxed_ctx),
    );
}

unsafe extern "C" fn on_table_overlay_button(
    _widget: *mut GtkWidget,
    event: *mut c_void,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping || backend.suppress_echo {
            return 0;
        }
        if widgets::table::on_overlay_button_press(backend, ctx.id, event) {
            1
        } else {
            0
        }
    })
    .unwrap_or(0)
}

pub(super) unsafe fn connect_table_size(
    tree_view: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut GtkAllocation, *mut c_void),
        GCallback,
    >(on_table_size_allocate);
    let ctx = Box::into_raw(Box::new(SignalCtx { backend, id }));
    connect(
        tree_view,
        b"size-allocate",
        cb,
        ctx as *mut c_void,
        Some(drop_boxed_ctx),
    );
}

unsafe extern "C" fn on_table_size_allocate(
    _widget: *mut GtkWidget,
    _allocation: *mut GtkAllocation,
    data: *mut c_void,
) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return;
        }
        if backend.tables.contains_key(&ctx.id) {
            widgets::table::on_size_allocate(backend, ctx.id);
        } else if backend.trees.contains_key(&ctx.id) {
            widgets::tree::on_size_allocate(backend, ctx.id);
        }
    });
}

pub(super) unsafe fn connect_table_adjustment(
    adjustment: *mut GtkAdjustment,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkAdjustment, *mut c_void),
        GCallback,
    >(on_table_adjustment);
    connect_object_signal(adjustment as *mut c_void, b"value-changed", cb, backend, id);
    connect_object_signal(adjustment as *mut c_void, b"changed", cb, backend, id);
}

unsafe extern "C" fn on_table_adjustment(_adjustment: *mut GtkAdjustment, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return;
        }
        if backend.tables.contains_key(&ctx.id) {
            widgets::table::on_scroll(backend, ctx.id);
        } else if backend.trees.contains_key(&ctx.id) {
            widgets::tree::on_scroll(backend, ctx.id);
        }
    });
}

pub(super) unsafe fn connect_header_clicked(
    column: *mut c_void,
    backend: *mut Gtk3Backend,
    id: EltId,
) {
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut c_void, *mut c_void),
        GCallback,
    >(on_header_clicked);
    connect_object_signal(column, b"clicked", cb, backend, id);
}

unsafe extern "C" fn on_header_clicked(column: *mut c_void, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping || backend.suppress_echo {
            return;
        }
        if backend.tables.contains_key(&ctx.id) {
            widgets::table::on_header_clicked(backend, ctx.id, column);
        } else if backend.trees.contains_key(&ctx.id) {
            widgets::tree::on_header_clicked(backend, ctx.id, column);
        }
    });
}

pub(super) unsafe fn connect_splitter_pane_host(
    host: *mut GtkWidget,
    backend: *mut Gtk3Backend,
    pane: EltId,
) {
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut GtkAllocation, *mut c_void),
        GCallback,
    >(on_splitter_pane_host_size_allocate);
    let ctx = Box::into_raw(Box::new(SignalCtx { backend, id: pane }));
    connect(
        host,
        b"size-allocate",
        cb,
        ctx as *mut c_void,
        Some(drop_boxed_ctx),
    );
}

unsafe extern "C" fn on_splitter_pane_host_size_allocate(
    _widget: *mut GtkWidget,
    allocation: *mut GtkAllocation,
    data: *mut c_void,
) {
    crate::panic_guard::guard(|| {
        let ctx = &*(data as *const SignalCtx);
        let backend = &mut *ctx.backend;
        if backend.dropping || allocation.is_null() {
            return;
        }
        let (w, h) = ((*allocation).width, (*allocation).height);
        widgets::splitter::on_pane_host_allocated(backend, ctx.id, w, h);
    });
}

