// Raw C ABI between the Haiku Rust backend and the libbe C++ shim.
//
// Every native window/control callback runs on a BWindow/BView thread and only
// enqueues a fixed-size record into a mutex-protected queue; the Rust main
// thread pops records with rsf_haiku_wait_event and dispatches all rsfusion
// state changes and callbacks there.

#ifndef RSFUSION_HAIKU_SHIM_H
#define RSFUSION_HAIKU_SHIM_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum RsfHaikuEventKind {
    RSF_EV_NONE = 0,
    RSF_EV_WAKE = 1,
    RSF_EV_CLICKED = 2,
    RSF_EV_KEY_DOWN = 3,
    RSF_EV_MOUSE_DOWN = 4,
    RSF_EV_MOUSE_UP = 5,
    RSF_EV_MOUSE_MOVE = 6,
    RSF_EV_WINDOW_CLOSE = 7,
    RSF_EV_WINDOW_RESIZED = 8,
    RSF_EV_APP_QUIT = 9,
    RSF_EV_TEXT_CHANGED = 10,
    RSF_EV_TOGGLED = 11,
    RSF_EV_SELECTION_CHANGED = 12,
    RSF_EV_VALUE_CHANGED = 13,
    RSF_EV_VALUE_CHANGED_FLOAT = 14,
    RSF_EV_TAB_CHANGED = 15,
    RSF_EV_COMBO_CHANGED = 16,
    RSF_EV_COMMIT = 17,
    RSF_EV_FOCUS = 18,
    RSF_EV_MOUSE_WHEEL = 19,
    RSF_EV_RICH_CHANGED = 20,
    RSF_EV_IME_PREEDIT = 21,
    RSF_EV_IME_COMMIT = 22,
    RSF_EV_ROW_CLICKED = 23,
    RSF_EV_ROW_DOUBLE_CLICKED = 24,
    RSF_EV_HEADER_CLICKED = 25,
    RSF_EV_CONTEXT_REQUEST = 26,
    RSF_EV_SHORTCUT = 27,
    RSF_EV_MENU_ACTION = 28,
    RSF_EV_DIALOG_DONE = 29
};

enum RsfHaikuWidgetKind {
    RSF_WK_WINDOW = 0,
    RSF_WK_CONTAINER = 1,
    RSF_WK_BUTTON = 2,
    RSF_WK_TEXT = 3,
    RSF_WK_TEXTFIELD = 4,
    RSF_WK_TEXTAREA = 5,
    RSF_WK_TABLE = 6,
    RSF_WK_COMBOBOX = 7,
    RSF_WK_CHECKBOX = 8,
    RSF_WK_PROGRESSBAR = 9,
    RSF_WK_TABBAR = 10,
    RSF_WK_IMAGE = 11,
    RSF_WK_SLIDER = 12,
    RSF_WK_RADIOBUTTON = 13,
    RSF_WK_SPINBOX = 14,
    RSF_WK_HYPERLINK = 15,
    RSF_WK_DATEPICKER = 16,
    RSF_WK_LISTBOX = 17,
    RSF_WK_GROUPBOX = 18,
    RSF_WK_HLINE = 19,
    RSF_WK_VLINE = 20,
    RSF_WK_SPACER = 21,
    RSF_WK_SELFDRAWN = 22,
    RSF_WK_SPLITTER = 23,
    RSF_WK_TREE = 24,
    RSF_WK_RICHTEXTAREA = 25,
    RSF_WK_DOUBLESPINBOX = 26,
    RSF_WK_SCROLLBAR = 27,
    RSF_WK_TIMEPICKER = 28
};

