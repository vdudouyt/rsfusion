//! Shared native table/tree grid state, markup parsing, colors and display-list
//! painting. The native view is a clipping FrameLayout containing a generic
//! `NativeCanvasView` surface (grid background/rows/header) and native cell
//! widget hosts above it.

use super::super::android_api as api;
use super::super::bridge::HostRuntime;
use super::super::jni_support::*;
use super::super::support;
use super::super::theme::AndroidTheme;
use super::super::AndroidBackend;
use super::grid_canvas::GridCanvas;
use crate::canvas::RgbaImage;
use jni::objects::{JObject, JValue};
use std::collections::HashMap;
use std::sync::atomic::Ordering;

pub(super) const HEADER_HEIGHT_DP: f32 = 34.0;
pub(super) const CELL_FONT_SP: i32 = 15;
pub(super) const ALIGN_LEFT: i32 = 0;
pub(super) const ALIGN_CENTER: i32 = 1;
pub(super) const ALIGN_RIGHT: i32 = 2;
pub(super) const MAX_GRID_COLUMNS: usize = 1024;

pub(super) const CANVAS_HANDLE_BIT: u64 = 1 << 63;

#[derive(Clone, Debug, Default)]
pub(in crate::ports::android) struct CellMarkup {
    pub icon: Option<String>,
    pub fg: Option<i32>,
    pub bg: Option<i32>,
    pub bold: bool,
    pub align: Option<i32>,
    pub progress: Option<i32>,
    pub disabled: bool,
    pub rowheight: Option<i32>,
    pub text: String,
}

fn parse_hex_color(value: &str) -> Option<i32> {
    let mut hex = value.trim();
    if let Some(rest) = hex.strip_prefix('#') {
        hex = rest;
    } else {
        return None;
    }
    if hex.len() == 8 {
        hex = &hex[2..];
    }
    if hex.len() != 6 {
        return None;
    }
    u32::from_str_radix(hex, 16)
        .ok()
        .map(|rgb| (0xFF00_0000u32 | rgb) as i32)
}

pub(super) fn parse_align(value: Option<&str>) -> i32 {
    match value.unwrap_or("").trim() {
        "right" => ALIGN_RIGHT,
        "center" => ALIGN_CENTER,
        _ => ALIGN_LEFT,
    }
}

impl CellMarkup {
    pub(super) fn parse(raw: &str) -> Self {
        let mut markup = CellMarkup::default();
        let Some(rest) = raw.strip_prefix('\u{1}') else {
            markup.text = raw.to_string();
            return markup;
        };
        let Some(end) = rest.find('\u{2}') else {
            markup.text = raw.to_string();
            return markup;
        };
        markup.text = rest[end + 1..].to_string();
        let prefix = &rest[..end];
        for pair in prefix.split(';') {
            let Some((key, value)) = pair.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let value = value.trim();
            match key {
                "icon" => markup.icon = Some(value.to_string()),
                "fg" => markup.fg = parse_hex_color(value),
                "bg" => markup.bg = parse_hex_color(value),
                "bold" => markup.bold = value == "1" || value == "true",
                "align" => markup.align = Some(value.to_string()).map(|_| parse_align(Some(value))),
                "progress" => {
                    if let Ok(v) = value.parse::<i32>() {
                        markup.progress = Some(v.clamp(0, 1000));
                    }
                }
                "disabled" => markup.disabled = value == "1" || value == "true",
                "rowheight" => {
                    if let Ok(h) = value.parse::<i32>() {
                        if h > 0 {
                            markup.rowheight = Some(h);
                        }
                    }
                }
                _ => {}
            }
        }
        markup
    }
}

pub(super) fn blend_color(background: i32, foreground: i32, t: f32) -> i32 {
    let t = t.clamp(0.0, 1.0);
    let red = |c: i32| ((c as u32 >> 16) & 0xff) as f32;
    let green = |c: i32| ((c as u32 >> 8) & 0xff) as f32;
    let blue = |c: i32| (c as u32 & 0xff) as f32;
    let r = (red(background) * (1.0 - t) + red(foreground) * t).round() as i32;
    let g = (green(background) * (1.0 - t) + green(foreground) * t).round() as i32;
    let b = (blue(background) * (1.0 - t) + blue(foreground) * t).round() as i32;
    let clamp = |v: i32| v.clamp(0, 255) as u32;
    (0xFF00_0000u32 | (clamp(r) << 16) | (clamp(g) << 8) | clamp(b)) as i32
}

