//! Raw C ABI declarations for `haiku_shim.cpp`.

use std::os::raw::c_char;

pub const RSF_EV_NONE: i32 = 0;
pub const RSF_EV_WAKE: i32 = 1;
pub const RSF_EV_CLICKED: i32 = 2;
pub const RSF_EV_KEY_DOWN: i32 = 3;
pub const RSF_EV_MOUSE_DOWN: i32 = 4;
pub const RSF_EV_MOUSE_UP: i32 = 5;
pub const RSF_EV_MOUSE_MOVE: i32 = 6;
pub const RSF_EV_WINDOW_CLOSE: i32 = 7;
pub const RSF_EV_WINDOW_RESIZED: i32 = 8;
pub const RSF_EV_APP_QUIT: i32 = 9;
pub const RSF_EV_TEXT_CHANGED: i32 = 10;
pub const RSF_EV_TOGGLED: i32 = 11;
pub const RSF_EV_SELECTION_CHANGED: i32 = 12;
pub const RSF_EV_VALUE_CHANGED: i32 = 13;
pub const RSF_EV_VALUE_CHANGED_FLOAT: i32 = 14;
pub const RSF_EV_TAB_CHANGED: i32 = 15;
pub const RSF_EV_COMBO_CHANGED: i32 = 16;
pub const RSF_EV_COMMIT: i32 = 17;
pub const RSF_EV_FOCUS: i32 = 18;
pub const RSF_EV_MOUSE_WHEEL: i32 = 19;
pub const RSF_EV_RICH_CHANGED: i32 = 20;
pub const RSF_EV_IME_PREEDIT: i32 = 21;
pub const RSF_EV_IME_COMMIT: i32 = 22;
pub const RSF_EV_ROW_CLICKED: i32 = 23;
pub const RSF_EV_ROW_DOUBLE_CLICKED: i32 = 24;
pub const RSF_EV_HEADER_CLICKED: i32 = 25;
pub const RSF_EV_CONTEXT_REQUEST: i32 = 26;
pub const RSF_EV_SHORTCUT: i32 = 27;
pub const RSF_EV_MENU_ACTION: i32 = 28;
pub const RSF_EV_DIALOG_DONE: i32 = 29;

pub const RSF_MOD_SHIFT: u32 = 1;
pub const RSF_MOD_CTRL: u32 = 2;
pub const RSF_MOD_ALT: u32 = 4;
pub const RSF_MOD_META: u32 = 8;

pub const RSF_KEY_CHAR: i32 = 0;
pub const RSF_KEY_DELETE: i32 = 1;
pub const RSF_KEY_ESCAPE: i32 = 2;
pub const RSF_KEY_ENTER: i32 = 3;
pub const RSF_KEY_TAB: i32 = 4;
pub const RSF_KEY_BACKSPACE: i32 = 5;
pub const RSF_KEY_INSERT: i32 = 6;
pub const RSF_KEY_HOME: i32 = 7;
pub const RSF_KEY_END: i32 = 8;
pub const RSF_KEY_PAGEUP: i32 = 9;
pub const RSF_KEY_PAGEDOWN: i32 = 10;
pub const RSF_KEY_LEFT: i32 = 11;
pub const RSF_KEY_RIGHT: i32 = 12;
pub const RSF_KEY_UP: i32 = 13;
pub const RSF_KEY_DOWN: i32 = 14;
pub const RSF_KEY_F1: i32 = 15;
pub const RSF_KEY_F12: i32 = 26;

pub const RSF_DRAW_CLEAR: i32 = 0;
pub const RSF_DRAW_LINE: i32 = 4;
pub const RSF_DRAW_RECT: i32 = 5;
pub const RSF_DRAW_ELLIPSE: i32 = 6;
pub const RSF_DRAW_ROUND_RECT: i32 = 7;
pub const RSF_DRAW_PUSH_CLIP: i32 = 8;
pub const RSF_DRAW_POP_CLIP: i32 = 9;
pub const RSF_DRAW_SET_FONT: i32 = 10;
pub const RSF_DRAW_TEXT: i32 = 11;
pub const RSF_DRAW_IMAGE: i32 = 12;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HaikuEvent {
    pub kind: i32,
    pub flags: i32,
    pub button: i32,
    pub focused: i32,
    pub node: u64,
    pub window: u64,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub key: i32,
    pub codepoint: u32,
    pub mods: u32,
    pub ival: i64,
    pub dval: f64,
    pub text_len: i32,
    pub text: [u8; 256],
}

