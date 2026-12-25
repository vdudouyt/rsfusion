//! Native `<SelfDrawn>` backed by `NativeCanvasView.java`.
//!
//! Canvas commands are encoded as a compact big-endian byte stream and handed
//! to Java, which decodes them once per update and paints with Android Canvas.
//! Coordinates and font sizes stay in dp/sp on the wire and are scaled on the
//! Java side. Images are deduplicated into a per-frame identity table so one
//! decoded bitmap can be reused by multiple draw commands and cached across
//! frames by the native view.
//!
//! Stream limits are mirrored in `NativeCanvasView.java`; both sides reject an
//! oversized or malformed frame as a whole instead of partially dropping
//! legitimate draw operations.

use super::super::support;
use crate::canvas::{DrawCommand, RgbaImage};
use crate::types::{Color, PropKind, PropValue, QueryKind};
use std::collections::HashMap;

const OP_CLEAR: i32 = 0;
const OP_SET_COLOR: i32 = 1;
const OP_SET_FILL: i32 = 2;
const OP_SET_STROKE_WIDTH: i32 = 3;
const OP_LINE: i32 = 4;
const OP_RECT: i32 = 5;
const OP_ELLIPSE: i32 = 6;
const OP_ROUND_RECT: i32 = 7;
const OP_PUSH_CLIP: i32 = 8;
const OP_POP_CLIP: i32 = 9;
const OP_IMAGE: i32 = 10;
const OP_SET_FONT: i32 = 11;
const OP_TEXT: i32 = 12;

// Keep in sync with NativeCanvasView.java.
const MAX_COMMANDS: usize = 1_000_000;
const MAX_IMAGES: usize = 256;
const MAX_IMAGE_DIMENSION: u32 = 4096;
const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;
const MAX_STRING_BYTES: usize = 4 * 1024 * 1024;
const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;
const MAX_TOTAL_IMAGE_BYTES: usize = 48 * 1024 * 1024;