pub(super) fn decode_icon_png(bytes: &[u8]) -> Option<RgbaImage> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(
        png::Transformations::EXPAND
            | png::Transformations::ALPHA
            | png::Transformations::STRIP_16,
    );
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.width == 0 || info.height == 0 || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    let pixels = info.width as usize * info.height as usize;
    let data = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => {
            if data.len() != pixels * 4 {
                return None;
            }
            data.to_vec()
        }
        png::ColorType::Rgb => {
            if data.len() != pixels * 3 {
                return None;
            }
            let mut out = Vec::with_capacity(pixels * 4);
            for px in data.chunks_exact(3) {
                out.extend_from_slice(&[px[0], px[1], px[2], 0xff]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            if data.len() != pixels * 2 {
                return None;
            }
            let mut out = Vec::with_capacity(pixels * 4);
            for px in data.chunks_exact(2) {
                out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            if data.len() != pixels {
                return None;
            }
            let mut out = Vec::with_capacity(pixels * 4);
            for &g in data {
                out.extend_from_slice(&[g, g, g, 0xff]);
            }
            out
        }
        png::ColorType::Indexed => return None,
    };
    RgbaImage::from_rgba(info.width, info.height, rgba)
}

pub(super) fn dp(density: f32, value: f32) -> i32 {
    (value * density).round() as i32
}

pub(in crate::ports::android) struct GridBase {
    pub width: i32,
    pub height: i32,
    pub scroll_x: i32,
    pub scroll_y: i32,
    pub content_width: i32,
    pub content_height: i32,
    pub max_scroll_x: i32,
    pub max_scroll_y: i32,
    pub show_scroll_bars: bool,
    pub text_color_override: Option<i32>,
    pub bg_override: Option<i32>,
    pub handle: u64,
    pub canvas_handle: u64,
    pub icons: HashMap<String, RgbaImage>,
    pub sent_images: HashMap<u64, (i32, i32)>,
    pub intercept_scrollable: Option<bool>,
    pub enabled: bool,
}

impl GridBase {
    pub(super) fn new(
        handle: u64,
        canvas_handle: u64,
    ) -> Self {
        Self {
            width: 0,
            height: 0,
            scroll_x: 0,
            scroll_y: 0,
            content_width: 0,
            content_height: 0,
            max_scroll_x: 0,
            max_scroll_y: 0,
            show_scroll_bars: true,
            text_color_override: None,
            bg_override: None,
            handle,
            canvas_handle,
            icons: HashMap::new(),
            sent_images: HashMap::new(),
            intercept_scrollable: None,
            enabled: true,
        }
    }

    pub(super) fn grid_background(&self, theme: &AndroidTheme) -> i32 {
        self.bg_override.unwrap_or(theme.background)
    }

    pub(super) fn has_grid_background_override(&self) -> bool {
        self.bg_override.is_some()
    }

    pub(super) fn grid_text_color(&self, theme: &AndroidTheme) -> i32 {
        let base = self.text_color_override.unwrap_or(theme.foreground);
        if self.enabled {
            base
        } else {
            blend_color(self.grid_background(theme), base, 0.45)
        }
    }

    pub(super) fn set_grid_text_color(&mut self, color: i32, inherit: bool) {
        self.text_color_override = if inherit { None } else { Some(color) };
    }

    pub(super) fn set_grid_background_color(&mut self, color: i32, inherit: bool) {
        self.bg_override = if inherit { None } else { Some(color) };
    }

    pub(super) fn header_background_color(&self, theme: &AndroidTheme) -> i32 {
        if let Some(color) = self.bg_override {
            color
        } else {
            blend_color(self.grid_background(theme), theme.border, 0.35)
        }
    }

    pub(super) fn selection_color(&self, theme: &AndroidTheme) -> i32 {
        blend_color(
            self.grid_background(theme),
            theme.accent,
            if theme.dark { 0.30 } else { 0.18 },
        )
    }

    pub(super) fn alternating_row_color(&self, theme: &AndroidTheme) -> i32 {
        blend_color(
            self.grid_background(theme),
            self.grid_text_color(theme),
            if theme.dark { 0.055 } else { 0.035 },
        )
    }

    pub(super) fn grid_line_color(&self, theme: &AndroidTheme) -> i32 {
        blend_color(self.grid_background(theme), theme.border, 0.65)
    }

    pub(super) fn set_grid_content_size(&mut self, width: i32, height: i32) {
        self.content_width = width.max(0).max(self.width);
        self.content_height = height.max(0).max(self.height);
        self.max_scroll_x = (self.content_width - self.width).max(0);
        self.max_scroll_y = (self.content_height - self.height).max(0);
        self.scroll_x = self.scroll_x.clamp(0, self.max_scroll_x);
        self.scroll_y = self.scroll_y.clamp(0, self.max_scroll_y);
    }

    pub(super) fn set_scroll_offsets(&mut self, x: i64, y: i64) -> bool {
        let nx = x.clamp(0, self.max_scroll_x as i64) as i32;
        let ny = y.clamp(0, self.max_scroll_y as i64) as i32;
        if nx == self.scroll_x && ny == self.scroll_y {
            return false;
        }
        self.scroll_x = nx;
        self.scroll_y = ny;
        true
    }


    pub(super) fn draw_scrollbars(
        &self,
        canvas: &mut GridCanvas<'_>,
        theme: &AndroidTheme,
        density: f32,
    ) {
        if !self.show_scroll_bars || !self.enabled {
            return;
        }
        let view_width = self.width as f32;
        let view_height = self.height as f32;
        let track_color = blend_color(self.grid_background(theme), theme.border, 0.5);
        let thumb_color = blend_color(
            self.grid_background(theme),
            theme.muted_foreground,
            0.65,
        );
        if self.max_scroll_y > 0 && self.content_height > 0 {
            let inset = dp(density, 2.0) as f32;
            let thickness = 2.0f32.max(dp(density, 3.0) as f32);
            let x = (view_width - thickness - inset).max(0.0);
            let track_top = inset;
            let track_h = (view_height - inset * 2.0).max(0.0);
            canvas.fill_round_rect_f32(x, track_top, thickness, track_h, thickness / 2.0, track_color);
            let thumb_h = (dp(density, 24.0) as f32)
                .max(track_h * (view_height / self.content_height as f32).min(1.0));
            let travel = (track_h - thumb_h).max(0.0);
            let fraction = if self.max_scroll_y > 0 {
                self.scroll_y as f32 / self.max_scroll_y as f32
            } else {
                0.0
            };
            let top = track_top + travel * fraction.clamp(0.0, 1.0);
            canvas.fill_round_rect_f32(x, top, thickness, thumb_h, thickness / 2.0, thumb_color);
        }
        if self.max_scroll_x > 0 && self.content_width > 0 {
            let inset = dp(density, 2.0) as f32;
            let thickness = 2.0f32.max(dp(density, 3.0) as f32);
            let y = (view_height - thickness - inset).max(0.0);
            let track_left = inset;
            let track_w = (view_width - inset * 2.0).max(0.0);
            canvas.fill_round_rect_f32(track_left, y, track_w, thickness, thickness / 2.0, track_color);
            let thumb_w = (dp(density, 24.0) as f32)
                .max(track_w * (view_width / self.content_width as f32).min(1.0));
            let travel = (track_w - thumb_w).max(0.0);
            let fraction = if self.max_scroll_x > 0 {
                self.scroll_x as f32 / self.max_scroll_x as f32
            } else {
                0.0
            };
            let left = track_left + travel * fraction.clamp(0.0, 1.0);
            canvas.fill_round_rect_f32(left, y, thumb_w, thickness, thickness / 2.0, thumb_color);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_cell_markup<'a>(
        &self,
        canvas: &mut GridCanvas<'a>,
        theme: &AndroidTheme,
        density: f32,
        left: f32,
        top: f32,
        width: f32,
        height: f32,
        markup: &'a CellMarkup,
        default_align: i32,
        wrap: bool,
        indent_px: f32,
        default_fg: i32,
        clear_text: bool,
    ) {
        let safe_width = width.max(1.0);
        let safe_height = height.max(1.0);
        canvas.push_clip(
            left.floor() as i32,
            top.floor() as i32,
            safe_width.ceil() as i32,
            safe_height.ceil() as i32,
        );

        if let Some(bg) = markup.bg {
            canvas.fill_rect(
                left.floor() as i32,
                top.floor() as i32,
                safe_width.ceil() as i32,
                safe_height.ceil() as i32,
                bg,
            );
        }

        if let Some(progress) = markup.progress {
            let bar_height = (dp(density, 6.0) as f32)
                .max((dp(density, 20.0) as f32).min(safe_height - dp(density, 6.0) as f32));
            let x = left + indent_px + dp(density, 4.0) as f32;
            let bar_width = (left + safe_width - x - dp(density, 4.0) as f32).max(1.0);
            let y = top + ((safe_height - bar_height) / 2.0).max(0.0);
            let radius = bar_height / 2.0;
            let track = blend_color(self.grid_background(theme), theme.border, 0.65);
            canvas.fill_round_rect_f32(x, y, bar_width, bar_height, radius, track);
            let fraction = (progress as f32 / 1000.0).clamp(0.0, 1.0);
            if fraction > 0.0 {
                let accent = if markup.disabled {
                    blend_color(theme.accent, self.grid_background(theme), 0.55)
                } else {
                    blend_color(theme.accent, theme.background, 0.08)
                };
                let fill_width = (bar_width * fraction).max(1.0);
                canvas.fill_round_rect_f32(x, y, fill_width, bar_height, radius, accent);
                if fraction < 0.08 {
                    canvas.fill_ellipse(
                        x.round() as i32,
                        y.round() as i32,
                        (radius * 2.0).round() as i32,
                        (radius * 2.0).round() as i32,
                        accent,
                    );
                }
            }
            canvas.pop_clip();
            return;
        }

        let mut icon_total = 0.0f32;
        if let Some(icon) = &markup.icon {
            if let Some(bitmap) = self.icons.get(icon) {
                if !bitmap.is_empty() {
                    let desired_w = (bitmap.width() as f32 * density).max(1.0);
                    let desired_h = (bitmap.height() as f32 * density).max(1.0);
                    let max_height = (safe_height - dp(density, 8.0) as f32).max(1.0);
                    let scale = (max_height / desired_h).clamp(0.1, 1.0);
                    let icon_w = (desired_w * scale).max(1.0);
                    let icon_h = (desired_h * scale).max(1.0);
                    let icon_x = left + indent_px + dp(density, 4.0) as f32;
                    let icon_y = top + ((safe_height - icon_h) / 2.0).max(0.0);
                    canvas.draw_image(
                        bitmap,
                        icon_x.round() as i32,
                        icon_y.round() as i32,
                        icon_w.round() as i32,
                        icon_h.round() as i32,
                    );
                    icon_total = icon_w + dp(density, 4.0) as f32;
                }
            }
        }

        if clear_text || markup.text.is_empty() {
            canvas.pop_clip();
            return;
        }

        let color = markup.fg.unwrap_or(default_fg);
        let text_left = left
            + indent_px
            + if icon_total > 0.0 {
                icon_total + dp(density, 4.0) as f32
            } else {
                dp(density, 4.0) as f32
            };
        let text_right = left + safe_width - dp(density, 4.0) as f32;
        let text_width = (text_right - text_left).ceil().max(1.0);
        let align = markup.align.unwrap_or(default_align);
        canvas.text_box(
            text_left,
            top,
            text_width,
            safe_height,
            &markup.text,
            align,
            wrap,
            color,
            CELL_FONT_SP,
            markup.bold,
        );
        canvas.pop_clip();
    }
}

pub(super) const A11Y_FLAG_SELECTED: i32 = 1;
pub(super) const A11Y_FLAG_ENABLED: i32 = 2;
pub(super) const A11Y_FLAG_CLICKABLE: i32 = 4;
pub(super) const A11Y_FLAG_EXPANDABLE: i32 = 8;
pub(super) const A11Y_FLAG_EXPANDED: i32 = 16;
pub(super) const A11Y_FLAG_SCROLLABLE: i32 = 32;
pub(super) const A11Y_FLAG_SCROLL_FORWARD: i32 = 64;
pub(super) const A11Y_FLAG_SCROLL_BACKWARD: i32 = 128;

pub(super) const A11Y_ACTION_CLICK: i32 = 16;
pub(super) const A11Y_ACTION_SCROLL_FORWARD: i32 = 4096;
pub(super) const A11Y_ACTION_SCROLL_BACKWARD: i32 = 8192;
pub(super) const A11Y_ACTION_EXPAND: i32 = 262_144;
pub(super) const A11Y_ACTION_COLLAPSE: i32 = 524_288;

impl GridBase {
    pub(super) fn accessibility_host_flags(&self) -> i32 {
        let mut flags = if self.enabled { A11Y_FLAG_ENABLED } else { 0 };
        if self.max_scroll_x > 0 || self.max_scroll_y > 0 {
            flags |= A11Y_FLAG_SCROLLABLE;
        }
        if self.scroll_y < self.max_scroll_y || self.scroll_x < self.max_scroll_x {
            flags |= A11Y_FLAG_SCROLL_FORWARD;
        }
        if self.scroll_y > 0 || self.scroll_x > 0 {
            flags |= A11Y_FLAG_SCROLL_BACKWARD;
        }
        flags
    }
}

/// Push generic virtual accessibility node metadata to the Android shell.
/// Node tuple: (virtual_id, description, left, top, right, bottom, flags).
pub(super) fn update_accessibility(
    host: &HostRuntime,
    grid_handle: u64,
    base: &GridBase,
    nodes: &[(i32, String, i32, i32, i32, i32, i32)],
) {
    if grid_handle == 0 || !host.accessibility_active.load(Ordering::Relaxed) {
        return;
    }
    let host_flags = base.accessibility_host_flags();
    let width = base.width.max(0);
    let height = base.height.max(0);
    let nodes = nodes.to_vec();
    let Some(root_view) = host.view_ref(grid_handle) else {
        return;
    };
    let _ = host.post_ui(move |env, host| {
        let mut ids = Vec::with_capacity(nodes.len() + 1);
        let mut labels = Vec::with_capacity(nodes.len() + 1);
        let mut bounds = Vec::with_capacity((nodes.len() + 1) * 4);
        let mut flags = Vec::with_capacity(nodes.len() + 1);
        ids.push(-1);
        labels.push(String::new());
        bounds.extend_from_slice(&[0, 0, width, height]);
        flags.push(host_flags);
        for (id, label, l, t, r, b, f) in nodes {
            ids.push(id);
            labels.push(label.clone());
            bounds.extend_from_slice(&[l, t, r, b]);
            flags.push(f);
        }
        let ids_arr = int_array(env, &ids)?;
        let labels_arr = string_array(env, &labels)?;
        let bounds_arr = int_array(env, &bounds)?;
        let flags_arr = int_array(env, &flags)?;
        let result = call_method(
            env,
            host.ui.as_obj(),
            "dev/rsfusion/android/host/AndroidHost",
            "setVirtualAccessibilityNodes",
            "(Landroid/view/View;J[I[Ljava/lang/String;[I[I)V",
            &[
                JValue::Object(root_view.as_obj()),
                JValue::Long(grid_handle as i64),
                JValue::Object(&ids_arr),
                JValue::Object(&labels_arr),
                JValue::Object(&bounds_arr),
                JValue::Object(&flags_arr),
            ],
        )?;
        ret_void(result)
    });
}

/// Remove virtual accessibility metadata from a grid host when accessibility is disabled.
pub(super) fn clear_accessibility(host: &HostRuntime, grid_handle: u64) {
    if grid_handle == 0 {
        return;
    }
    let Some(root_view) = host.view_ref(grid_handle) else {
        return;
    };
    let _ = host.post_ui(move |env, host| {
        let result = call_method(
            env,
            host.ui.as_obj(),
            "dev/rsfusion/android/host/AndroidHost",
            "clearVirtualAccessibilityNodes",
            "(Landroid/view/View;)V",
            &[JValue::Object(root_view.as_obj())],
        )?;
        ret_void(result)
    });
}

pub(super) fn sync_sent_images_with_icons(base: &mut GridBase) {
    let keys: std::collections::HashSet<u64> = base
        .icons
        .values()
        .map(super::grid_canvas::image_key)
        .collect();
    base.sent_images.retain(|key, _| keys.contains(key));
}

pub(super) fn create_grid_base(
    backend: &mut AndroidBackend,
    handle: u64,
    parent_handle: Option<u64>,
    window_handle: u64,
    description: &str,
) -> Option<GridBase> {
    let host = backend.host.clone()?;
    let theme = host.android_theme.clone();
    let density = host.density;
    let description = description.to_string();
    let canvas_handle = handle | CANVAS_HANDLE_BIT;
    let result = host.call_ui(move |env, host| {
        let root = new_object(
            env,
            "dev/rsfusion/android/host/AndroidHost$InterceptingFrameLayout",
            "(Landroid/content/Context;)V",
            &[JValue::Object(host.activity.as_obj())],
        )?;
        api::call_void(env, &root, "android/view/ViewGroup", "setClipChildren", "(Z)V", &[JValue::Bool(1)])?;
        api::call_void(env, &root, "android/view/ViewGroup", "setClipToPadding", "(Z)V", &[JValue::Bool(1)])?;
        api::call_void(env, &root, "android/view/View", "setFocusable", "(Z)V", &[JValue::Bool(1)])?;
        api::call_void(env, &root, "android/view/View", "setFocusableInTouchMode", "(Z)V", &[JValue::Bool(1)])?;
        api::call_void(env, &root, "android/view/View", "setClickable", "(Z)V", &[JValue::Bool(1)])?;
        api::set_content_description(env, &root, &description)?;
        api::call_void(
            env,
            &root,
            "android/view/View",
            "setImportantForAccessibility",
            "(I)V",
            &[JValue::Int(1)],
        )?;
        let touch = api::listener_touch(env, host, handle)?;
        let set_touch = call_method(
            env,
            &root,
            "dev/rsfusion/android/host/AndroidHost$InterceptingFrameLayout",
            "setForwardTouchListener",
            "(Landroid/view/View$OnTouchListener;)V",
            &[JValue::Object(&touch)],
        )?;
        ret_void(set_touch)?;
        let scroll = api::listener_scroll(env, host, handle)?;
        api::call_void(
            env,
            &root,
            "android/view/View",
            "setOnGenericMotionListener",
            "(Landroid/view/View$OnGenericMotionListener;)V",
            &[JValue::Object(&scroll)],
        )?;
        let focus = api::listener_focus(env, host, handle)?;
        api::call_void(
            env,
            &root,
            "android/view/View",
            "setOnFocusChangeListener",
            "(Landroid/view/View$OnFocusChangeListener;)V",
            &[JValue::Object(&focus)],
        )?;

        let desc_value = jstring(env, &description)?;
        let desc_obj: JObject = desc_value.into();
        let canvas = new_object(
            env,
            "dev/rsfusion/android/host/NativeCanvasView",
            "(Landroid/content/Context;Ldev/rsfusion/android/host/AndroidHost;JLjava/lang/String;ZZ)V",
            &[
                JValue::Object(host.activity.as_obj()),
                JValue::Object(host.ui.as_obj()),
                JValue::Long(canvas_handle as i64),
                JValue::Object(&desc_obj),
                JValue::Bool(0),
                JValue::Bool(0),
            ],
        )?;
        let configure = call_method(
            env,
            &canvas,
            "dev/rsfusion/android/host/NativeCanvasView",
            "configure",
            "(FFFII)V",
            &[
                JValue::Float(density),
                JValue::Float(theme.scaled_density),
                JValue::Float(theme.font_size_sp),
                JValue::Int(theme.background),
                JValue::Int(theme.foreground),
            ],
        )?;
        ret_void(configure)?;
        ret_void(call_method(
            env,
            &canvas,
            "dev/rsfusion/android/host/NativeCanvasView",
            "setTouchable",
            "(Z)V",
            &[JValue::Bool(0)],
        )?)?;
        api::call_void(env, &canvas, "android/view/View", "setEnabled", "(Z)V", &[JValue::Bool(0)])?;
        api::call_void(
            env,
            &canvas,
            "android/view/View",
            "setImportantForAccessibility",
            "(I)V",
            &[JValue::Int(2)],
        )?;
        let canvas_params = new_object(
            env,
            "android/widget/FrameLayout$LayoutParams",
            "(II)V",
            &[JValue::Int(-1), JValue::Int(-1)],
        )?;
        api::add_view(env, &root, &canvas, Some(&canvas_params))?;
        let top_left = api::gravity(env, "TOP") | api::gravity(env, "LEFT");
        let root_params = new_object(
            env,
            "android/widget/FrameLayout$LayoutParams",
            "(III)V",
            &[JValue::Int(0), JValue::Int(0), JValue::Int(top_left)],
        )?;
        let target = if window_handle != 0 {
            host.view_ref(window_handle)
                .unwrap_or_else(|| host.content.clone())
        } else {
            host.content.clone()
        };
        api::add_view(env, &target, &root, Some(&root_params))?;
        let root_global = global_ref(env, &root)?;
        let canvas_global = global_ref(env, &canvas)?;
        Ok((root_global, canvas_global))
    });
    let Ok((root_view, canvas_view)) = result else {
        support::log_error(&format!("grid view creation failed for handle {handle}"));
        return None;
    };
    host.ui_state
        .views
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            handle,
            super::super::runtime::ViewEntry {
                view: root_view.clone(),
                parent: parent_handle,
                window: window_handle,
            },
        );
    host.ui_state
        .views
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            canvas_handle,
            super::super::runtime::ViewEntry {
                view: canvas_view.clone(),
                parent: Some(handle),
                window: window_handle,
            },
        );
    Some(GridBase::new(handle, canvas_handle))
}

