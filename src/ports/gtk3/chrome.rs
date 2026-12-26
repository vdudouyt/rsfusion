//! Native GTK3 window chrome: menu bar, toolbars and tray icon.

use super::ffi::*;
use super::support;
use super::Gtk3Backend;
use crate::menu::{MenuBarEntry, MenuItem};
use crate::toolbar::ToolBarConfig;
use crate::tray::TrayIconConfig;
use crate::tree::{EltId, Event};
use std::ffi::c_void;
use std::os::raw::{c_char, c_uint};

struct ActionCtx {
    backend: *mut Gtk3Backend,
    root: EltId,
    action: String,
}

unsafe extern "C" fn drop_action_ctx(data: *mut c_void, _closure: *mut c_void) {
    crate::panic_guard::guard(|| {
        if !data.is_null() {
            drop(Box::from_raw(data as *mut ActionCtx));
        }
    });
}

unsafe extern "C" fn on_action_activate(_widget: *mut GtkWidget, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        if data.is_null() {
            return;
        }
        let ctx = &*(data as *const ActionCtx);
        if ctx.backend.is_null() {
            return;
        }
        let backend = &mut *ctx.backend;
        if backend.dropping || backend.suppress_echo {
            return;
        }
        backend.fire_event(ctx.root, Event::MenuAction(ctx.action.clone()));
    });
}

pub(super) unsafe fn connect_action_signal(
    object: *mut c_void,
    signal: &[u8],
    backend: *mut Gtk3Backend,
    root: EltId,
    action: String,
) {
    if object.is_null() {
        return;
    }
    let name: Vec<u8> = if signal.last() == Some(&0) {
        signal.to_vec()
    } else {
        let mut v = signal.to_vec();
        v.push(0);
        v
    };
    let ctx = Box::into_raw(Box::new(ActionCtx {
        backend,
        root,
        action,
    }));
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void),
        GCallback,
    >(on_action_activate);
    g_signal_connect_data(
        object,
        name.as_ptr() as *const c_char,
        cb,
        ctx as *mut c_void,
        Some(drop_action_ctx),
        G_CONNECT_DEFAULT,
    );
}

