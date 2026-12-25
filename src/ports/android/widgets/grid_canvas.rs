//! Compact pixel-coordinate display-list builder for native table/tree
//! surfaces. Frames are decoded and painted locally by `NativeCanvasView`
//! (`setCanvasPx`), so no Canvas primitives cross JNI per draw call.

use crate::canvas::RgbaImage;
use std::collections::HashMap;

const OP_SET_COLOR: i32 = 1;
const OP_SET_FILL: i32 = 2;
const OP_RECT: i32 = 5;
const OP_ELLIPSE: i32 = 6;
const OP_PUSH_CLIP: i32 = 8;
const OP_POP_CLIP: i32 = 9;
const OP_IMAGE: i32 = 10;
const OP_SET_FONT: i32 = 11;
const OP_TEXT_BOX: i32 = 13;
const OP_TRIANGLE: i32 = 14;
const OP_ROUND_RECT_F: i32 = 15;

// Keep in sync with NativeCanvasView.java / self_drawn.rs.
const MAX_COMMANDS: usize = 1_000_000;
const MAX_IMAGES: usize = 256;
const MAX_IMAGE_DIMENSION: u32 = 4096;
const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;
const MAX_STRING_BYTES: usize = 4 * 1024 * 1024;
const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;
const MAX_TOTAL_IMAGE_BYTES: usize = 48 * 1024 * 1024;

enum GridOp<'a> {
    SetColor(i32),
    SetFill(i32),
    Rect(i32, i32, i32, i32),
    Ellipse(i32, i32, i32, i32),
    RoundRectF(f32, f32, f32, f32, f32),
    PushClip(i32, i32, i32, i32),
    PopClip,
    Image(usize, i32, i32, i32, i32),
    SetFont(i32, bool),
    TextBox {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        align: i32,
        wrap: bool,
        text: &'a str,
    },
    Triangle(f32, f32, f32, f32, f32, f32),
}

struct GridImage {
    key: u64,
    image: RgbaImage,
}

pub(in crate::ports::android) struct GridCanvas<'a> {
    ops: Vec<GridOp<'a>>,
    images: Vec<GridImage>,
    image_indexes: HashMap<u64, usize>,
    image_ptr_indexes: HashMap<usize, usize>,
    font_state: (i32, bool),
    color_state: Option<i32>,
    fill_state: Option<i32>,
}

pub(in crate::ports::android) fn image_key(image: &RgbaImage) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |byte: u8| {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for byte in image.width().to_be_bytes() {
        mix(byte);
    }
    for byte in image.height().to_be_bytes() {
        mix(byte);
    }
    for byte in image.rgba() {
        mix(*byte);
    }
    hash
}

impl<'a> GridCanvas<'a> {
    pub(in crate::ports::android) fn new(_width: i32, _height: i32) -> Self {
        Self {
            ops: Vec::new(),
            images: Vec::new(),
            image_indexes: HashMap::new(),
            image_ptr_indexes: HashMap::new(),
            font_state: (-1, false),
            color_state: None,
            fill_state: None,
        }
    }

    pub(in crate::ports::android) fn set_fill(&mut self, color: i32) {
        if self.fill_state != Some(color) {
            self.fill_state = Some(color);
            self.ops.push(GridOp::SetFill(color));
        }
    }

    fn set_color(&mut self, color: i32) {
        if self.color_state != Some(color) {
            self.color_state = Some(color);
            self.ops.push(GridOp::SetColor(color));
        }
    }

    fn set_font(&mut self, size_sp: i32, bold: bool) {
        if self.font_state != (size_sp, bold) {
            self.font_state = (size_sp, bold);
            self.ops.push(GridOp::SetFont(size_sp, bold));
        }
    }