fn i32_bytes(out: &mut Vec<u8>, value: i32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn color_argb(color: Color) -> i32 {
    match support::color_rgb(color) {
        Some((r, g, b)) => (0xFF00_0000u32 | ((r as u32) << 16) | ((g as u32) << 8) | b as u32)
            as i32,
        None => 0,
    }
}

fn write_str(out: &mut Vec<u8>, text: &str) -> Result<(), String> {
    let bytes = text.as_bytes();
    if bytes.len() > MAX_STRING_BYTES || bytes.len() > i32::MAX as usize {
        return Err(format!("string too large ({} bytes)", bytes.len()));
    }
    i32_bytes(out, bytes.len() as i32);
    out.extend_from_slice(bytes);
    Ok(())
}

/// Stable content key for an image. Using content rather than an allocation
/// pointer avoids stale Java bitmap hits if the Rust allocator reuses an Arc
/// address after a canvas image is dropped.
fn image_key(image: &RgbaImage) -> u64 {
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

fn validate_image(image: &RgbaImage) -> Result<(), String> {
    let width = image.width();
    let height = image.height();
    if width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION {
        return Err(format!("image dimensions too large ({width}x{height})"));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| "image byte size overflow".to_string())?;
    if expected != image.rgba().len() || expected > MAX_IMAGE_BYTES {
        return Err(format!(
            "image byte size out of range ({expected} bytes, max {MAX_IMAGE_BYTES})"
        ));
    }
    Ok(())
}

fn checked_frame_add(total: &mut usize, amount: usize, what: &str) -> Result<(), String> {
    *total = total
        .checked_add(amount)
        .ok_or_else(|| "frame byte size overflow".to_string())?;
    if *total > MAX_FRAME_BYTES {
        return Err(format!(
            "{what} exceeds max frame size ({MAX_FRAME_BYTES} bytes)"
        ));
    }
    Ok(())
}

fn encode(commands: &[DrawCommand]) -> Result<Vec<u8>, String> {
    if commands.len() > MAX_COMMANDS {
        return Err(format!(
            "too many canvas commands ({}, max {MAX_COMMANDS})",
            commands.len()
        ));
    }

    // Pre-scan every command to validate budgets and compute the exact byte
    // size before allocating the output buffer. Repeated image allocations
    // reuse their pointer-indexed and content-indexed table entry so their
    // hash/validation runs once per encode pass.
    let mut frame_size = 8usize; // command count + image table count
    let mut total_image_bytes = 0usize;
    let mut images: Vec<(&RgbaImage, u64)> = Vec::new();
    let mut image_indexes: HashMap<u64, usize> = HashMap::new();
    let mut image_by_ptr: HashMap<usize, usize> = HashMap::new();
    let mut image_refs: Vec<usize> = vec![usize::MAX; commands.len()];

    for (command_index, command) in commands.iter().enumerate() {
        let command_size = match command {
            DrawCommand::Clear(_)
            | DrawCommand::SetColor(_)
            | DrawCommand::SetFill(_)
            | DrawCommand::SetStrokeWidth(_) => 8,
            DrawCommand::Line { .. } => 20,
            DrawCommand::Rect { .. } | DrawCommand::Ellipse { .. } => 21,
            DrawCommand::RoundRect { .. } => 25,
            DrawCommand::PushClip { .. } => 20,
            DrawCommand::PopClip => 4,
            DrawCommand::Image { image, .. } => {
                let pointer = image.cache_key();
                let existing = image_by_ptr.get(&pointer).copied();
                let index = if let Some(index) = existing {
                    index
                } else {
                    validate_image(image)?;
                    let key = image_key(image);
                    let index = if let Some(&index) = image_indexes.get(&key) {
                        index
                    } else {
                        if images.len() >= MAX_IMAGES {
                            return Err(format!("too many unique images (max {MAX_IMAGES})"));
                        }
                        total_image_bytes = total_image_bytes
                            .checked_add(image.rgba().len())
                            .ok_or_else(|| "total image byte size overflow".to_string())?;
                        if total_image_bytes > MAX_TOTAL_IMAGE_BYTES {
                            return Err(format!(
                                "total image data exceeds budget ({MAX_TOTAL_IMAGE_BYTES} bytes)"
                            ));
                        }
                        let index = images.len();
                        image_indexes.insert(key, index);
                        images.push((image, key));
                        checked_frame_add(
                            &mut frame_size,
                            16 + image.rgba().len(),
                            "image table",
                        )?;
                        index
                    };
                    image_by_ptr.insert(pointer, index);
                    index
                };
                image_refs[command_index] = index;
                24
            }
            DrawCommand::SetFont(font) => {
                if font.family.len() > MAX_STRING_BYTES {
                    return Err(format!(
                        "font family too large ({} bytes)",
                        font.family.len()
                    ));
                }
                15 + font.family.len()
            }
            DrawCommand::Text { text, .. } => {
                if text.len() > MAX_STRING_BYTES {
                    return Err(format!("text too large ({} bytes)", text.len()));
                }
                16 + text.len()
            }
        };
        checked_frame_add(&mut frame_size, command_size, "canvas commands")?;
    }

    let mut out = Vec::with_capacity(frame_size);
    i32_bytes(&mut out, commands.len() as i32);
    i32_bytes(&mut out, images.len() as i32);
    for (image, key) in &images {
        out.extend_from_slice(&key.to_be_bytes());
        i32_bytes(&mut out, image.width() as i32);
        i32_bytes(&mut out, image.height() as i32);
        out.extend_from_slice(image.rgba());
    }

    for (command_index, command) in commands.iter().enumerate() {
        match command {
            DrawCommand::Clear(color) => {
                i32_bytes(&mut out, OP_CLEAR);
                i32_bytes(&mut out, color_argb(*color));
            }
            DrawCommand::SetColor(color) => {
                i32_bytes(&mut out, OP_SET_COLOR);
                i32_bytes(&mut out, color_argb(*color));
            }
            DrawCommand::SetFill(color) => {
                i32_bytes(&mut out, OP_SET_FILL);
                i32_bytes(&mut out, color_argb(*color));
            }
            DrawCommand::SetStrokeWidth(width) => {
                i32_bytes(&mut out, OP_SET_STROKE_WIDTH);
                i32_bytes(&mut out, *width);
            }
            DrawCommand::Line { x1, y1, x2, y2 } => {
                i32_bytes(&mut out, OP_LINE);
                i32_bytes(&mut out, *x1);
                i32_bytes(&mut out, *y1);
                i32_bytes(&mut out, *x2);
                i32_bytes(&mut out, *y2);
            }
            DrawCommand::Rect { x, y, w, h, fill } => {
                i32_bytes(&mut out, OP_RECT);
                i32_bytes(&mut out, *x);
                i32_bytes(&mut out, *y);
                i32_bytes(&mut out, *w);
                i32_bytes(&mut out, *h);
                out.push(if *fill { 1 } else { 0 });
            }
            DrawCommand::Ellipse { x, y, w, h, fill } => {
                i32_bytes(&mut out, OP_ELLIPSE);
                i32_bytes(&mut out, *x);
                i32_bytes(&mut out, *y);
                i32_bytes(&mut out, *w);
                i32_bytes(&mut out, *h);
                out.push(if *fill { 1 } else { 0 });
            }
            DrawCommand::RoundRect {
                x,
                y,
                w,
                h,
                radius,
                fill,
            } => {
                i32_bytes(&mut out, OP_ROUND_RECT);
                i32_bytes(&mut out, *x);
                i32_bytes(&mut out, *y);
                i32_bytes(&mut out, *w);
                i32_bytes(&mut out, *h);
                i32_bytes(&mut out, *radius);
                out.push(if *fill { 1 } else { 0 });
            }
            DrawCommand::PushClip { x, y, w, h } => {
                i32_bytes(&mut out, OP_PUSH_CLIP);
                i32_bytes(&mut out, *x);
                i32_bytes(&mut out, *y);
                i32_bytes(&mut out, *w);
                i32_bytes(&mut out, *h);
            }
            DrawCommand::PopClip => {
                i32_bytes(&mut out, OP_POP_CLIP);
            }
            DrawCommand::Image { x, y, w, h, .. } => {
                let index = image_refs[command_index];
                i32_bytes(&mut out, OP_IMAGE);
                i32_bytes(&mut out, index as i32);
                i32_bytes(&mut out, *x);
                i32_bytes(&mut out, *y);
                i32_bytes(&mut out, *w);
                i32_bytes(&mut out, *h);
            }
            DrawCommand::SetFont(font) => {
                i32_bytes(&mut out, OP_SET_FONT);
                write_str(&mut out, &font.family)?;
                i32_bytes(&mut out, font.size);
                out.push(if font.bold { 1 } else { 0 });
                out.push(if font.italic { 1 } else { 0 });
                out.push(if font.underline { 1 } else { 0 });
            }
            DrawCommand::Text { x, y, text } => {
                i32_bytes(&mut out, OP_TEXT);
                i32_bytes(&mut out, *x);
                i32_bytes(&mut out, *y);
                write_str(&mut out, text)?;
            }
        }
    }
    if out.len() != frame_size {
        return Err(format!(
            "internal frame size mismatch ({} != {frame_size})",
            out.len()
        ));
    }
    Ok(out)
}

pub(super) fn encode_commands(commands: &[DrawCommand]) -> Result<Vec<u8>, String> {
    encode(commands)
}

pub(super) fn create(
    backend: &mut super::super::AndroidBackend,
    _id: crate::tree::EltId,
    handle: u64,
    parent_handle: Option<u64>,
) -> bool {
    let window_handle = backend
        .host
        .as_ref()
        .and_then(|_| {
            backend
                .window_stack
                .last()
                .and_then(|window| backend.id_to_handle.get(window).copied())
        })
        .unwrap_or(0);
    super::create_canvas_view(
        backend,
        handle,
        parent_handle,
        window_handle,
        "Self-drawn canvas",
        true,
        true,
        false,
    )
}

pub(super) fn destroy(
    backend: &mut super::super::AndroidBackend,
    _id: crate::tree::EltId,
) {
    let handle = backend.id_to_handle.get(&_id).copied().unwrap_or(0);
    if handle != 0 {
        super::destroy_canvas_view(backend, handle);
    }
}

pub(super) fn apply(
    backend: &mut super::super::AndroidBackend,
    _id: crate::tree::EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Canvas, PropValue::Canvas(width, height, commands)) => {
            match encode(commands) {
                Ok(data) => {
                    if let Some(host) = backend.host() {
                        if let Err(err) = host.set_canvas(handle, *width, *height, data) {
                            support::log_error(&format!("self drawn setCanvas failed: {err}"));
                        }
                    }
                }
                Err(err) => {
                    // Leave the previously displayed canvas in place rather
                    // than sending a partially truncated draw list.
                    support::log_error(&format!("self drawn canvas rejected: {err}"));
                }
            }
            true
        }
        _ => false,
    }
}

pub(super) fn query(_what: QueryKind) -> Option<(i32, i32)> {
    // Natural size comes from `SelfDrawn::size` in the core; shrink floors use
    // the shared fallback hints, mirroring the iOS port.
    None
}