enum RsfHaikuKey {
    RSF_KEY_CHAR = 0,
    RSF_KEY_DELETE = 1,
    RSF_KEY_ESCAPE = 2,
    RSF_KEY_ENTER = 3,
    RSF_KEY_TAB = 4,
    RSF_KEY_BACKSPACE = 5,
    RSF_KEY_INSERT = 6,
    RSF_KEY_HOME = 7,
    RSF_KEY_END = 8,
    RSF_KEY_PAGEUP = 9,
    RSF_KEY_PAGEDOWN = 10,
    RSF_KEY_LEFT = 11,
    RSF_KEY_RIGHT = 12,
    RSF_KEY_UP = 13,
    RSF_KEY_DOWN = 14,
    RSF_KEY_F1 = 15,
    RSF_KEY_F2 = 16,
    RSF_KEY_F3 = 17,
    RSF_KEY_F4 = 18,
    RSF_KEY_F5 = 19,
    RSF_KEY_F6 = 20,
    RSF_KEY_F7 = 21,
    RSF_KEY_F8 = 22,
    RSF_KEY_F9 = 23,
    RSF_KEY_F10 = 24,
    RSF_KEY_F11 = 25,
    RSF_KEY_F12 = 26
};

// Modifier bits in RsfHaikuEvent.mods.
enum {
    RSF_MOD_SHIFT = 1,
    RSF_MOD_CTRL = 2,
    RSF_MOD_ALT = 4,
    RSF_MOD_META = 8
};

typedef struct RsfHaikuShortcut {
    int32_t valid;
    int32_t key;
    int32_t codepoint;
    uint32_t mods;
} RsfHaikuShortcut;

typedef struct RsfHaikuEvent {
    int32_t kind;
    int32_t flags;
    int32_t button;
    int32_t focused;
    uint64_t node;
    uint64_t window;
    int32_t x;
    int32_t y;
    int32_t width;
    int32_t height;
    int32_t key;
    uint32_t codepoint;
    uint32_t mods;
    int64_t ival;
    double dval;
    int32_t text_len;
    uint8_t text[256];
} RsfHaikuEvent;

enum RsfHaikuDrawKind {
    RSF_DRAW_CLEAR = 0,
    RSF_DRAW_SET_COLOR = 1,
    RSF_DRAW_SET_FILL = 2,
    RSF_DRAW_SET_STROKE_WIDTH = 3,
    RSF_DRAW_LINE = 4,
    RSF_DRAW_RECT = 5,
    RSF_DRAW_ELLIPSE = 6,
    RSF_DRAW_ROUND_RECT = 7,
    RSF_DRAW_PUSH_CLIP = 8,
    RSF_DRAW_POP_CLIP = 9,
    RSF_DRAW_SET_FONT = 10,
    RSF_DRAW_TEXT = 11,
    RSF_DRAW_IMAGE = 12
};

typedef struct RsfHaikuDrawOp {
    int32_t kind;
    int32_t flags;
    int32_t x;
    int32_t y;
    int32_t w;
    int32_t h;
    int32_t x1;
    int32_t y1;
    int32_t x2;
    int32_t y2;
    int32_t radius;
    int32_t stroke_width;
    int32_t font_size;
    int32_t font_bold;
    int32_t font_italic;
    int32_t font_underline;
    int32_t r;
    int32_t g;
    int32_t b;
    int32_t a;
    uint32_t text_off;
    uint32_t text_len;
    int32_t image_w;
    int32_t image_h;
    uint32_t data_off;
    uint32_t data_len;
} RsfHaikuDrawOp;

typedef struct RsfHaikuRichRun {
    int32_t start;
    int32_t end;
    int32_t flags; // 1 bold, 2 italic, 4 underline, 8 strike, 16 soft break
    int32_t heading;
    int32_t href_off;
    int32_t href_len;
} RsfHaikuRichRun;

// Application / window lifecycle.
void rsf_haiku_init(void);
uint64_t rsf_haiku_create_main_window(void);
uint64_t rsf_haiku_create_dialog_window(void);
void rsf_haiku_bind_window_node(uint64_t window, uint64_t node);
void rsf_haiku_destroy_window(uint64_t window);
void rsf_haiku_show_window(uint64_t window);
void rsf_haiku_hide_window(uint64_t window);
void rsf_haiku_set_window_title(uint64_t window, const char* title);
void rsf_haiku_resize_window(uint64_t window, int32_t width, int32_t height);
void rsf_haiku_set_window_min_size(uint64_t window, int32_t min_width,
    int32_t min_height, int32_t* out_width, int32_t* out_height);
int32_t rsf_haiku_window_content_size(uint64_t window, int32_t* out_width,
    int32_t* out_height);