impl Default for HaikuEvent {
    fn default() -> Self {
        Self {
            kind: 0,
            flags: 0,
            button: 0,
            focused: 0,
            node: 0,
            window: 0,
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            key: 0,
            codepoint: 0,
            mods: 0,
            ival: 0,
            dval: 0.0,
            text_len: 0,
            text: [0; 256],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct HaikuDrawOp {
    pub kind: i32,
    pub flags: i32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub x1: i32,
    pub y1: i32,
    pub x2: i32,
    pub y2: i32,
    pub radius: i32,
    pub stroke_width: i32,
    pub font_size: i32,
    pub font_bold: i32,
    pub font_italic: i32,
    pub font_underline: i32,
    pub r: i32,
    pub g: i32,
    pub b: i32,
    pub a: i32,
    pub text_off: u32,
    pub text_len: u32,
    pub image_w: i32,
    pub image_h: i32,
    pub data_off: u32,
    pub data_len: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct HaikuShortcut {
    pub valid: i32,
    pub key: i32,
    pub codepoint: i32,
    pub mods: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct HaikuRichRun {
    pub start: i32,
    pub end: i32,
    pub flags: i32,
    pub heading: i32,
    pub href_off: i32,
    pub href_len: i32,
}

extern "C" {
    pub fn rsf_haiku_init();
    pub fn rsf_haiku_create_main_window() -> u64;
    pub fn rsf_haiku_create_dialog_window() -> u64;
    pub fn rsf_haiku_bind_window_node(window: u64, node: u64);
    pub fn rsf_haiku_destroy_window(window: u64);
    pub fn rsf_haiku_show_window(window: u64);
    pub fn rsf_haiku_hide_window(window: u64);
    pub fn rsf_haiku_set_window_title(window: u64, title: *const c_char);
    pub fn rsf_haiku_resize_window(window: u64, width: i32, height: i32);
    pub fn rsf_haiku_set_window_min_size(
        window: u64,
        min_width: i32,
        min_height: i32,
        out_width: *mut i32,
        out_height: *mut i32,
    );
    pub fn rsf_haiku_window_content_size(
        window: u64,
        out_width: *mut i32,
        out_height: *mut i32,
    ) -> i32;

    pub fn rsf_haiku_create_widget(node: u64, window: u64, kind: i32) -> i32;
    pub fn rsf_haiku_destroy_widget(node: u64);
    pub fn rsf_haiku_set_text(node: u64, text: *const c_char);
    pub fn rsf_haiku_set_title(node: u64, title: *const c_char);
    pub fn rsf_haiku_set_href(node: u64, href: *const c_char);
    pub fn rsf_haiku_set_placeholder(node: u64, text: *const c_char);
    pub fn rsf_haiku_set_password(node: u64, password: i32);
    pub fn rsf_haiku_set_sel_range(node: u64, start_byte: i32, end_byte: i32);
    pub fn rsf_haiku_set_enabled(node: u64, enabled: i32);
    pub fn rsf_haiku_set_visible(node: u64, visible: i32);
    pub fn rsf_haiku_set_geometry(
        node: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    );
    pub fn rsf_haiku_set_align(node: u64, align: i32);
    pub fn rsf_haiku_set_colors(
        node: u64,
        has_fg: i32,
        fr: i32,
        fg: i32,
        fb: i32,
        has_bg: i32,
        br: i32,
        bg: i32,
        bb: i32,
    );
    pub fn rsf_haiku_set_flat(node: u64, flat: i32);
    pub fn rsf_haiku_set_down(node: u64, down: i32);
    pub fn rsf_haiku_set_default(node: u64, is_default: i32);
    pub fn rsf_haiku_set_tooltip(node: u64, text: *const c_char);
    pub fn rsf_haiku_set_checked(node: u64, checked: i32);
    pub fn rsf_haiku_set_widget_icon(
        node: u64,
        data: *const u8,
        len: i32,
        size: i32,
    );
    pub fn rsf_haiku_set_leading_icon(node: u64, data: *const u8, len: i32);
    pub fn rsf_haiku_set_image(node: u64, data: *const u8, len: i32);
    pub fn rsf_haiku_set_options(
        node: u64,
        text: *const c_char,
        text_len: i32,
        spans: *const i32,
        count: i32,
    );
    pub fn rsf_haiku_set_tabs(
        node: u64,
        text: *const c_char,
        text_len: i32,
        spans: *const i32,
        count: i32,
    );
    pub fn rsf_haiku_set_selected_index(node: u64, index: i32);
    pub fn rsf_haiku_set_selection(node: u64, rows: *const i32, count: i32);
    pub fn rsf_haiku_set_int_range(node: u64, min: i32, max: i32);
    pub fn rsf_haiku_set_int_value(node: u64, value: i32);
    pub fn rsf_haiku_set_float_range(node: u64, min: f64, max: f64);
    pub fn rsf_haiku_set_float_value(node: u64, value: f64);
    pub fn rsf_haiku_set_decimals(node: u64, decimals: i32);
    pub fn rsf_haiku_set_orientation(node: u64, horizontal: i32);
    pub fn rsf_haiku_set_page_step(node: u64, step: i32);
    pub fn rsf_haiku_set_text_visible(node: u64, visible: i32);
    pub fn rsf_haiku_set_progress(node: u64, value: i32);
    pub fn rsf_haiku_set_rich_html(
        node: u64,
        text: *const c_char,
        text_len: i32,
        runs: *const HaikuRichRun,
        run_count: i32,
        href_buf: *const c_char,
        href_len: i32,
    );
    pub fn rsf_haiku_set_columns(
        node: u64,
        text: *const c_char,
        text_len: i32,
        cells: *const i32,
        cell_count: i32,
        row_lens: *const i32,
        row_count: i32,
        is_rows: i32,
    );
    pub fn rsf_haiku_set_rows(
        node: u64,
        text: *const c_char,
        text_len: i32,
        cells: *const i32,
        cell_count: i32,
        row_lens: *const i32,
        row_count: i32,
    );
    pub fn rsf_haiku_set_table_flags(
        node: u64,
        header: i32,
        show_grid: i32,
        word_wrap: i32,
        no_selection: i32,
        scrollbar: i32,
        row_height: i32,
    );
    pub fn rsf_haiku_set_cell(table: u64, child: u64, row: i32, column: i32);
    pub fn rsf_haiku_register_icon(name: *const c_char, data: *const u8, len: i32);
    pub fn rsf_haiku_get_text(node: u64, out: *mut c_char, cap: i32) -> i32;
    pub fn rsf_haiku_get_rich_html(node: u64, out: *mut c_char, cap: i32) -> i32;
    pub fn rsf_haiku_list_selected(node: u64, out: *mut i32, cap: i32) -> i32;
    pub fn rsf_haiku_get_selection(node: u64, out: *mut i32, cap: i32) -> i32;
    pub fn rsf_haiku_focus_widget(node: u64);
    pub fn rsf_haiku_set_widget_shortcuts(
        node: u64,
        entries: *const i32,
        count: i32,
        actions: *const c_char,
        actions_len: i32,
    );
    pub fn rsf_haiku_set_window_shortcuts(
        window: u64,
        root_node: u64,
        entries: *const i32,
        count: i32,
        actions: *const c_char,
        actions_len: i32,
    );
    pub fn rsf_haiku_menubar_begin(window: u64) -> u64;
    pub fn rsf_haiku_menu_create(window: u64, root: u64, label: *const c_char) -> u64;
    pub fn rsf_haiku_menubar_add_menu(bar: u64, menu: u64);
    pub fn rsf_haiku_menu_add_item(
        menu: u64,
        window: u64,
        root: u64,
        label: *const c_char,
        action: *const c_char,
        checked: i32,
        shortcut: *const HaikuShortcut,
        tooltip: *const c_char,
        icon_data: *const u8,
        icon_len: i32,
    );
    pub fn rsf_haiku_menu_add_separator(menu: u64);
    pub fn rsf_haiku_menu_add_submenu(parent_menu: u64, submenu: u64);
    pub fn rsf_haiku_menubar_end(window: u64, bar: u64);
    pub fn rsf_haiku_toolbar_begin(
        window: u64,
        root: u64,
        label: *const c_char,
        position: *const c_char,
        hidden: i32,
        icon_data: *const u8,
        icon_len: i32,
    ) -> u64;
    pub fn rsf_haiku_toolbar_add_item(
        toolbar: u64,
        window: u64,
        root: u64,
        label: *const c_char,
        action: *const c_char,
        checked: i32,
        shortcut_label: *const c_char,
        shortcut: *const HaikuShortcut,
        tooltip: *const c_char,
        icon_data: *const u8,
        icon_len: i32,
    );
    pub fn rsf_haiku_toolbar_add_separator(toolbar: u64);
    pub fn rsf_haiku_toolbar_end(toolbar: u64);
    pub fn rsf_haiku_tray_begin(
        window: u64,
        root: u64,
        icon_data: *const u8,
        icon_len: i32,
        tooltip: *const c_char,
    ) -> u64;
    pub fn rsf_haiku_tray_add_item(
        tray: u64,
        window: u64,
        root: u64,
        label: *const c_char,
        action: *const c_char,
        checked: i32,
        shortcut: *const HaikuShortcut,
        icon_data: *const u8,
        icon_len: i32,
    );
    pub fn rsf_haiku_tray_add_separator(tray: u64);
    pub fn rsf_haiku_tray_end(tray: u64, visible: i32);
    pub fn rsf_haiku_set_window_icon(window: u64, data: *const u8, len: i32);
    pub fn rsf_haiku_bind_dialog_parent(child: u64, parent: u64);
    pub fn rsf_haiku_clipboard_set_text(text: *const c_char) -> i32;
    pub fn rsf_haiku_clipboard_get_text(out: *mut c_char, cap: i32) -> i32;
    pub fn rsf_haiku_alert_begin(
        parent: u64,
        title: *const c_char,
        text: *const c_char,
        kind: i32,
        confirm: i32,
    ) -> u64;
    pub fn rsf_haiku_file_begin(
        parent: u64,
        title: *const c_char,
        filter: *const c_char,
        mode: i32,
    ) -> u64;
    pub fn rsf_haiku_file_finish(token: u64, out: *mut c_char, cap: i32) -> i32;
    pub fn rsf_haiku_dialog_dispose(token: u64);
    pub fn rsf_haiku_color_begin(parent: u64, r: i32, g: i32, b: i32) -> u64;
    pub fn rsf_haiku_color_finish(
        token: u64,
        r: *mut i32,
        g: *mut i32,
        b: *mut i32,
    ) -> i32;
    pub fn rsf_haiku_font_begin(
        parent: u64,
        family: *const c_char,
        size: i32,
        bold: i32,
        italic: i32,
        underline: i32,
        strikeout: i32,
    ) -> u64;
    pub fn rsf_haiku_font_finish(
        token: u64,
        family: *mut c_char,
        cap: i32,
        size: *mut i32,
        bold: *mut i32,
        italic: *mut i32,
        underline: *mut i32,
        strikeout: *mut i32,
    ) -> i32;
    pub fn rsf_haiku_input_text_begin(
        parent: u64,
        title: *const c_char,
        label: *const c_char,
        initial: *const c_char,
        password: i32,
    ) -> u64;
    pub fn rsf_haiku_input_text_finish(
        token: u64,
        out: *mut c_char,
        cap: i32,
    ) -> i32;
    pub fn rsf_haiku_input_int_begin(
        parent: u64,
        title: *const c_char,
        label: *const c_char,
        initial: i64,
        min: i64,
        max: i64,
        step: i64,
    ) -> u64;
    pub fn rsf_haiku_input_int_finish(token: u64, out: *mut i64) -> i32;
    pub fn rsf_haiku_input_double_begin(
        parent: u64,
        title: *const c_char,
        label: *const c_char,
        initial: f64,
        min: f64,
        max: f64,
        decimals: i32,
    ) -> u64;
    pub fn rsf_haiku_input_double_finish(token: u64, out: *mut f64) -> i32;
    pub fn rsf_haiku_input_item_begin(
        parent: u64,
        title: *const c_char,
        label: *const c_char,
        text: *const c_char,
        text_len: i32,
        spans: *const i32,
        count: i32,
        current: i32,
        editable: i32,
    ) -> u64;
    pub fn rsf_haiku_input_item_finish(token: u64, out_index: *mut i32) -> i32;
    pub fn rsf_haiku_progress_open(
        parent: u64,
        title: *const c_char,
        label: *const c_char,
        min: i64,
        max: i64,
        cancelable: i32,
    ) -> u64;
    pub fn rsf_haiku_progress_set(
        token: u64,
        value: i64,
        label: *const c_char,
    );
    pub fn rsf_haiku_progress_cancelled(token: u64) -> i32;
    pub fn rsf_haiku_progress_close(token: u64) -> i32;
    pub fn rsf_haiku_popup_begin() -> u64;
    pub fn rsf_haiku_popup_menu_create(
        parent_menu: u64,
        label: *const c_char,
    ) -> u64;
    pub fn rsf_haiku_popup_add_item(
        menu: u64,
        label: *const c_char,
        top_index: i32,
        checked: i32,
        shortcut: *const HaikuShortcut,
        tooltip: *const c_char,
        icon_data: *const u8,
        icon_len: i32,
    );
    pub fn rsf_haiku_popup_add_separator(menu: u64);
    pub fn rsf_haiku_popup_add_submenu(parent_menu: u64, submenu: u64);
    pub fn rsf_haiku_popup_show(menu: u64, window: u64) -> u64;
    pub fn rsf_haiku_popup_poll(token: u64, out_index: *mut i32) -> i32;
    pub fn rsf_haiku_popup_take(token: u64, out_index: *mut i32) -> i32;
    pub fn rsf_haiku_popup_dispose(token: u64);
    pub fn rsf_haiku_snapshot_window(
        window: u64,
        path: *const c_char,
    ) -> u64;
    pub fn rsf_haiku_splitter_set_layout(
        node: u64,
        horizontal: i32,
        dividers: *const i32,
        count: i32,
    );
    pub fn rsf_haiku_set_canvas(
        node: u64,
        width: i32,
        height: i32,
        ops: *const HaikuDrawOp,
        op_count: i32,
        text_buf: *const c_char,
        text_len: i32,
        data_buf: *const u8,
        data_len: i32,
    );
    pub fn rsf_haiku_native_hint(
        node: u64,
        what: i32,
        out_width: *mut i32,
        out_height: *mut i32,
    ) -> i32;

    pub fn rsf_haiku_theme_color(role: i32, r: *mut i32, g: *mut i32, b: *mut i32);
    pub fn rsf_haiku_theme_font(
        fixed: i32,
        family: *mut c_char,
        cap: i32,
        size: *mut i32,
        bold: *mut i32,
        italic: *mut i32,
        underline: *mut i32,
    ) -> i32;
    pub fn rsf_haiku_button_pref_size(
        text: *const c_char,
        icon_data: *const u8,
        icon_len: i32,
        icon_size: i32,
        flat: i32,
        out_width: *mut i32,
        out_height: *mut i32,
    );
    pub fn rsf_haiku_measure_text(
        family: *const c_char,
        size: i32,
        bold: i32,
        italic: i32,
        underline: i32,
        text: *const c_char,
        out_width: *mut i32,
        out_height: *mut i32,
    );
    pub fn rsf_haiku_font_metrics(
        family: *const c_char,
        size: i32,
        bold: i32,
        italic: i32,
        underline: i32,
        height: *mut i32,
        ascent: *mut i32,
        descent: *mut i32,
    ) -> i32;

    pub fn rsf_haiku_wait_event(out: *mut HaikuEvent, timeout_ms: i32) -> i32;
    pub fn rsf_haiku_post_wake();
    pub fn rsf_haiku_pump_app_messages();
    pub fn rsf_haiku_clear_events();
    pub fn rsf_haiku_shutdown();
}
