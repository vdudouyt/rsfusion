//! Raw C FFI declarations for the GTK3 backend.
//!
//! Only the small subset the port needs lives here. Most ABI-sensitive access
//! (GdkEvent field layouts, custom container, Pango/Cairo helpers) is delegated
//! to `gtk_helpers.c`, compiled by build.rs and linked as a static archive.

#![allow(non_snake_case)]
#![allow(dead_code)]

use std::os::raw::{c_char, c_double, c_int, c_uint, c_ulong, c_void};

#[repr(C)]
pub struct GtkWidget {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GdkWindow {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GdkPixbuf {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GError {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkSettings {
    _private: [u8; 0],
}
#[repr(C)]
pub struct PangoLayout {
    _private: [u8; 0],
}
#[repr(C)]
pub struct PangoContext {
    _private: [u8; 0],
}
#[repr(C)]
pub struct PangoFontDescription {
    _private: [u8; 0],
}
#[repr(C)]
pub struct cairo_t {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkAdjustment {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkIMContext {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GdkEvent {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkTextBuffer {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkStatusIcon {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkAccelGroup {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkFileFilter {
    _private: [u8; 0],
}
#[repr(C)]
pub struct PangoFontMap {
    _private: [u8; 0],
}
#[repr(C)]
pub struct PangoFontFamily {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct GdkRGBA {
    pub red: f64,
    pub green: f64,
    pub blue: f64,
    pub alpha: f64,
}

pub const GTK_RESPONSE_NONE: c_int = -1;
pub const GTK_RESPONSE_REJECT: c_int = -2;
pub const GTK_RESPONSE_ACCEPT: c_int = -3;
pub const GTK_RESPONSE_DELETE_EVENT: c_int = -4;
pub const GTK_RESPONSE_OK: c_int = -5;
pub const GTK_RESPONSE_CANCEL: c_int = -6;
pub const GTK_RESPONSE_CLOSE: c_int = -7;
pub const GTK_RESPONSE_YES: c_int = -8;
pub const GTK_RESPONSE_NO: c_int = -9;

pub const GTK_TOOLBAR_ICONS: c_int = 0;
pub const GTK_TOOLBAR_TEXT: c_int = 1;
pub const GTK_TOOLBAR_BOTH: c_int = 2;
pub const GTK_TOOLBAR_BOTH_HORIZ: c_int = 3;

pub const GTK_WIN_POS_CENTER_ON_PARENT: c_int = 4;
pub const GTK_PHASE_CAPTURE: c_int = 1;
pub const GTK_ACCEL_VISIBLE: c_int = 1;
pub const GTK_FILE_CHOOSER_ACTION_OPEN: c_int = 0;
pub const GTK_FILE_CHOOSER_ACTION_SAVE: c_int = 1;
pub const GTK_FILE_CHOOSER_ACTION_SELECT_FOLDER: c_int = 2;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GtkRequisition {
    pub width: c_int,
    pub height: c_int,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GtkAllocation {
    pub x: c_int,
    pub y: c_int,
    pub width: c_int,
    pub height: c_int,
}

pub type GCallback = Option<unsafe extern "C" fn()>;
pub type GClosureNotify = Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>;
pub type GSourceFunc = Option<unsafe extern "C" fn(*mut c_void) -> c_int>;
pub type GDestroyNotify = Option<unsafe extern "C" fn(*mut c_void)>;

pub const GTK_WINDOW_TOPLEVEL: c_int = 0;
pub const GTK_ORIENTATION_HORIZONTAL: c_int = 0;
pub const GTK_ORIENTATION_VERTICAL: c_int = 1;
pub const G_CONNECT_DEFAULT: c_int = 0;
pub const G_CONNECT_AFTER: c_int = 1;
pub const G_SOURCE_REMOVE: c_int = 0;
pub const G_PRIORITY_DEFAULT: c_int = 0;
pub const GTK_POLICY_AUTOMATIC: c_int = 1;
pub const GTK_POLICY_NEVER: c_int = 2;
pub const GTK_WRAP_WORD_CHAR: c_int = 3;
pub const GTK_SHADOW_ETCHED_IN: c_int = 3;
pub const GTK_ENTRY_ICON_PRIMARY: c_int = 0;

pub const GTK_ALIGN_FILL: c_int = 0;
pub const GTK_ALIGN_START: c_int = 1;
pub const GTK_ALIGN_END: c_int = 2;
pub const GTK_ALIGN_CENTER: c_int = 3;
pub const GTK_ALIGN_BASELINE: c_int = 4;

extern "C" {
    // GLib / GObject
    pub fn g_signal_connect_data(
        instance: *mut c_void,
        detailed_signal: *const c_char,
        c_handler: GCallback,
        data: *mut c_void,
        destroy_data: GClosureNotify,
        connect_flags: c_int,
    ) -> c_ulong;
    pub fn g_object_unref(object: *mut c_void);
    pub fn g_free(mem: *mut c_void);
    pub fn g_main_context_iteration(context: *mut c_void, may_block: c_int) -> c_int;
    pub fn g_main_context_pending(context: *mut c_void) -> c_int;
    pub fn g_main_context_invoke(
        context: *mut c_void,
        function: GSourceFunc,
        data: *mut c_void,
    );
    pub fn g_timeout_add_full(
        priority: c_int,
        interval: c_uint,
        function: GSourceFunc,
        data: *mut c_void,
        notify: GDestroyNotify,
    ) -> c_uint;
    pub fn g_idle_add_full(
        priority: c_int,
        function: GSourceFunc,
        data: *mut c_void,
        notify: GDestroyNotify,
    ) -> c_uint;
    pub fn g_source_remove(tag: c_uint) -> c_int;

    // GTK
    pub fn gtk_init(argc: *mut c_int, argv: *mut *mut *mut c_char);
    pub fn gtk_window_new(window_type: c_int) -> *mut GtkWidget;
    pub fn gtk_window_set_title(window: *mut GtkWidget, title: *const c_char);
    pub fn gtk_window_set_default_size(window: *mut GtkWidget, width: c_int, height: c_int);
    pub fn gtk_window_resize(window: *mut GtkWidget, width: c_int, height: c_int);
    pub fn gtk_window_set_modal(window: *mut GtkWidget, modal: c_int);
    pub fn gtk_window_set_transient_for(window: *mut GtkWidget, parent: *mut GtkWidget);
    pub fn gtk_window_set_destroy_with_parent(window: *mut GtkWidget, setting: c_int);
    pub fn gtk_window_set_icon(window: *mut GtkWidget, icon: *mut GdkPixbuf);
    pub fn gtk_window_set_default_icon(icon: *mut GdkPixbuf);
    pub fn gtk_window_set_default(window: *mut GtkWidget, default_widget: *mut GtkWidget);

    pub fn gtk_dialog_new() -> *mut GtkWidget;

    pub fn gtk_container_add(container: *mut GtkWidget, widget: *mut GtkWidget);
    pub fn gtk_container_remove(container: *mut GtkWidget, widget: *mut GtkWidget);
    pub fn gtk_box_pack_start(
        box_: *mut GtkWidget,
        child: *mut GtkWidget,
        expand: c_int,
        fill: c_int,
        padding: c_uint,
    );
    pub fn gtk_bin_get_child(bin: *mut GtkWidget) -> *mut GtkWidget;
    pub fn gtk_widget_destroy(widget: *mut GtkWidget);
    pub fn gtk_widget_show(widget: *mut GtkWidget);
    pub fn gtk_widget_show_all(widget: *mut GtkWidget);
    pub fn gtk_widget_hide(widget: *mut GtkWidget);
    pub fn gtk_widget_set_size_request(widget: *mut GtkWidget, width: c_int, height: c_int);
    pub fn gtk_widget_set_tooltip_text(widget: *mut GtkWidget, text: *const c_char);
    pub fn gtk_widget_set_sensitive(widget: *mut GtkWidget, sensitive: c_int);
    pub fn gtk_widget_set_can_focus(widget: *mut GtkWidget, can_focus: c_int);
    pub fn gtk_widget_set_can_default(widget: *mut GtkWidget, can_default: c_int);
    pub fn gtk_widget_set_no_show_all(widget: *mut GtkWidget, no_show_all: c_int);
    pub fn gtk_widget_grab_focus(widget: *mut GtkWidget);
    pub fn gtk_widget_get_mapped(widget: *mut GtkWidget) -> c_int;
    pub fn gtk_widget_get_visible(widget: *mut GtkWidget) -> c_int;
    pub fn gtk_widget_get_child_visible(widget: *mut GtkWidget) -> c_int;
    pub fn gtk_widget_get_allocation(widget: *mut GtkWidget, allocation: *mut GtkAllocation);
    pub fn gtk_widget_get_sensitive(widget: *mut GtkWidget) -> c_int;
    pub fn gtk_widget_get_parent(widget: *mut GtkWidget) -> *mut GtkWidget;
    pub fn gtk_widget_get_toplevel(widget: *mut GtkWidget) -> *mut GtkWidget;
    pub fn gtk_widget_get_window(widget: *mut GtkWidget) -> *mut GdkWindow;
    pub fn gtk_widget_get_allocated_width(widget: *mut GtkWidget) -> c_int;
    pub fn gtk_widget_get_allocated_height(widget: *mut GtkWidget) -> c_int;
    pub fn gtk_widget_get_preferred_size(
        widget: *mut GtkWidget,
        minimum_size: *mut GtkRequisition,
        natural_size: *mut GtkRequisition,
    );
    pub fn gtk_widget_queue_resize(widget: *mut GtkWidget);
    pub fn gtk_widget_queue_draw(widget: *mut GtkWidget);
    pub fn gtk_widget_set_halign(widget: *mut GtkWidget, align: c_int);
    pub fn gtk_widget_set_valign(widget: *mut GtkWidget, align: c_int);

    pub fn gtk_label_new(text: *const c_char) -> *mut GtkWidget;
    pub fn gtk_label_set_text(label: *mut GtkWidget, text: *const c_char);
    pub fn gtk_label_get_text(label: *mut GtkWidget) -> *const c_char;
    pub fn gtk_label_set_xalign(label: *mut GtkWidget, xalign: f32);
    pub fn gtk_label_set_yalign(label: *mut GtkWidget, yalign: f32);

    pub fn gtk_event_box_new() -> *mut GtkWidget;
    pub fn gtk_event_box_set_visible_window(event_box: *mut GtkWidget, visible_window: c_int);

    pub fn gtk_button_new() -> *mut GtkWidget;
    pub fn gtk_button_set_label(button: *mut GtkWidget, label: *const c_char);
    pub fn gtk_button_set_image(button: *mut GtkWidget, image: *mut GtkWidget);
    pub fn gtk_button_get_image(button: *mut GtkWidget) -> *mut GtkWidget;
    pub fn gtk_button_set_always_show_image(button: *mut GtkWidget, always_show: c_int);
    pub fn gtk_button_set_alignment(button: *mut GtkWidget, xalign: f32, yalign: f32);

    pub fn gtk_check_button_new() -> *mut GtkWidget;
    pub fn gtk_radio_button_new(group: *mut c_void) -> *mut GtkWidget;
    pub fn gtk_radio_button_get_group(radio_button: *mut GtkWidget) -> *mut c_void;
    pub fn gtk_toggle_button_set_active(button: *mut GtkWidget, is_active: c_int);
    pub fn gtk_toggle_button_get_active(button: *mut GtkWidget) -> c_int;

    pub fn gtk_link_button_new_with_label(
        uri: *const c_char,
        label: *const c_char,
    ) -> *mut GtkWidget;
    pub fn gtk_link_button_set_uri(link_button: *mut GtkWidget, uri: *const c_char);

    pub fn gtk_image_new() -> *mut GtkWidget;
    pub fn gtk_image_new_from_pixbuf(pixbuf: *mut GdkPixbuf) -> *mut GtkWidget;
    pub fn gtk_image_set_from_pixbuf(image: *mut GtkWidget, pixbuf: *mut GdkPixbuf);
    pub fn gtk_image_set_pixel_size(image: *mut GtkWidget, pixel_size: c_int);

    pub fn gtk_drawing_area_new() -> *mut GtkWidget;
    pub fn gtk_separator_new(orientation: c_int) -> *mut GtkWidget;
    pub fn gtk_box_new(orientation: c_int, spacing: c_int) -> *mut GtkWidget;

    // Cairo
    pub fn cairo_save(cr: *mut cairo_t);
    pub fn cairo_restore(cr: *mut cairo_t);
    pub fn cairo_set_source_rgba(cr: *mut cairo_t, r: c_double, g: c_double, b: c_double, a: c_double);
    pub fn cairo_set_line_width(cr: *mut cairo_t, width: c_double);
    pub fn cairo_new_path(cr: *mut cairo_t);
    pub fn cairo_move_to(cr: *mut cairo_t, x: c_double, y: c_double);
    pub fn cairo_line_to(cr: *mut cairo_t, x: c_double, y: c_double);
    pub fn cairo_rectangle(cr: *mut cairo_t, x: c_double, y: c_double, w: c_double, h: c_double);
    pub fn cairo_fill(cr: *mut cairo_t);
    pub fn cairo_stroke(cr: *mut cairo_t);
    pub fn cairo_clip(cr: *mut cairo_t);
    pub fn cairo_reset_clip(cr: *mut cairo_t);
    pub fn cairo_paint(cr: *mut cairo_t);

    // C shim (src/ports/gtk3/gtk_helpers.c)
    pub fn rsf_fixed_new() -> *mut GtkWidget;
    pub fn rsf_fixed_add(fixed: *mut GtkWidget, child: *mut GtkWidget);
    pub fn rsf_fixed_place(
        fixed: *mut GtkWidget,
        child: *mut GtkWidget,
        x: c_int,
        y: c_int,
        w: c_int,
        h: c_int,
    );
    pub fn rsf_fixed_remove(fixed: *mut GtkWidget, child: *mut GtkWidget);
    pub fn rsf_gtk_reparent_fixed(from: *mut GtkWidget, to: *mut GtkWidget, child: *mut GtkWidget);

    pub fn rsf_gtk_theme_name(out: *mut c_char, cap: c_int) -> c_int;
    pub fn rsf_gtk_theme_init();
    pub fn rsf_gtk_theme_color(role: c_int, r: *mut c_int, g: *mut c_int, b: *mut c_int) -> c_int;
    pub fn rsf_gtk_theme_font(
        fixed: c_int,
        out: *mut c_char,
        cap: c_int,
        pixel_size: *mut c_int,
    ) -> c_int;

    pub fn rsf_measure_text(
        family: *const c_char,
        size: c_int,
        bold: c_int,
        italic: c_int,
        underline: c_int,
        text: *const c_char,
        out_w: *mut c_int,
        out_h: *mut c_int,
    );
    pub fn rsf_font_metrics(
        family: *const c_char,
        size: c_int,
        bold: c_int,
        italic: c_int,
        underline: c_int,
        out_height: *mut c_int,
        out_ascent: *mut c_int,
        out_descent: *mut c_int,
    ) -> c_int;
    pub fn rsf_cairo_draw_text(
        cr: *mut cairo_t,
        family: *const c_char,
        size: c_int,
        bold: c_int,
        italic: c_int,
        underline: c_int,
        x: c_double,
        baseline_y: c_double,
        text: *const c_char,
    );
    pub fn rsf_cairo_draw_rgba(
        cr: *mut cairo_t,
        rgba: *const u8,
        w: c_int,
        h: c_int,
        dx: c_double,
        dy: c_double,
        dw: c_double,
        dh: c_double,
    );
    pub fn rsf_cairo_ellipse(
        cr: *mut cairo_t,
        x: c_double,
        y: c_double,
        w: c_double,
        h: c_double,
        fill: c_int,
    );
    pub fn rsf_cairo_round_rect(
        cr: *mut cairo_t,
        x: c_double,
        y: c_double,
        w: c_double,
        h: c_double,
        radius: c_double,
        fill: c_int,
    );

    pub fn rsf_event_button(pe: *const c_void, x: *mut c_int, y: *mut c_int, button: *mut c_int) -> c_int;
    pub fn rsf_event_motion(pe: *const c_void, x: *mut c_int, y: *mut c_int) -> c_int;
    pub fn rsf_event_scroll(
        pe: *const c_void,
        x: *mut c_int,
        y: *mut c_int,
        dx: *mut c_int,
        dy: *mut c_int,
    ) -> c_int;
    pub fn rsf_event_key(
        pe: *const c_void,
        keyval: *mut c_uint,
        state: *mut c_uint,
        unicode: *mut c_uint,
    ) -> c_int;

    pub fn rsf_gtk_is_label(widget: *mut GtkWidget) -> c_int;
    pub fn rsf_gtk_widget_is_editable_text(widget: *mut GtkWidget) -> c_int;
    pub fn rsf_gtk_self_drawn_setup(widget: *mut GtkWidget);
    pub fn rsf_gtk_button_set_flat(button: *mut GtkWidget, flat: c_int);
    pub fn rsf_gtk_button_set_down(button: *mut GtkWidget, down: c_int);
    pub fn rsf_gtk_window_set_min_size(
        window: *mut GtkWidget,
        content: *mut GtkWidget,
        w: c_int,
        h: c_int,
    );
    pub fn rsf_gtk_label_set_fg(widget: *mut GtkWidget, present: c_int, r: c_int, g: c_int, b: c_int);
    pub fn rsf_gtk_widget_set_colors(
        widget: *mut GtkWidget,
        fg_present: c_int,
        fr: c_int,
        fg: c_int,
        fb: c_int,
        bg_present: c_int,
        br: c_int,
        bg: c_int,
        bb: c_int,
    );
    pub fn rsf_gtk_widget_set_selected_colors(
        widget: *mut GtkWidget,
        fg_present: c_int,
        fr: c_int,
        fg: c_int,
        fb: c_int,
        bg_present: c_int,
        br: c_int,
        bg: c_int,
        bb: c_int,
    );
    pub fn rsf_gtk_dialog_setup(dialog: *mut GtkWidget) -> *mut GtkWidget;
    pub fn rsf_pixbuf_from_png(data: *const u8, len: c_int) -> *mut GdkPixbuf;
    pub fn rsf_gtk_snapshot(
        window: *mut GtkWidget,
        path: *const c_char,
        out_w: *mut c_int,
        out_h: *mut c_int,
    ) -> c_int;
    pub fn rsf_gtk_clipboard_set_text(text: *const c_char);
    pub fn rsf_gtk_clipboard_get_text() -> *mut c_char;
    pub fn rsf_gtk_clipboard_request_text(
        cb: unsafe extern "C" fn(*const c_char, *mut c_void),
        data: *mut c_void,
    );

    // ---- Phase 3 widgets ----
    pub fn gtk_entry_new() -> *mut GtkWidget;
    pub fn gtk_entry_set_text(entry: *mut GtkWidget, text: *const c_char);
    pub fn gtk_entry_get_text(entry: *mut GtkWidget) -> *const c_char;
    pub fn gtk_entry_set_placeholder_text(entry: *mut GtkWidget, text: *const c_char);
    pub fn gtk_entry_set_visibility(entry: *mut GtkWidget, visible: c_int);
    pub fn gtk_entry_set_width_chars(entry: *mut GtkWidget, n_chars: c_int);
    pub fn gtk_entry_set_activates_default(entry: *mut GtkWidget, setting: c_int);
    pub fn gtk_entry_set_alignment(entry: *mut GtkWidget, xalign: f32);

    pub fn gtk_scrolled_window_new(
        hadjustment: *mut c_void,
        vadjustment: *mut c_void,
    ) -> *mut GtkWidget;
    pub fn gtk_scrolled_window_set_policy(
        scrolled_window: *mut GtkWidget,
        hscrollbar_policy: c_int,
        vscrollbar_policy: c_int,
    );
    pub fn gtk_scrolled_window_set_shadow_type(scrolled_window: *mut GtkWidget, ty: c_int);
    pub fn gtk_scrolled_window_set_min_content_width(scrolled_window: *mut GtkWidget, width: c_int);
    pub fn gtk_scrolled_window_set_min_content_height(
        scrolled_window: *mut GtkWidget,
        height: c_int,
    );

    pub fn gtk_text_view_new() -> *mut GtkWidget;
    pub fn gtk_text_view_set_wrap_mode(text_view: *mut GtkWidget, wrap_mode: c_int);
    pub fn gtk_text_view_set_editable(text_view: *mut GtkWidget, setting: c_int);
    pub fn gtk_text_view_set_left_margin(text_view: *mut GtkWidget, left_margin: c_int);
    pub fn gtk_text_view_set_right_margin(text_view: *mut GtkWidget, right_margin: c_int);
    pub fn gtk_text_view_set_top_margin(text_view: *mut GtkWidget, top_margin: c_int);
    pub fn gtk_text_view_set_bottom_margin(text_view: *mut GtkWidget, bottom_margin: c_int);
    pub fn gtk_text_view_get_buffer(text_view: *mut GtkWidget) -> *mut GtkTextBuffer;

    pub fn gtk_combo_box_text_new() -> *mut GtkWidget;
    pub fn gtk_combo_box_text_remove_all(combo_box: *mut GtkWidget);
    pub fn gtk_combo_box_text_append_text(combo_box: *mut GtkWidget, text: *const c_char);
    pub fn gtk_combo_box_set_active(combo_box: *mut GtkWidget, index_: c_int);
    pub fn gtk_combo_box_get_active(combo_box: *mut GtkWidget) -> c_int;

    pub fn gtk_tree_view_new_with_model(model: *mut c_void) -> *mut GtkWidget;
    pub fn gtk_tree_view_get_selection(tree_view: *mut GtkWidget) -> *mut c_void;
    pub fn gtk_tree_view_get_model(tree_view: *mut GtkWidget) -> *mut c_void;

    pub fn gtk_scale_new(orientation: c_int, adjustment: *mut GtkAdjustment) -> *mut GtkWidget;
    pub fn gtk_scale_set_draw_value(scale: *mut GtkWidget, draw_value: c_int);
    pub fn gtk_adjustment_new(
        value: c_double,
        lower: c_double,
        upper: c_double,
        step_increment: c_double,
        page_increment: c_double,
        page_size: c_double,
    ) -> *mut GtkAdjustment;
    pub fn gtk_adjustment_get_value(adjustment: *mut GtkAdjustment) -> c_double;
    pub fn gtk_adjustment_set_value(adjustment: *mut GtkAdjustment, value: c_double);
    pub fn gtk_adjustment_configure(
        adjustment: *mut GtkAdjustment,
        value: c_double,
        lower: c_double,
        upper: c_double,
        step_increment: c_double,
        page_increment: c_double,
        page_size: c_double,
    );
    pub fn gtk_range_get_adjustment(range: *mut GtkWidget) -> *mut GtkAdjustment;

    pub fn gtk_spin_button_new_with_range(
        min: c_double,
        max: c_double,
        step: c_double,
    ) -> *mut GtkWidget;
    pub fn gtk_spin_button_set_digits(spin_button: *mut GtkWidget, digits: c_int);
    pub fn gtk_spin_button_set_range(spin_button: *mut GtkWidget, min: c_double, max: c_double);
    pub fn gtk_spin_button_set_value(spin_button: *mut GtkWidget, value: c_double);
    pub fn gtk_spin_button_get_value(spin_button: *mut GtkWidget) -> c_double;
    pub fn gtk_spin_button_get_value_as_int(spin_button: *mut GtkWidget) -> c_int;
    pub fn gtk_spin_button_set_increments(
        spin_button: *mut GtkWidget,
        step: c_double,
        page: c_double,
    );

    pub fn gtk_progress_bar_new() -> *mut GtkWidget;
    pub fn gtk_progress_bar_set_fraction(pbar: *mut GtkWidget, fraction: c_double);
    pub fn gtk_progress_bar_set_show_text(pbar: *mut GtkWidget, show_text: c_int);
    pub fn gtk_progress_bar_set_inverted(pbar: *mut GtkWidget, inverted: c_int);

    pub fn gtk_calendar_new() -> *mut GtkWidget;
    pub fn gtk_menu_button_new() -> *mut GtkWidget;
    pub fn gtk_menu_button_set_popover(menu_button: *mut GtkWidget, popover: *mut GtkWidget);
    pub fn gtk_popover_new(relative_to: *mut GtkWidget) -> *mut GtkWidget;
    pub fn gtk_popover_popdown(popover: *mut GtkWidget);
    pub fn gtk_popover_popup(popover: *mut GtkWidget);

    pub fn gtk_notebook_new() -> *mut GtkWidget;
    pub fn gtk_notebook_set_show_border(notebook: *mut GtkWidget, show_border: c_int);
    pub fn gtk_notebook_set_show_tabs(notebook: *mut GtkWidget, show_tabs: c_int);
    pub fn gtk_notebook_set_scrollable(notebook: *mut GtkWidget, scrollable: c_int);
    pub fn gtk_notebook_append_page(
        notebook: *mut GtkWidget,
        child: *mut GtkWidget,
        tab_label: *mut GtkWidget,
    ) -> c_int;
    pub fn gtk_notebook_remove_page(notebook: *mut GtkWidget, page_num: c_int);
    pub fn gtk_notebook_get_n_pages(notebook: *mut GtkWidget) -> c_int;
    pub fn gtk_notebook_get_nth_page(notebook: *mut GtkWidget, page_num: c_int) -> *mut GtkWidget;
    pub fn gtk_notebook_set_current_page(notebook: *mut GtkWidget, page_num: c_int);
    pub fn gtk_notebook_get_current_page(notebook: *mut GtkWidget) -> c_int;

    pub fn gtk_frame_new(label: *const c_char) -> *mut GtkWidget;
    pub fn gtk_frame_set_label(frame: *mut GtkWidget, label: *const c_char);
    pub fn gtk_frame_set_shadow_type(frame: *mut GtkWidget, ty: c_int);

    pub fn gtk_scrollbar_new(orientation: c_int, adjustment: *mut GtkAdjustment) -> *mut GtkWidget;
    pub fn gtk_orientable_set_orientation(orientable: *mut c_void, orientation: c_int);

    pub fn gtk_paned_new(orientation: c_int) -> *mut GtkWidget;
    pub fn gtk_paned_pack1(paned: *mut GtkWidget, child: *mut GtkWidget, resize: c_int, shrink: c_int);
    pub fn gtk_paned_pack2(paned: *mut GtkWidget, child: *mut GtkWidget, resize: c_int, shrink: c_int);
    pub fn gtk_paned_set_position(paned: *mut GtkWidget, position: c_int);
    pub fn gtk_paned_get_position(paned: *mut GtkWidget) -> c_int;
    pub fn gtk_paned_set_wide_handle(paned: *mut GtkWidget, wide: c_int);
    pub fn gtk_paned_get_child1(paned: *mut GtkWidget) -> *mut GtkWidget;
    pub fn gtk_paned_get_child2(paned: *mut GtkWidget) -> *mut GtkWidget;

    pub fn gtk_im_context_simple_new() -> *mut GtkIMContext;
    pub fn gtk_im_context_set_client_window(context: *mut GtkIMContext, window: *mut GdkWindow);
    pub fn gtk_im_context_filter_keypress(
        context: *mut GtkIMContext,
        event: *mut GdkEvent,
    ) -> c_int;
    pub fn gtk_im_context_focus_in(context: *mut GtkIMContext);
    pub fn gtk_im_context_focus_out(context: *mut GtkIMContext);
    pub fn gtk_im_context_reset(context: *mut GtkIMContext);

    pub fn rsf_pixbuf_scale_square(pixbuf: *mut GdkPixbuf, size: c_int) -> *mut GdkPixbuf;
    pub fn rsf_gtk_paned_move_second_to_first(paned: *mut GtkWidget);
    pub fn rsf_splitter_new() -> *mut GtkWidget;
    pub fn rsf_splitter_set_orientation(box_: *mut GtkWidget, horizontal: c_int);
    pub fn rsf_splitter_add_pane(box_: *mut GtkWidget, pane: *mut GtkWidget);
    pub fn rsf_splitter_remove_pane(box_: *mut GtkWidget, pane: *mut GtkWidget);
    pub fn rsf_splitter_set_weight(box_: *mut GtkWidget, pane: *mut GtkWidget, weight: c_double);
    pub fn rsf_splitter_get_weight(box_: *mut GtkWidget, pane: *mut GtkWidget) -> c_double;
    pub fn rsf_splitter_set_pane_visible(box_: *mut GtkWidget, pane: *mut GtkWidget, visible: c_int);
    pub fn rsf_splitter_queue_layout(box_: *mut GtkWidget);
    pub fn rsf_gtk_image_set_alignment(image: *mut GtkWidget, xalign: f32, yalign: f32);
    pub fn rsf_gtk_entry_set_leading_icon(entry: *mut GtkWidget, pixbuf: *mut GdkPixbuf);
    pub fn rsf_gtk_entry_selection_bounds(
        entry: *mut GtkWidget,
        start: *mut c_int,
        end: *mut c_int,
    ) -> c_int;
    pub fn rsf_gtk_entry_select(entry: *mut GtkWidget, start: c_int, end: c_int);
    pub fn rsf_gtk_text_view_is_empty(tv: *mut GtkWidget) -> c_int;
    pub fn rsf_gtk_text_view_get_text(tv: *mut GtkWidget) -> *mut c_char;
    pub fn rsf_gtk_text_view_set_text(tv: *mut GtkWidget, text: *const c_char);
    pub fn rsf_rt_clear(tv: *mut GtkWidget);
    pub fn rsf_rt_insert_run(
        tv: *mut GtkWidget,
        text: *const c_char,
        bold: c_int,
        italic: c_int,
        underline: c_int,
        strike: c_int,
        heading: c_int,
        href: *const c_char,
    );
    pub fn rsf_rt_insert_newline(tv: *mut GtkWidget, soft: c_int);
    pub fn rsf_rt_get_html(tv: *mut GtkWidget) -> *mut c_char;
    pub fn rsf_gtk_list_store_new_text() -> *mut c_void;
    pub fn rsf_gtk_list_view_setup(tv: *mut GtkWidget);
    pub fn rsf_gtk_list_view_clear(tv: *mut GtkWidget);
    pub fn rsf_gtk_list_view_append(tv: *mut GtkWidget, text: *const c_char);
    pub fn rsf_gtk_list_view_selected_rows(
        tv: *mut GtkWidget,
        out: *mut c_int,
        cap: c_int,
    ) -> c_int;
    pub fn rsf_gtk_list_view_select_rows(tv: *mut GtkWidget, rows: *const c_int, n: c_int);
    pub fn rsf_gtk_calendar_set_date(calendar: *mut GtkWidget, year: c_int, month: c_int, day: c_int);
    pub fn rsf_gtk_calendar_get_date(
        calendar: *mut GtkWidget,
        year: *mut c_int,
        month: *mut c_int,
        day: *mut c_int,
    );
    pub fn rsf_event_key_text(pe: *const c_void, out: *mut c_char, cap: c_int) -> c_int;
    pub fn rsf_gtk_im_context_get_preedit(
        context: *mut GtkIMContext,
        cursor: *mut c_int,
    ) -> *mut c_char;

    // ---- Phase 4: Table / Tree native views and cell overlay ----
    pub fn gtk_widget_translate_coordinates(
        src_widget: *mut GtkWidget,
        dest_widget: *mut GtkWidget,
        src_x: c_int,
        src_y: c_int,
        dest_x: *mut c_int,
        dest_y: *mut c_int,
    ) -> c_int;
    pub fn gtk_scrolled_window_set_overlay_scrolling(
        scrolled_window: *mut GtkWidget,
        overlay_scrolling: c_int,
    );
    pub fn gtk_scrolled_window_get_hadjustment(
        scrolled_window: *mut GtkWidget,
    ) -> *mut GtkAdjustment;
    pub fn gtk_scrolled_window_get_vadjustment(
        scrolled_window: *mut GtkWidget,
    ) -> *mut GtkAdjustment;
    pub fn gtk_tree_view_set_model(tree_view: *mut GtkWidget, model: *mut c_void);
    pub fn gtk_tree_selection_get_selected(
        selection: *mut c_void,
        model: *mut *mut c_void,
        iter: *mut c_void,
    ) -> c_int;

    pub fn rsf_clip_fixed_new() -> *mut GtkWidget;
    pub fn rsf_gtk_make_input_transparent(widget: *mut GtkWidget);
    pub fn rsf_gtk_install_cell_input_guard(widget: *mut GtkWidget, clip: *mut GtkWidget);
    pub fn rsf_gtk_install_wheel_forward(widget: *mut GtkWidget, box_: *mut GtkWidget);
    pub fn rsf_gtk_table_viewport_width(
        scrolled: *mut GtkWidget,
        tree: *mut GtkWidget,
    ) -> c_int;
    pub fn rsf_table_box_new() -> *mut GtkWidget;
    pub fn rsf_table_box_set_children(
        box_: *mut GtkWidget,
        main_child: *mut GtkWidget,
        clip_child: *mut GtkWidget,
    );
    pub fn rsf_table_box_set_clip(
        box_: *mut GtkWidget,
        x: c_int,
        y: c_int,
        w: c_int,
        h: c_int,
    );

    pub fn rsf_gtk_table_list_store_new(model_cols: c_int) -> *mut c_void;
    pub fn rsf_gtk_table_tree_store_new(model_cols: c_int) -> *mut c_void;
    pub fn rsf_gtk_table_list_store_clear(store: *mut c_void);
    pub fn rsf_gtk_table_tree_store_clear(store: *mut c_void);
    pub fn rsf_gtk_table_list_store_append(
        store: *mut c_void,
        model_cols: c_int,
        cells: *const RsfCellData,
        cell_count: c_int,
        row_height: c_int,
        top: c_int,
    );
    pub fn rsf_gtk_table_list_store_update_row(
        store: *mut c_void,
        model_cols: c_int,
        row_index: c_int,
        cells: *const RsfCellData,
        cell_count: c_int,
        row_height: c_int,
        top: c_int,
    );
    pub fn rsf_gtk_table_list_store_trim(store: *mut c_void, new_count: c_int);
    pub fn rsf_gtk_table_tree_store_fill(
        store: *mut c_void,
        model_cols: c_int,
        rows: *const RsfTreeRowData,
        row_count: c_int,
    );

    pub fn rsf_gtk_tree_view_set_model(tree: *mut GtkWidget, model: *mut c_void);
    pub fn rsf_gtk_tree_view_init(tree: *mut GtkWidget);
    pub fn rsf_gtk_tree_view_set_selection_mode(tree: *mut GtkWidget, mode: c_int);
    pub fn rsf_gtk_tree_view_set_grid_lines(tree: *mut GtkWidget, show: c_int);
    pub fn rsf_gtk_tree_view_set_headers_visible(tree: *mut GtkWidget, show: c_int);
    pub fn rsf_gtk_tree_view_set_column_width(
        tree: *mut GtkWidget,
        index: c_int,
        width: c_int,
        wrap: c_int,
    );
    pub fn rsf_gtk_tree_view_set_word_wrap(tree: *mut GtkWidget, wrap: c_int);
    pub fn rsf_gtk_tree_view_get_column_width(tree: *mut GtkWidget, index: c_int) -> c_int;
    pub fn rsf_gtk_tree_view_clear_columns(tree: *mut GtkWidget);
    pub fn rsf_gtk_tree_view_add_column(
        tree: *mut GtkWidget,
        logical_col: c_int,
        model_cols: c_int,
        title: *const c_char,
        header_align: f32,
    );
    pub fn rsf_gtk_tree_view_get_column(tree: *mut GtkWidget, index: c_int) -> *mut c_void;
    pub fn rsf_gtk_tree_view_column_index(tree: *mut GtkWidget, column: *mut c_void) -> c_int;
    pub fn rsf_gtk_tree_view_hit_test(
        tree: *mut GtkWidget,
        x: c_int,
        y: c_int,
        out_row: *mut c_int,
        out_col: *mut c_int,
    ) -> c_int;
    pub fn rsf_gtk_tree_view_selected_rows(
        tree: *mut GtkWidget,
        out: *mut c_int,
        cap: c_int,
    ) -> c_int;
    pub fn rsf_gtk_tree_view_select_rows(
        tree: *mut GtkWidget,
        rows: *const c_int,
        n: c_int,
    );
    pub fn rsf_gtk_tree_view_set_cursor_row(tree: *mut GtkWidget, row: c_int);
    pub fn rsf_gtk_tree_view_expand_all(tree: *mut GtkWidget);
    pub fn rsf_gtk_widget_offset_in(
        widget: *mut GtkWidget,
        ancestor: *mut GtkWidget,
        out_x: *mut c_int,
        out_y: *mut c_int,
    ) -> c_int;
    pub fn rsf_gtk_table_cell_rect(
        tree: *mut GtkWidget,
        scrolled: *mut GtkWidget,
        row: c_int,
        col: c_int,
        out_x: *mut c_int,
        out_y: *mut c_int,
        out_w: *mut c_int,
        out_h: *mut c_int,
    ) -> c_int;
    pub fn rsf_gtk_tree_view_visible_content_rect(
        tree: *mut GtkWidget,
        out_x: *mut c_int,
        out_y: *mut c_int,
        out_w: *mut c_int,
        out_h: *mut c_int,
    );
    pub fn rsf_event_button_click_count(pe: *const c_void) -> c_int;
    pub fn rsf_event_button_root(
        pe: *const c_void,
        xroot: *mut c_int,
        yroot: *mut c_int,
    ) -> c_int;
    pub fn rsf_gtk_widget_root_origin(
        widget: *mut GtkWidget,
        x: *mut c_int,
        y: *mut c_int,
    ) -> c_int;
    pub fn rsf_gtk_table_event_coords(
        tree: *mut GtkWidget,
        pe: *const c_void,
        x: *mut c_int,
        y: *mut c_int,
    ) -> c_int;
}

#[repr(C)]
pub struct RsfCellData {
    pub text: *const c_char,
    pub icon: *const c_void,
    pub fg: *const c_char,
    pub bg: *const c_char,
    pub weight: c_int,
    pub xalign: f32,
    pub pango_align: c_int,
    pub show_text: c_int,
    pub progress: c_int,
    pub progress_text: *const c_char,
    pub show_progress: c_int,
    pub sensitive: c_int,
    pub has_icon: c_int,
}

#[repr(C)]
pub struct RsfTreeRowData {
    pub depth: c_int,
    pub cells: *const RsfCellData,
    pub cell_count: c_int,
    pub row_height: c_int,
    pub top: c_int,
}

// ---- Phase 5: chrome, shortcuts and native dialogs ----
extern "C" {
    pub fn g_object_ref(object: *mut c_void) -> *mut c_void;
    pub fn g_object_ref_sink(object: *mut c_void) -> *mut c_void;
    pub fn g_signal_handler_disconnect(instance: *mut c_void, handler_id: c_ulong);
    pub fn gtk_widget_activate(widget: *mut GtkWidget) -> c_int;
    pub fn gtk_widget_set_hexpand(widget: *mut GtkWidget, expand: c_int);
    pub fn gtk_widget_set_vexpand(widget: *mut GtkWidget, expand: c_int);
    pub fn gtk_widget_set_margin_start(widget: *mut GtkWidget, margin: c_int);
    pub fn gtk_widget_set_margin_end(widget: *mut GtkWidget, margin: c_int);
    pub fn gtk_widget_set_margin_top(widget: *mut GtkWidget, margin: c_int);
    pub fn gtk_widget_set_margin_bottom(widget: *mut GtkWidget, margin: c_int);
    pub fn gtk_container_set_border_width(container: *mut GtkWidget, border_width: c_uint);
    pub fn gtk_box_set_spacing(box_: *mut GtkWidget, spacing: c_int);

    pub fn gtk_window_set_position(window: *mut GtkWidget, position: c_int);
    pub fn gtk_window_get_focus(window: *mut GtkWidget) -> *mut GtkWidget;
    pub fn gtk_window_get_default_widget(window: *mut GtkWidget) -> *mut GtkWidget;
    pub fn gtk_window_set_deletable(window: *mut GtkWidget, setting: c_int);
    pub fn gtk_window_add_accel_group(window: *mut GtkWidget, accel_group: *mut GtkAccelGroup);
    pub fn gtk_window_remove_accel_group(window: *mut GtkWidget, accel_group: *mut GtkAccelGroup);

    pub fn gtk_accel_group_new() -> *mut GtkAccelGroup;
    pub fn gtk_widget_add_accelerator(
        widget: *mut GtkWidget,
        accel_signal: *const c_char,
        accel_group: *mut GtkAccelGroup,
        accel_key: c_uint,
        accel_mods: c_uint,
        accel_flags: c_int,
    );

    pub fn gtk_menu_bar_new() -> *mut GtkWidget;
    pub fn gtk_menu_new() -> *mut GtkWidget;
    pub fn gtk_menu_shell_append(menu_shell: *mut GtkWidget, child: *mut GtkWidget);
    pub fn gtk_menu_item_new() -> *mut GtkWidget;
    pub fn gtk_menu_item_new_with_label(label: *const c_char) -> *mut GtkWidget;
    pub fn gtk_menu_item_new_with_mnemonic(label: *const c_char) -> *mut GtkWidget;
    pub fn gtk_menu_item_set_submenu(menu_item: *mut GtkWidget, submenu: *mut GtkWidget);
    pub fn gtk_check_menu_item_new_with_label(label: *const c_char) -> *mut GtkWidget;
    pub fn gtk_check_menu_item_new_with_mnemonic(label: *const c_char) -> *mut GtkWidget;
    pub fn gtk_check_menu_item_set_active(item: *mut GtkWidget, is_active: c_int);
    pub fn gtk_separator_menu_item_new() -> *mut GtkWidget;
    pub fn gtk_image_menu_item_new_with_label(label: *const c_char) -> *mut GtkWidget;
    pub fn gtk_image_menu_item_new_with_mnemonic(label: *const c_char) -> *mut GtkWidget;
    pub fn gtk_image_menu_item_set_image(image_menu_item: *mut GtkWidget, image: *mut GtkWidget);
    pub fn gtk_image_menu_item_set_always_show_image(
        image_menu_item: *mut GtkWidget,
        always_show: c_int,
    );
    pub fn gtk_menu_set_accel_group(menu: *mut GtkWidget, accel_group: *mut GtkAccelGroup);
    pub fn gtk_menu_popdown(menu: *mut GtkWidget);
    pub fn gtk_menu_attach_to_widget(
        menu: *mut GtkWidget,
        attach_widget: *mut GtkWidget,
        detacher: Option<unsafe extern "C" fn(*mut GtkWidget, *mut GtkWidget)>,
    );
    pub fn gtk_menu_detach(menu: *mut GtkWidget);

    pub fn gtk_toolbar_new() -> *mut GtkWidget;
    pub fn gtk_toolbar_insert(toolbar: *mut GtkWidget, item: *mut GtkWidget, pos: c_int);
    pub fn gtk_toolbar_set_style(toolbar: *mut GtkWidget, style: c_int);
    pub fn gtk_toolbar_set_show_arrow(toolbar: *mut GtkWidget, show_arrow: c_int);
    pub fn gtk_tool_button_new(
        icon_widget: *mut GtkWidget,
        label: *const c_char,
    ) -> *mut GtkWidget;
    pub fn gtk_tool_button_set_label(button: *mut GtkWidget, label: *const c_char);
    pub fn gtk_tool_button_set_icon_widget(button: *mut GtkWidget, icon_widget: *mut GtkWidget);
    pub fn gtk_toggle_tool_button_new() -> *mut GtkWidget;
    pub fn gtk_toggle_tool_button_set_active(button: *mut GtkWidget, is_active: c_int);
    pub fn gtk_tool_item_set_tooltip_text(tool_item: *mut GtkWidget, text: *const c_char);
    pub fn gtk_separator_tool_item_new() -> *mut GtkWidget;

    pub fn gtk_status_icon_new_from_pixbuf(pixbuf: *mut GdkPixbuf) -> *mut GtkStatusIcon;
    pub fn gtk_status_icon_set_from_pixbuf(
        status_icon: *mut GtkStatusIcon,
        pixbuf: *mut GdkPixbuf,
    );
    pub fn gtk_status_icon_set_has_tooltip(status_icon: *mut GtkStatusIcon, has_tooltip: c_int);
    pub fn gtk_status_icon_set_tooltip_text(
        status_icon: *mut GtkStatusIcon,
        text: *const c_char,
    );
    pub fn gtk_status_icon_set_title(status_icon: *mut GtkStatusIcon, title: *const c_char);
    pub fn gtk_status_icon_set_visible(status_icon: *mut GtkStatusIcon, visible: c_int);
    pub fn gtk_status_icon_get_visible(status_icon: *mut GtkStatusIcon) -> c_int;
    pub fn gtk_status_icon_is_embedded(status_icon: *mut GtkStatusIcon) -> c_int;

    pub fn gtk_event_controller_key_new(widget: *mut GtkWidget) -> *mut c_void;
    pub fn gtk_event_controller_set_propagation_phase(
        controller: *mut c_void,
        phase: c_int,
    );

    pub fn gtk_dialog_add_button(
        dialog: *mut GtkWidget,
        button_text: *const c_char,
        response_id: c_int,
    ) -> *mut GtkWidget;
    pub fn gtk_dialog_set_default_response(dialog: *mut GtkWidget, response_id: c_int);
    pub fn gtk_dialog_get_content_area(dialog: *mut GtkWidget) -> *mut GtkWidget;
    pub fn gtk_dialog_response(dialog: *mut GtkWidget, response_id: c_int);
    pub fn gtk_dialog_run(dialog: *mut GtkWidget) -> c_int;

    pub fn gtk_file_filter_new() -> *mut GtkFileFilter;
    pub fn gtk_file_filter_set_name(filter: *mut GtkFileFilter, name: *const c_char);
    pub fn gtk_file_filter_add_pattern(filter: *mut GtkFileFilter, pattern: *const c_char);
    pub fn gtk_file_chooser_add_filter(chooser: *mut GtkWidget, filter: *mut GtkFileFilter);
    pub fn gtk_file_chooser_get_filename(chooser: *mut GtkWidget) -> *mut c_char;

    pub fn gtk_color_chooser_dialog_new(
        title: *const c_char,
        parent: *mut GtkWidget,
    ) -> *mut GtkWidget;
    pub fn gtk_color_chooser_set_rgba(chooser: *mut GtkWidget, color: *const GdkRGBA);
    pub fn gtk_color_chooser_get_rgba(chooser: *mut GtkWidget, color: *mut GdkRGBA);
    pub fn gtk_color_chooser_set_use_alpha(chooser: *mut GtkWidget, use_alpha: c_int);

    pub fn gtk_font_chooser_dialog_new(
        title: *const c_char,
        parent: *mut GtkWidget,
    ) -> *mut GtkWidget;
    pub fn gtk_font_chooser_set_font_desc(
        chooser: *mut GtkWidget,
        font_desc: *const PangoFontDescription,
    );
    pub fn gtk_font_chooser_get_font_desc(
        chooser: *mut GtkWidget,
    ) -> *mut PangoFontDescription;

    pub fn pango_font_description_new() -> *mut PangoFontDescription;
    pub fn pango_font_description_free(desc: *mut PangoFontDescription);
    pub fn pango_font_description_set_family(
        desc: *mut PangoFontDescription,
        family: *const c_char,
    );
    pub fn pango_font_description_get_family(
        desc: *const PangoFontDescription,
    ) -> *const c_char;
    pub fn pango_font_description_set_size(desc: *mut PangoFontDescription, size: c_int);
    pub fn pango_font_description_get_size(desc: *const PangoFontDescription) -> c_int;
    pub fn pango_font_description_set_weight(desc: *mut PangoFontDescription, weight: c_int);
    pub fn pango_font_description_get_weight(desc: *const PangoFontDescription) -> c_int;
    pub fn pango_font_description_set_style(desc: *mut PangoFontDescription, style: c_int);
    pub fn pango_font_description_get_style(desc: *const PangoFontDescription) -> c_int;
    pub fn pango_cairo_font_map_get_default() -> *mut PangoFontMap;
    pub fn pango_font_map_list_families(
        fontmap: *mut PangoFontMap,
        families: *mut *mut *mut PangoFontFamily,
        n_families: *mut c_int,
    );
    pub fn pango_font_family_get_name(family: *mut PangoFontFamily) -> *const c_char;

    pub fn gtk_spin_button_set_numeric(spin_button: *mut GtkWidget, numeric: c_int);
    pub fn gtk_spin_button_update(spin_button: *mut GtkWidget);
    pub fn gtk_combo_box_text_new_with_entry() -> *mut GtkWidget;

    pub fn rsf_gtk_window_set_min_size_with_chrome(
        window: *mut GtkWidget,
        content: *mut GtkWidget,
        chrome_w: c_int,
        chrome_h: c_int,
        w: c_int,
        h: c_int,
    );
    pub fn rsf_gtk_menu_popup_pointer(menu: *mut GtkWidget);
    pub fn rsf_gtk_status_icon_popup_menu(
        status_icon: *mut GtkStatusIcon,
        menu: *mut GtkWidget,
        button: c_uint,
        activate_time: c_uint,
    );
    pub fn rsf_gtk_message_dialog_new(
        parent: *mut GtkWidget,
        kind: c_int,
        confirm: c_int,
        title: *const c_char,
        msg: *const c_char,
    ) -> *mut GtkWidget;
    pub fn rsf_gtk_message_dialog_run(
        parent: *mut GtkWidget,
        kind: c_int,
        confirm: c_int,
        title: *const c_char,
        msg: *const c_char,
    ) -> c_int;
    pub fn rsf_gtk_file_chooser_dialog_new(
        title: *const c_char,
        parent: *mut GtkWidget,
        action: c_int,
    ) -> *mut GtkWidget;
    pub fn rsf_gtk_dialog_bind_keys(
        dialog: *mut GtkWidget,
        escape_response: c_int,
        enter_response: c_int,
    );
    pub fn rsf_gtk_menu_item_set_accel_display(
        item: *mut GtkWidget,
        key: c_uint,
        mods: c_uint,
    );
}