// Widgets.
int32_t rsf_haiku_create_widget(uint64_t node, uint64_t window, int32_t kind);
void rsf_haiku_destroy_widget(uint64_t node);
void rsf_haiku_set_text(uint64_t node, const char* text);
void rsf_haiku_set_title(uint64_t node, const char* title);
void rsf_haiku_set_href(uint64_t node, const char* href);
void rsf_haiku_set_placeholder(uint64_t node, const char* text);
void rsf_haiku_set_password(uint64_t node, int32_t password);
void rsf_haiku_set_sel_range(uint64_t node, int32_t start_byte,
    int32_t end_byte);
void rsf_haiku_set_enabled(uint64_t node, int32_t enabled);
void rsf_haiku_set_visible(uint64_t node, int32_t visible);
void rsf_haiku_set_geometry(uint64_t node, int32_t x, int32_t y, int32_t width,
    int32_t height);
void rsf_haiku_set_align(uint64_t node, int32_t align);
void rsf_haiku_set_colors(uint64_t node, int32_t has_fg, int32_t fr, int32_t fg,
    int32_t fb, int32_t has_bg, int32_t br, int32_t bg, int32_t bb);
void rsf_haiku_set_flat(uint64_t node, int32_t flat);
void rsf_haiku_set_down(uint64_t node, int32_t down);
void rsf_haiku_set_default(uint64_t node, int32_t is_default);
void rsf_haiku_set_tooltip(uint64_t node, const char* text);
void rsf_haiku_set_checked(uint64_t node, int32_t checked);
void rsf_haiku_set_widget_icon(uint64_t node, const uint8_t* data, int32_t len,
    int32_t size);
void rsf_haiku_set_leading_icon(uint64_t node, const uint8_t* data,
    int32_t len);
void rsf_haiku_set_image(uint64_t node, const uint8_t* data, int32_t len);
void rsf_haiku_set_options(uint64_t node, const char* text, int32_t text_len,
    const int32_t* spans, int32_t count);
void rsf_haiku_set_tabs(uint64_t node, const char* text, int32_t text_len,
    const int32_t* spans, int32_t count);
void rsf_haiku_set_selected_index(uint64_t node, int32_t index);
void rsf_haiku_set_selection(uint64_t node, const int32_t* rows, int32_t count);
void rsf_haiku_set_int_range(uint64_t node, int32_t min, int32_t max);
void rsf_haiku_set_int_value(uint64_t node, int32_t value);
void rsf_haiku_set_float_range(uint64_t node, double min, double max);
void rsf_haiku_set_float_value(uint64_t node, double value);
void rsf_haiku_set_decimals(uint64_t node, int32_t decimals);
void rsf_haiku_set_orientation(uint64_t node, int32_t horizontal);
void rsf_haiku_set_page_step(uint64_t node, int32_t step);
void rsf_haiku_set_text_visible(uint64_t node, int32_t visible);
void rsf_haiku_set_progress(uint64_t node, int32_t value);
void rsf_haiku_set_rich_html(uint64_t node, const char* text,
    int32_t text_len, const RsfHaikuRichRun* runs, int32_t run_count,
    const char* href_buf, int32_t href_len);
void rsf_haiku_set_columns(uint64_t node, const char* text, int32_t text_len,
    const int32_t* cells, int32_t cell_count, const int32_t* row_lens,
    int32_t row_count, int32_t is_rows);
void rsf_haiku_set_rows(uint64_t node, const char* text, int32_t text_len,
    const int32_t* cells, int32_t cell_count, const int32_t* row_lens,
    int32_t row_count);
void rsf_haiku_set_table_flags(uint64_t node, int32_t header,
    int32_t show_grid, int32_t word_wrap, int32_t no_selection,
    int32_t scrollbar, int32_t row_height);
void rsf_haiku_set_cell(uint64_t table, uint64_t child, int32_t row,
    int32_t column);
void rsf_haiku_register_icon(const char* name, const uint8_t* data,
    int32_t len);
int32_t rsf_haiku_get_text(uint64_t node, char* out, int32_t cap);
int32_t rsf_haiku_get_rich_html(uint64_t node, char* out, int32_t cap);
int32_t rsf_haiku_list_selected(uint64_t node, int32_t* out, int32_t cap);
int32_t rsf_haiku_get_selection(uint64_t node, int32_t* out, int32_t cap);
void rsf_haiku_focus_widget(uint64_t node);