    pub(in crate::ports::android) fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: i32) {
        if w <= 0 || h <= 0 {
            return;
        }
        self.set_fill(color);
        self.ops.push(GridOp::Rect(x, y, w, h));
    }

    pub(in crate::ports::android) fn fill_ellipse(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        color: i32,
    ) {
        if w <= 0 || h <= 0 {
            return;
        }
        self.set_fill(color);
        self.ops.push(GridOp::Ellipse(x, y, w, h));
    }

    pub(in crate::ports::android) fn fill_round_rect_f32(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: i32,
    ) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let radius = radius.max(0.0).min(w.min(h) / 2.0);
        self.set_fill(color);
        self.ops.push(GridOp::RoundRectF(x, y, w, h, radius));
    }

    pub(in crate::ports::android) fn push_clip(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.ops.push(GridOp::PushClip(x, y, w.max(0), h.max(0)));
    }

    pub(in crate::ports::android) fn pop_clip(&mut self) {
        self.ops.push(GridOp::PopClip);
    }

    pub(in crate::ports::android) fn draw_image(
        &mut self,
        image: &RgbaImage,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ) {
        if image.is_empty() || w <= 0 || h <= 0 {
            return;
        }
        let ptr = image as *const RgbaImage as usize;
        let index = if let Some(&index) = self.image_ptr_indexes.get(&ptr) {
            index
        } else {
            let key = image_key(image);
            let index = if let Some(&existing) = self.image_indexes.get(&key) {
                existing
            } else {
                let index = self.images.len();
                self.images.push(GridImage {
                    key,
                    image: image.clone(),
                });
                self.image_indexes.insert(key, index);
                index
            };
            self.image_ptr_indexes.insert(ptr, index);
            index
        };
        self.ops.push(GridOp::Image(index, x, y, w, h));
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::ports::android) fn text_box(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        text: &'a str,
        align: i32,
        wrap: bool,
        color: i32,
        size_sp: i32,
        bold: bool,
    ) {
        if text.is_empty() || w <= 1.0 || h <= 1.0 {
            return;
        }
        self.set_color(color);
        self.set_font(size_sp, bold);
        self.ops.push(GridOp::TextBox {
            x,
            y,
            w,
            h,
            align,
            wrap,
            text,
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::ports::android) fn triangle(
        &mut self,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        x3: f32,
        y3: f32,
        color: i32,
    ) {
        self.set_fill(color);
        self.ops
            .push(GridOp::Triangle(x1, y1, x2, y2, x3, y3));
    }

    /// Encode this frame. `known_images` records image identities already
    /// cached by the target NativeCanvasView; matching images are sent as
    /// compact cache-only references instead of retransmitting RGBA bytes.
    pub(in crate::ports::android) fn encode(
        &self,
        known_images: &HashMap<u64, (i32, i32)>,
    ) -> Result<(Vec<u8>, Vec<(u64, i32, i32)>), String> {
        if self.ops.len() > MAX_COMMANDS {
            return Err(format!(
                "too many canvas commands ({}, max {MAX_COMMANDS})",
                self.ops.len()
            ));
        }
        if self.images.len() > MAX_IMAGES {
            return Err(format!(
                "too many unique images ({}, max {MAX_IMAGES})",
                self.images.len()
            ));
        }
        let mut frame_size = 8usize;
        let mut newly_sent = Vec::new();
        let mut payload_flags = Vec::with_capacity(self.images.len());
        let mut total_image_bytes = 0usize;
        for entry in &self.images {
            let width = entry.image.width();
            let height = entry.image.height();
            if width == 0 || height == 0 {
                return Err("empty canvas image".to_string());
            }
            if width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION {
                return Err(format!("image dimensions too large ({width}x{height})"));
            }
            let expected = (width as usize)
                .checked_mul(height as usize)
                .and_then(|pixels| pixels.checked_mul(4))
                .ok_or_else(|| "image byte size overflow".to_string())?;
            if expected != entry.image.rgba().len() || expected > MAX_IMAGE_BYTES {
                return Err(format!(
                    "image byte size out of range ({expected} bytes, max {MAX_IMAGE_BYTES})"
                ));
            }
            let cached = known_images
                .get(&entry.key)
                .copied()
                .is_some_and(|(w, h)| w == width as i32 && h == height as i32);
            if !cached {
                total_image_bytes = total_image_bytes
                    .checked_add(expected)
                    .ok_or_else(|| "total image byte size overflow".to_string())?;
                if total_image_bytes > MAX_TOTAL_IMAGE_BYTES {
                    return Err(format!(
                        "total image data exceeds budget ({MAX_TOTAL_IMAGE_BYTES} bytes)"
                    ));
                }
                newly_sent.push((entry.key, width as i32, height as i32));
            }
            frame_size = checked_add(frame_size, 16 + if cached { 0 } else { expected }, "image table")?;
            payload_flags.push(!cached);
        }
        for op in &self.ops {
            let size = match op {
                GridOp::SetColor(_) | GridOp::SetFill(_) => 8,
                GridOp::Rect(..) | GridOp::Ellipse(..) => 21,
                GridOp::RoundRectF(..) => 24,
                GridOp::PushClip(..) => 20,
                GridOp::PopClip => 4,
                GridOp::Image(..) => 24,
                GridOp::SetFont(..) => 15 + "sans-serif".len(),
                GridOp::TextBox { text, .. } => {
                    if text.len() > MAX_STRING_BYTES {
                        return Err(format!("text too large ({} bytes)", text.len()));
                    }
                    29 + text.len()
                }
                GridOp::Triangle(..) => 28,
            };
            frame_size = checked_add(frame_size, size, "canvas commands")?;
        }
        let mut out = Vec::with_capacity(frame_size);
        out.extend_from_slice(&(self.ops.len() as i32).to_be_bytes());
        out.extend_from_slice(&(self.images.len() as i32).to_be_bytes());
        for (index, entry) in self.images.iter().enumerate() {
            out.extend_from_slice(&entry.key.to_be_bytes());
            let width = entry.image.width() as i32;
            let payload = payload_flags[index];
            out.extend_from_slice(&(if payload { width } else { -width }).to_be_bytes());
            out.extend_from_slice(&(entry.image.height() as i32).to_be_bytes());
            if payload {
                out.extend_from_slice(entry.image.rgba());
            }
        }
        for op in &self.ops {
            match op {
                GridOp::SetColor(color) => {
                    put_i32(&mut out, OP_SET_COLOR);
                    put_i32(&mut out, *color);
                }
                GridOp::SetFill(color) => {
                    put_i32(&mut out, OP_SET_FILL);
                    put_i32(&mut out, *color);
                }
                GridOp::Rect(x, y, w, h) => {
                    put_i32(&mut out, OP_RECT);
                    put_i32(&mut out, *x);
                    put_i32(&mut out, *y);
                    put_i32(&mut out, *w);
                    put_i32(&mut out, *h);
                    out.push(1);
                }
                GridOp::Ellipse(x, y, w, h) => {
                    put_i32(&mut out, OP_ELLIPSE);
                    put_i32(&mut out, *x);
                    put_i32(&mut out, *y);
                    put_i32(&mut out, *w);
                    put_i32(&mut out, *h);
                    out.push(1);
                }
                GridOp::RoundRectF(x, y, w, h, radius) => {
                    put_i32(&mut out, OP_ROUND_RECT_F);
                    put_f32(&mut out, *x);
                    put_f32(&mut out, *y);
                    put_f32(&mut out, *w);
                    put_f32(&mut out, *h);
                    put_f32(&mut out, *radius);
                }
                GridOp::PushClip(x, y, w, h) => {
                    put_i32(&mut out, OP_PUSH_CLIP);
                    put_i32(&mut out, *x);
                    put_i32(&mut out, *y);
                    put_i32(&mut out, *w);
                    put_i32(&mut out, *h);
                }
                GridOp::PopClip => put_i32(&mut out, OP_POP_CLIP),
                GridOp::Image(index, x, y, w, h) => {
                    put_i32(&mut out, OP_IMAGE);
                    put_i32(&mut out, *index as i32);
                    put_i32(&mut out, *x);
                    put_i32(&mut out, *y);
                    put_i32(&mut out, *w);
                    put_i32(&mut out, *h);
                }
                GridOp::SetFont(size, bold) => {
                    put_i32(&mut out, OP_SET_FONT);
                    put_string(&mut out, "sans-serif");
                    put_i32(&mut out, *size);
                    out.push(if *bold { 1 } else { 0 });
                    out.push(0);
                    out.push(0);
                }
                GridOp::TextBox {
                    x,
                    y,
                    w,
                    h,
                    align,
                    wrap,
                    text,
                } => {
                    put_i32(&mut out, OP_TEXT_BOX);
                    put_f32(&mut out, *x);
                    put_f32(&mut out, *y);
                    put_f32(&mut out, *w);
                    put_f32(&mut out, *h);
                    put_i32(&mut out, *align);
                    out.push(if *wrap { 1 } else { 0 });
                    put_string(&mut out, *text);
                }
                GridOp::Triangle(x1, y1, x2, y2, x3, y3) => {
                    put_i32(&mut out, OP_TRIANGLE);
                    put_f32(&mut out, *x1);
                    put_f32(&mut out, *y1);
                    put_f32(&mut out, *x2);
                    put_f32(&mut out, *y2);
                    put_f32(&mut out, *x3);
                    put_f32(&mut out, *y3);
                }
            }
        }
        if out.len() != frame_size {
            return Err(format!(
                "internal grid frame size mismatch ({} != {frame_size})",
                out.len()
            ));
        }
        Ok((out, newly_sent))
    }
}

fn checked_add(total: usize, amount: usize, what: &str) -> Result<usize, String> {
    let next = total
        .checked_add(amount)
        .ok_or_else(|| "frame byte size overflow".to_string())?;
    if next > MAX_FRAME_BYTES {
        return Err(format!(
            "{what} exceeds max frame size ({MAX_FRAME_BYTES} bytes)"
        ));
    }
    Ok(next)
}

fn put_i32(out: &mut Vec<u8>, value: i32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn put_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn put_string(out: &mut Vec<u8>, text: &str) {
    let bytes = text.as_bytes();
    out.extend_from_slice(&(bytes.len() as i32).to_be_bytes());
    out.extend_from_slice(bytes);
}
