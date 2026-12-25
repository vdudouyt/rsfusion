//! Per-widget Rust-side state for the native Android framework views. All
//! fields are driven from Rust; Java only executes the generic framework calls
//! and listener trampolines.

use jni::objects::GlobalRef;

#[derive(Clone, Default)]
pub(in crate::ports::android) struct State {
    pub callback_ids: Vec<u64>,
    pub last_text: String,
    pub sel_mode: i32,
    pub sel_start: i32,
    pub sel_end: i32,
    pub sel_set: bool,
    pub password: bool,
    pub options: Vec<String>,
    pub combo_selection: i32,
    pub combo_desired_text: String,
    pub combo_adapter: Option<GlobalRef>,
    pub combo_spinner: Option<GlobalRef>,
    pub list_adapter: Option<GlobalRef>,
    pub list_view: Option<GlobalRef>,
    pub list_selection: Vec<usize>,
    pub slider_min: i64,
    pub slider_max: i64,
    pub slider_value: i64,
    pub seek_bar: Option<GlobalRef>,
    pub progress_min: i64,
    pub progress_max: i64,
    pub progress_value: f64,
    pub progress_text_visible: bool,
    pub progress_bar: Option<GlobalRef>,
    pub progress_label: Option<GlobalRef>,
    pub spin_min: i64,
    pub spin_max: i64,
    pub spin_value: i64,
    pub spin_field: Option<GlobalRef>,
    pub spin_plus: Option<GlobalRef>,
    pub spin_minus: Option<GlobalRef>,
    pub spin_field_default_bg: Option<GlobalRef>,
    pub spin_field_default_text_color: i32,
    pub spin_button_default_text_color: i32,
    pub dspin_min: f64,
    pub dspin_max: f64,
    pub dspin_value: f64,
    pub dspin_decimals: i32,
    pub dspin_field: Option<GlobalRef>,
    pub dspin_plus: Option<GlobalRef>,
    pub dspin_minus: Option<GlobalRef>,
    pub dspin_field_default_bg: Option<GlobalRef>,
    pub dspin_field_default_text_color: i32,
    pub dspin_button_default_text_color: i32,
    pub date_year: i32,
    pub date_month: i32,
    pub date_day: i32,
    pub time_hour: i32,
    pub time_minute: i32,
    pub time_second: i32,
    pub image_view: Option<GlobalRef>,
    pub image_fallback: Option<GlobalRef>,
    pub image_source: String,
    pub image_bytes: Vec<u8>,
    pub icon_bytes: Vec<u8>,
    pub icon_size_dp: i32,
    pub flat: bool,
    pub picker_button: Option<GlobalRef>,
    pub picker_dialog: Option<GlobalRef>,
    pub picker_button_default_bg: Option<GlobalRef>,
    pub picker_button_default_text_color: i32,
    pub line_view: Option<GlobalRef>,
    pub default_background: Option<GlobalRef>,
    pub default_text_color: i32,
    pub checked: bool,
    pub rich_loaded: bool,
}

impl State {
    pub fn new(default_text_color: i32) -> Self {
        Self {
            combo_selection: -1, slider_max: 99, progress_max: 100, spin_max: 99, dspin_max: 99.99, dspin_decimals: 2,
            default_text_color, ..Self::default()
        }
    }
}