// Shortcuts (entries are 5 int32: key code, codepoint, mods, action off, len)
void rsf_haiku_set_widget_shortcuts(uint64_t node, const int32_t* entries,
    int32_t count, const char* actions, int32_t actions_len);
void rsf_haiku_set_window_shortcuts(uint64_t window, uint64_t root_node,
    const int32_t* entries, int32_t count, const char* actions,
    int32_t actions_len);

// Window chrome: menu bar, toolbars, tray fallback.
uint64_t rsf_haiku_menubar_begin(uint64_t window);
uint64_t rsf_haiku_menu_create(uint64_t window, uint64_t root,
    const char* label);
void rsf_haiku_menubar_add_menu(uint64_t bar, uint64_t menu);
void rsf_haiku_menu_add_item(uint64_t menu, uint64_t window, uint64_t root,
    const char* label, const char* action, int32_t checked,
    const RsfHaikuShortcut* shortcut, const char* tooltip,
    const uint8_t* icon_data, int32_t icon_len);
void rsf_haiku_menu_add_separator(uint64_t menu);
void rsf_haiku_menu_add_submenu(uint64_t parent_menu, uint64_t submenu);
void rsf_haiku_menubar_end(uint64_t window, uint64_t bar);

uint64_t rsf_haiku_toolbar_begin(uint64_t window, uint64_t root,
    const char* label, const char* position, int32_t hidden,
    const uint8_t* icon_data, int32_t icon_len);
void rsf_haiku_toolbar_add_item(uint64_t toolbar, uint64_t window, uint64_t root,
    const char* label, const char* action, int32_t checked,
    const char* shortcut_label, const RsfHaikuShortcut* shortcut,
    const char* tooltip, const uint8_t* icon_data, int32_t icon_len);
void rsf_haiku_toolbar_add_separator(uint64_t toolbar);
void rsf_haiku_toolbar_end(uint64_t toolbar);

uint64_t rsf_haiku_tray_begin(uint64_t window, uint64_t root,
    const uint8_t* icon_data, int32_t icon_len, const char* tooltip);
void rsf_haiku_tray_add_item(uint64_t tray, uint64_t window, uint64_t root,
    const char* label, const char* action, int32_t checked,
    const RsfHaikuShortcut* shortcut, const uint8_t* icon_data,
    int32_t icon_len);
void rsf_haiku_tray_add_separator(uint64_t tray);
void rsf_haiku_tray_end(uint64_t tray, int32_t visible);

// Window icon (decoded embedded PNG) and system clipboard.
void rsf_haiku_set_window_icon(uint64_t window, const uint8_t* data,
    int32_t len);
void rsf_haiku_bind_dialog_parent(uint64_t child, uint64_t parent);
int32_t rsf_haiku_clipboard_set_text(const char* text);
int32_t rsf_haiku_clipboard_get_text(char* out, int32_t cap);

// Standard services / native dialogs.
uint64_t rsf_haiku_alert_begin(uint64_t parent, const char* title,
    const char* text, int32_t kind, int32_t confirm);
uint64_t rsf_haiku_file_begin(uint64_t parent, const char* title,
    const char* filter, int32_t mode);
int32_t rsf_haiku_file_finish(uint64_t token, char* out, int32_t cap);
void rsf_haiku_dialog_dispose(uint64_t token);

uint64_t rsf_haiku_color_begin(uint64_t parent, int32_t r, int32_t g,
    int32_t b);
int32_t rsf_haiku_color_finish(uint64_t token, int32_t* r, int32_t* g,
    int32_t* b);
uint64_t rsf_haiku_font_begin(uint64_t parent, const char* family,
    int32_t size, int32_t bold, int32_t italic, int32_t underline,
    int32_t strikeout);
int32_t rsf_haiku_font_finish(uint64_t token, char* family, int32_t cap,
    int32_t* size, int32_t* bold, int32_t* italic, int32_t* underline,
    int32_t* strikeout);