fn plain_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '&' {
            if chars.peek() == Some(&'&') {
                out.push('&');
                chars.next();
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Convert Qt-style `&File` mnemonics to GTK's `_File` spelling. Returns
/// `None` when there is no ampersand, so labels containing literal underscores
/// can be passed to `..._with_label` instead of being parsed as mnemonics.
fn mnemonic_label(label: &str) -> Option<String> {
    if !label.contains('&') {
        return None;
    }
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '&' {
            if chars.peek() == Some(&'&') {
                out.push('&');
                chars.next();
            } else if chars.peek().is_some() {
                out.push('_');
            }
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

#[derive(Clone, Copy)]
pub(super) enum MenuSink {
    Fire {
        backend: *mut Gtk3Backend,
        root: EltId,
    },
    Pick {
        state: *mut MenuPickState,
    },
}

pub(super) struct MenuPickState {
    pub chosen: Option<usize>,
    pub done: bool,
}

struct PickCtx {
    state: *mut MenuPickState,
    index: Option<usize>,
}

unsafe extern "C" fn drop_pick_ctx(data: *mut c_void, _closure: *mut c_void) {
    crate::panic_guard::guard(|| {
        if !data.is_null() {
            drop(Box::from_raw(data as *mut PickCtx));
        }
    });
}

unsafe extern "C" fn on_pick_activate(_widget: *mut GtkWidget, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        if data.is_null() {
            return;
        }
        let ctx = &*(data as *const PickCtx);
        if ctx.state.is_null() {
            return;
        }
        let state = &mut *ctx.state;
        if let Some(index) = ctx.index {
            if state.chosen.is_none() {
                state.chosen = Some(index);
            }
        }
        state.done = true;
    });
}

unsafe fn connect_pick_signal(
    object: *mut GtkWidget,
    state: *mut MenuPickState,
    index: Option<usize>,
) {
    if object.is_null() {
        return;
    }
    let ctx = Box::into_raw(Box::new(PickCtx { state, index }));
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void),
        GCallback,
    >(on_pick_activate);
    g_signal_connect_data(
        object as *mut c_void,
        b"activate\0".as_ptr() as *const c_char,
        cb,
        ctx as *mut c_void,
        Some(drop_pick_ctx),
        G_CONNECT_DEFAULT,
    );
}

unsafe fn apply_icon_to_menu_item(item: *mut GtkWidget, name: &str) {
    if item.is_null() || name.is_empty() {
        return;
    }
    let pixbuf = support::scaled_icon_pixbuf(name, 16);
    if pixbuf.is_null() {
        return;
    }
    let image = gtk_image_new_from_pixbuf(pixbuf);
    support::unref_pixbuf(pixbuf);
    if image.is_null() {
        return;
    }
    gtk_image_menu_item_set_always_show_image(item, 1);
    gtk_image_menu_item_set_image(item, image);
}

unsafe fn new_menu_item(
    label: &str,
    item: &MenuItem,
    allow_image: bool,
) -> *mut GtkWidget {
    if item.checked.is_some() {
        let widget = if let Some(mnemonic) = mnemonic_label(label) {
            let c = support::cstring(&mnemonic);
            gtk_check_menu_item_new_with_mnemonic(c.as_ptr())
        } else {
            let c = support::cstring(label);
            gtk_check_menu_item_new_with_label(c.as_ptr())
        };
        if let Some(checked) = item.checked {
            gtk_check_menu_item_set_active(widget, if checked { 1 } else { 0 });
        }
        return widget;
    }
    let has_icon = allow_image
        && item
            .icon
            .as_deref()
            .map_or(false, |name| !name.is_empty());
    if has_icon {
        let widget = if let Some(mnemonic) = mnemonic_label(label) {
            let c = support::cstring(&mnemonic);
            gtk_image_menu_item_new_with_mnemonic(c.as_ptr())
        } else {
            let c = support::cstring(label);
            gtk_image_menu_item_new_with_label(c.as_ptr())
        };
        if let Some(name) = item.icon.as_deref() {
            apply_icon_to_menu_item(widget, name);
        }
        return widget;
    }
    if let Some(mnemonic) = mnemonic_label(label) {
        let c = support::cstring(&mnemonic);
        gtk_menu_item_new_with_mnemonic(c.as_ptr())
    } else {
        let c = support::cstring(label);
        gtk_menu_item_new_with_label(c.as_ptr())
    }
}

unsafe fn populate_menu_level(
    menu: *mut GtkWidget,
    items: &[MenuItem],
    sink: MenuSink,
    accel_group: *mut GtkAccelGroup,
    global_accel_group: *mut GtkAccelGroup,
    inherited_top_index: Option<usize>,
    nested: bool,
) {
    for (idx, item) in items.iter().enumerate() {
        if item.separator {
            let sep = gtk_separator_menu_item_new();
            gtk_menu_shell_append(menu, sep);
            continue;
        }

        let top_index = inherited_top_index.unwrap_or(idx);

        if !item.children.is_empty() {
            let sub_item = new_menu_item(&item.label, item, true);
            if let Some(tip) = item.tooltip.as_deref().filter(|t| !t.is_empty()) {
                let c = support::cstring(tip);
                gtk_widget_set_tooltip_text(sub_item, c.as_ptr());
            }
            let submenu = gtk_menu_new();
            if !accel_group.is_null() {
                gtk_menu_set_accel_group(submenu, accel_group);
            }
            populate_menu_level(
                submenu,
                &item.children,
                sink,
                accel_group,
                global_accel_group,
                Some(top_index),
                true,
            );
            gtk_menu_item_set_submenu(sub_item, submenu);
            gtk_menu_shell_append(menu, sub_item);
            continue;
        }

        let has_action = item
            .action
            .as_deref()
            .map_or(false, |name| !name.is_empty());
        if item.label.is_empty()
            && !has_action
            && item.icon.is_none()
            && item.tooltip.is_none()
            && item.shortcut.is_none()
            && item.checked.is_none()
        {
            continue;
        }

        let menu_item = new_menu_item(&item.label, item, true);
        if let Some(tip) = item.tooltip.as_deref().filter(|t| !t.is_empty()) {
            let c = support::cstring(tip);
            gtk_widget_set_tooltip_text(menu_item, c.as_ptr());
        }
        if let Some(shortcut) = item.shortcut.as_deref().filter(|s| !s.is_empty()) {
            if let Some((keyval, mods)) = super::shortcuts::parse_accelerator(shortcut) {
                let mut register = true;
                match sink {
                    MenuSink::Fire { backend, .. } => {
                        if !backend.is_null() && !global_accel_group.is_null() {
                            register = (*backend)
                                .accel_keys
                                .insert((keyval, mods));
                        }
                    }
                    MenuSink::Pick { .. } => {
                        // Context menus are transient; their own menu accel
                        // group is enough for display while open.
                        if !accel_group.is_null() {
                            let signal = support::cstring("activate");
                            gtk_widget_add_accelerator(
                                menu_item,
                                signal.as_ptr(),
                                accel_group,
                                keyval as c_uint,
                                mods as c_uint,
                                GTK_ACCEL_VISIBLE,
                            );
                        }
                    }
                }
                if register {
                    if let MenuSink::Fire { .. } = sink {
                        if !global_accel_group.is_null() {
                            let signal = support::cstring("activate");
                            gtk_widget_add_accelerator(
                                menu_item,
                                signal.as_ptr(),
                                global_accel_group,
                                keyval as c_uint,
                                mods as c_uint,
                                GTK_ACCEL_VISIBLE,
                            );
                        }
                    }
                }
                // GtkAccelLabel only resolves the accelerator through an accel
                // path/group on some GTK themes; set the displayed key/modifiers
                // explicitly so the shortcut is visible in the menu row too.
                rsf_gtk_menu_item_set_accel_display(
                    menu_item,
                    keyval as c_uint,
                    mods as c_uint,
                );
            }
        }

        match sink {
            MenuSink::Fire { backend, root } => {
                if let Some(action) = item.action.as_deref().filter(|name| !name.is_empty()) {
                    connect_action_signal(
                        menu_item as *mut c_void,
                        b"activate",
                        backend,
                        root,
                        action.to_string(),
                    );
                }
            }
            MenuSink::Pick { state } => {
                connect_pick_signal(
                    menu_item,
                    state,
                    if nested { None } else { Some(top_index) },
                );
            }
        }
        gtk_menu_shell_append(menu, menu_item);
    }
}

pub(super) unsafe fn build_context_menu(
    items: &[MenuItem],
    state: *mut MenuPickState,
) -> *mut GtkWidget {
    let menu = gtk_menu_new();
    let group = gtk_accel_group_new();
    if !group.is_null() {
        gtk_menu_set_accel_group(menu, group);
        g_object_unref(group as *mut c_void);
    }
    populate_menu_level(
        menu,
        items,
        MenuSink::Pick { state },
        group,
        std::ptr::null_mut(),
        None,
        false,
    );
    gtk_widget_show_all(menu);
    menu
}

pub(super) unsafe fn install_menu_bar(
    backend: &mut Gtk3Backend,
    root: EltId,
    entries: &[MenuBarEntry],
) {
    if backend.main_window.is_null() || entries.is_empty() {
        return;
    }
    if !backend.main_menu_bar.is_null() {
        gtk_widget_destroy(backend.main_menu_bar);
        backend.main_menu_bar = std::ptr::null_mut();
    }
    if !backend.main_accel_group.is_null() {
        gtk_window_remove_accel_group(backend.main_window, backend.main_accel_group);
        backend.main_accel_group = std::ptr::null_mut();
    }

    let group = gtk_accel_group_new();
    gtk_window_add_accel_group(backend.main_window, group);
    g_object_unref(group as *mut c_void);
    backend.main_accel_group = group;
    backend.accel_keys.clear();

    let bar = gtk_menu_bar_new();
    for entry in entries {
        let menu = gtk_menu_new();
        gtk_menu_set_accel_group(menu, group);
        populate_menu_level(
            menu,
            &entry.items,
            MenuSink::Fire {
                backend: backend as *mut Gtk3Backend,
                root,
            },
            group,
            group,
            None,
            false,
        );
        let item = if let Some(mnemonic) = mnemonic_label(&entry.label) {
            let c = support::cstring(&mnemonic);
            gtk_menu_item_new_with_mnemonic(c.as_ptr())
        } else {
            let c = support::cstring(&entry.label);
            gtk_menu_item_new_with_label(c.as_ptr())
        };
        gtk_menu_item_set_submenu(item, menu);
        gtk_menu_shell_append(bar, item);
    }
    let slot = backend.menu_bar_slot;
    if !slot.is_null() {
        gtk_box_pack_start(slot, bar, 0, 1, 0);
        gtk_widget_show_all(slot);
    }
    backend.main_menu_bar = bar;
}

unsafe fn ensure_main_accel_group(backend: &mut Gtk3Backend) -> *mut GtkAccelGroup {
    if backend.main_accel_group.is_null() && !backend.main_window.is_null() {
        let group = gtk_accel_group_new();
        if !group.is_null() {
            gtk_window_add_accel_group(backend.main_window, group);
            g_object_unref(group as *mut c_void);
            backend.main_accel_group = group;
        }
    }
    backend.main_accel_group
}

unsafe fn apply_toolbar_icon(button: *mut GtkWidget, icon_name: Option<&str>) {
    let Some(name) = icon_name.filter(|name| !name.is_empty()) else {
        return;
    };
    let pixbuf = support::scaled_icon_pixbuf(name, 24);
    if pixbuf.is_null() {
        return;
    }
    let image = gtk_image_new_from_pixbuf(pixbuf);
    support::unref_pixbuf(pixbuf);
    if image.is_null() {
        return;
    }
    gtk_tool_button_set_icon_widget(button, image);
}

pub(super) unsafe fn install_tool_bar(
    backend: &mut Gtk3Backend,
    root: EltId,
    config: &ToolBarConfig,
) {
    if backend.main_window.is_null() {
        return;
    }
    let position = config.position.trim();
    let (area, vertical) = match position {
        "left" => (backend.left_area, true),
        "right" => (backend.right_area, true),
        "bottom" => (backend.bottom_area, false),
        _ => (backend.top_area, false),
    };
    if area.is_null() {
        return;
    }

    let bar = gtk_toolbar_new();
    gtk_toolbar_set_style(bar, GTK_TOOLBAR_BOTH_HORIZ);
    gtk_toolbar_set_show_arrow(bar, 1);
    if vertical {
        gtk_orientable_set_orientation(bar as *mut c_void, GTK_ORIENTATION_VERTICAL);
    } else {
        gtk_orientable_set_orientation(bar as *mut c_void, GTK_ORIENTATION_HORIZONTAL);
    }
    if !config.label.is_empty() {
        let c = support::cstring(&config.label);
        gtk_widget_set_tooltip_text(bar, c.as_ptr());
    }
    if let Some(name) = config.icon.as_deref().filter(|name| !name.is_empty()) {
        // Decode/validate the declared toolbar icon; GtkToolbar itself has no
        // image slot, so keeping the embedded pixbuf decodable is all that is
        // needed here (no custom CSS or extra widget is introduced).
        let pixbuf = support::scaled_icon_pixbuf(name, 24);
        if !pixbuf.is_null() {
            support::unref_pixbuf(pixbuf);
        }
    }

    let self_ptr: *mut Gtk3Backend = backend;
    for item in &config.items {
        if item.separator {
            let sep = gtk_separator_tool_item_new();
            gtk_toolbar_insert(bar, sep, -1);
            continue;
        }
        let has_action = item
            .action
            .as_deref()
            .map_or(false, |name| !name.is_empty());
        if item.label.is_empty()
            && !has_action
            && item.icon.is_none()
            && item.tooltip.is_none()
            && item.shortcut.is_none()
            && item.checked.is_none()
        {
            continue;
        }
        let label = plain_label(&item.label);
        let c_label = support::cstring(&label);
        let button = if item.checked.is_some() {
            let btn = gtk_toggle_tool_button_new();
            gtk_tool_button_set_label(btn, c_label.as_ptr());
            apply_toolbar_icon(btn, item.icon.as_deref());
            if let Some(checked) = item.checked {
                gtk_toggle_tool_button_set_active(btn, if checked { 1 } else { 0 });
            }
            btn
        } else {
            let btn = gtk_tool_button_new(std::ptr::null_mut(), c_label.as_ptr());
            apply_toolbar_icon(btn, item.icon.as_deref());
            btn
        };
        let shortcut_text = item.shortcut.as_deref().filter(|s| !s.is_empty());
        let tooltip = match (item.tooltip.as_deref().filter(|tip| !tip.is_empty()), shortcut_text) {
            (Some(tip), Some(shortcut)) => Some(format!("{tip} ({shortcut})")),
            (Some(tip), None) => Some(tip.to_string()),
            (None, Some(shortcut)) => Some(shortcut.to_string()),
            (None, None) => None,
        };
        if let Some(tip) = tooltip.as_deref() {
            let c = support::cstring(tip);
            gtk_tool_item_set_tooltip_text(button, c.as_ptr());
        }
        let has_action = item
            .action
            .as_deref()
            .map_or(false, |name| !name.is_empty());
        if let Some(action) = item.action.as_deref().filter(|name| !name.is_empty()) {
            connect_action_signal(
                button as *mut c_void,
                b"clicked",
                self_ptr,
                root,
                action.to_string(),
            );
        }
        if has_action {
            if let Some(shortcut) = shortcut_text {
                if let Some((keyval, mods)) = super::shortcuts::parse_accelerator(shortcut) {
                    let group = ensure_main_accel_group(backend);
                    if !group.is_null() && backend.accel_keys.insert((keyval, mods)) {
                        let signal = support::cstring("clicked");
                        gtk_widget_add_accelerator(
                            button,
                            signal.as_ptr(),
                            group,
                            keyval as c_uint,
                            mods as c_uint,
                            GTK_ACCEL_VISIBLE,
                        );
                    }
                }
            }
        }
        gtk_widget_show_all(button);
        gtk_toolbar_insert(bar, button, -1);
    }

    gtk_box_pack_start(area, bar, 0, if vertical { 0 } else { 1 }, 0);
    gtk_widget_show(area);
    gtk_widget_show_all(bar);
    if config.hidden {
        gtk_widget_hide(bar);
    }
}

struct TrayPopupCtx {
    menu: *mut GtkWidget,
}

unsafe extern "C" fn drop_tray_popup_ctx(data: *mut c_void, _closure: *mut c_void) {
    crate::panic_guard::guard(|| {
        if !data.is_null() {
            drop(Box::from_raw(data as *mut TrayPopupCtx));
        }
    });
}

unsafe extern "C" fn on_tray_popup(
    icon: *mut GtkStatusIcon,
    button: c_uint,
    activate_time: c_uint,
    data: *mut c_void,
) {
    crate::panic_guard::guard(|| {
        if data.is_null() || icon.is_null() {
            return;
        }
        let ctx = &*(data as *const TrayPopupCtx);
        if ctx.menu.is_null() {
            return;
        }
        rsf_gtk_status_icon_popup_menu(icon, ctx.menu, button, activate_time);
    });
}

pub(super) unsafe fn install_tray_icon(
    backend: &mut Gtk3Backend,
    root: EltId,
    config: &TrayIconConfig,
) {
    let mut pixbuf = std::ptr::null_mut();
    let explicit_icon = config
        .icon
        .as_deref()
        .filter(|name| !name.is_empty())
        .is_some();
    if let Some(name) = config.icon.as_deref().filter(|name| !name.is_empty()) {
        pixbuf = support::scaled_icon_pixbuf(name, 24);
    }
    let uses_fallback = !explicit_icon || pixbuf.is_null();
    if pixbuf.is_null() && !backend.window_icon.is_null() {
        let scaled = rsf_pixbuf_scale_square(backend.window_icon, 24);
        if !scaled.is_null() {
            pixbuf = scaled;
        }
    }
    if pixbuf.is_null() {
        pixbuf = support::fallback_icon_pixbuf(24);
    }
    let icon = gtk_status_icon_new_from_pixbuf(pixbuf);
    if !pixbuf.is_null() {
        support::unref_pixbuf(pixbuf);
    }
    if icon.is_null() {
        return;
    }
    if !config.tooltip.is_empty() {
        let c = support::cstring(&config.tooltip);
        gtk_status_icon_set_has_tooltip(icon, 1);
        gtk_status_icon_set_tooltip_text(icon, c.as_ptr());
        gtk_status_icon_set_title(icon, c.as_ptr());
    } else {
        let c = support::cstring("Rsfusion");
        gtk_status_icon_set_title(icon, c.as_ptr());
    }

    let menu = gtk_menu_new();
    let group = gtk_accel_group_new();
    if !group.is_null() {
        gtk_menu_set_accel_group(menu, group);
        g_object_unref(group as *mut c_void);
    }
    let main_group = ensure_main_accel_group(backend);
    populate_menu_level(
        menu,
        &config.items,
        MenuSink::Fire {
            backend: backend as *mut Gtk3Backend,
            root,
        },
        group,
        main_group,
        None,
        false,
    );
    gtk_widget_show_all(menu);

    let ctx = Box::into_raw(Box::new(TrayPopupCtx { menu }));
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkStatusIcon, c_uint, c_uint, *mut c_void),
        GCallback,
    >(on_tray_popup);
    g_signal_connect_data(
        icon as *mut c_void,
        b"popup-menu\0".as_ptr() as *const c_char,
        cb,
        ctx as *mut c_void,
        Some(drop_tray_popup_ctx),
        G_CONNECT_DEFAULT,
    );
    gtk_status_icon_set_visible(icon, if config.visible { 1 } else { 0 });
    backend.trays.push(super::TrayEntry {
        icon,
        menu,
        uses_fallback,
    });
}