pub(super) fn sync_intercept_scrollable(host: &HostRuntime, base: &mut GridBase) {
    let scrollable = base.max_scroll_x > 0 || base.max_scroll_y > 0;
    if base.intercept_scrollable == Some(scrollable) {
        return;
    }
    base.intercept_scrollable = Some(scrollable);
    let Some(root) = host.view_ref(base.handle) else {
        return;
    };
    let _ = host.post_ui(move |env, _host| {
        let value = call_method(
            env,
            &root,
            "dev/rsfusion/android/host/AndroidHost$InterceptingFrameLayout",
            "setGridDragScroll",
            "(Z)V",
            &[JValue::Bool(bool_arg(scrollable))],
        )?;
        ret_void(value)
    });
}

pub(super) fn destroy_grid_base(host: &HostRuntime, base: &GridBase) {
    if let Some(view) = host.view_ref(base.canvas_handle) {
        let _ = host.post_ui(move |env, _host| {
            let _ = call_method(
                env,
                &view,
                "dev/rsfusion/android/host/NativeCanvasView",
                "destroy",
                "()V",
                &[],
            );
            Ok(())
        });
    }
    host.ui_state
        .views
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&base.canvas_handle);
}

pub(super) fn apply_grid_geometry(
    host: &HostRuntime,
    base: &mut GridBase,
    handle: u64,
    rect: crate::types::Rect,
    density: f32,
) {
    let (x, y, width, height) = support::rect_to_px(rect, density);
    if let Err(err) = host.set_geometry_px(handle, x, y, width, height) {
        support::log_error(&format!("setGeometryPx(handle {handle}) failed: {err}"));
    }
    base.width = width.max(0);
    base.height = height.max(0);
}