uint64_t rsf_haiku_input_text_begin(uint64_t parent, const char* title,
    const char* label, const char* initial, int32_t password);
int32_t rsf_haiku_input_text_finish(uint64_t token, char* out, int32_t cap);
uint64_t rsf_haiku_input_int_begin(uint64_t parent, const char* title,
    const char* label, int64_t initial, int64_t min, int64_t max,
    int64_t step);
int32_t rsf_haiku_input_int_finish(uint64_t token, int64_t* out);
uint64_t rsf_haiku_input_double_begin(uint64_t parent, const char* title,
    const char* label, double initial, double min, double max,
    int32_t decimals);
int32_t rsf_haiku_input_double_finish(uint64_t token, double* out);
uint64_t rsf_haiku_input_item_begin(uint64_t parent, const char* title,
    const char* label, const char* text, int32_t text_len,
    const int32_t* spans, int32_t count, int32_t current, int32_t editable);
int32_t rsf_haiku_input_item_finish(uint64_t token, int32_t* out_index);

uint64_t rsf_haiku_progress_open(uint64_t parent, const char* title,
    const char* label, int64_t min, int64_t max, int32_t cancelable);
void rsf_haiku_progress_set(uint64_t token, int64_t value, const char* label);
int32_t rsf_haiku_progress_cancelled(uint64_t token);
int32_t rsf_haiku_progress_close(uint64_t token);

// Context / tray popup menu builder and blocking track state.
uint64_t rsf_haiku_popup_begin(void);
uint64_t rsf_haiku_popup_menu_create(uint64_t parent_menu, const char* label);
void rsf_haiku_popup_add_item(uint64_t menu, const char* label,
    int32_t top_index, int32_t checked, const RsfHaikuShortcut* shortcut,
    const char* tooltip, const uint8_t* icon_data, int32_t icon_len);
void rsf_haiku_popup_add_separator(uint64_t menu);
void rsf_haiku_popup_add_submenu(uint64_t parent_menu, uint64_t submenu);
uint64_t rsf_haiku_popup_show(uint64_t menu, uint64_t window);
int32_t rsf_haiku_popup_poll(uint64_t token, int32_t* out_index);
int32_t rsf_haiku_popup_take(uint64_t token, int32_t* out_index);
void rsf_haiku_popup_dispose(uint64_t token);

uint64_t rsf_haiku_snapshot_window(uint64_t window, const char* path);
void rsf_haiku_splitter_set_layout(uint64_t node, int32_t horizontal,
    const int32_t* dividers, int32_t count);
void rsf_haiku_set_canvas(uint64_t node, int32_t width, int32_t height,
    const RsfHaikuDrawOp* ops, int32_t op_count, const char* text_buf,
    int32_t text_len, const uint8_t* data_buf, int32_t data_len);
int32_t rsf_haiku_native_hint(uint64_t node, int32_t what, int32_t* out_width,
    int32_t* out_height);

// Theme / fonts / button metrics.
void rsf_haiku_theme_color(int32_t role, int32_t* r, int32_t* g, int32_t* b);
int32_t rsf_haiku_theme_font(int32_t fixed, char* family, int32_t cap,
    int32_t* size, int32_t* bold, int32_t* italic, int32_t* underline);
void rsf_haiku_button_pref_size(const char* text, const uint8_t* icon_data,
    int32_t icon_len, int32_t icon_size, int32_t flat, int32_t* out_width,
    int32_t* out_height);
void rsf_haiku_measure_text(const char* family, int32_t size, int32_t bold,
    int32_t italic, int32_t underline, const char* text, int32_t* out_width,
    int32_t* out_height);
int32_t rsf_haiku_font_metrics(const char* family, int32_t size, int32_t bold,
    int32_t italic, int32_t underline, int32_t* height, int32_t* ascent,
    int32_t* descent);

// Main-thread event pump.
int32_t rsf_haiku_wait_event(RsfHaikuEvent* out, int32_t timeout_ms);
void rsf_haiku_post_wake(void);
void rsf_haiku_pump_app_messages(void);
void rsf_haiku_clear_events(void);
void rsf_haiku_shutdown(void);

#ifdef __cplusplus
}
#endif

#endif // RSFUSION_HAIKU_SHIM_H
