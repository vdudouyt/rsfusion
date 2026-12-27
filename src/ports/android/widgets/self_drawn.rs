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

use super::super::support::{self, guard_if, if_err, when};
use super::grid_canvas::{
    checked_add, image_key, put_i32, put_ints, validate_image_size, MAX_COMMANDS,
    MAX_IMAGES, MAX_STRING_BYTES, MAX_TOTAL_IMAGE_BYTES, OP_ELLIPSE, OP_IMAGE, OP_POP_CLIP, OP_PUSH_CLIP,
    OP_RECT, OP_SET_COLOR, OP_SET_FILL, OP_SET_FONT, OP_SET_STROKE_WIDTH,
};
use crate::canvas::{DrawCommand, RgbaImage};
use crate::types::{Color, PropKind, PropValue, QueryKind};
use std::collections::HashMap;

const OP_CLEAR: i32 = 0;
const OP_LINE: i32 = 4;
const OP_ROUND_RECT: i32 = 7;
const OP_TEXT: i32 = 12;

// Keep in sync with NativeCanvasView.java.

fn color_argb(color: Color) -> i32 {
    match support::color_rgb(color) {
        Some((r, g, b)) => (0xFF00_0000u32 | ((r as u32) << 16) | ((g as u32) << 8) | b as u32) as i32, None => 0,
    }
}

fn write_str(out: &mut Vec<u8>, text: &str) -> Result<(), String> {
    let bytes = text.as_bytes();
    guard_if!(bytes.len() > MAX_STRING_BYTES || bytes.len() > i32::MAX as usize, Err(format!("string too large ({} bytes)", bytes.len())));
    put_i32(out, bytes.len() as i32);
    out.extend_from_slice(bytes);
    Ok(())
}

pub(super) fn encode_commands(commands: &[DrawCommand]) -> Result<Vec<u8>, String> {
    guard_if!(commands.len() > MAX_COMMANDS, Err(format!("too many canvas commands ({}, max {MAX_COMMANDS})", commands.len())));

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
            DrawCommand::Clear(_)| DrawCommand::SetColor(_)| DrawCommand::SetFill(_)
            | DrawCommand::SetStrokeWidth(_) => 8, DrawCommand::Line { .. } => 20,
            DrawCommand::Rect { .. } | DrawCommand::Ellipse { .. } => 21, DrawCommand::RoundRect { .. } => 25,
            DrawCommand::PushClip { .. } => 20, DrawCommand::PopClip => 4, DrawCommand::Image { image, .. } => {
                let pointer = image.cache_key();
                let existing = image_by_ptr.get(&pointer).copied();
                let index = if let Some(index) = existing {
                    index
                } else {
                    validate_image_size(image.width(), image.height(), image.rgba().len())?;
                    let key = image_key(image);
                    let index = if let Some(&index) = image_indexes.get(&key) {
                        index
                    } else {
                        guard_if!(images.len() >= MAX_IMAGES, Err(format!("too many unique images (max {MAX_IMAGES})")));
                        total_image_bytes = total_image_bytes.checked_add(image.rgba().len())
                            .ok_or_else(|| "total image byte size overflow".to_string())?;
                        guard_if!(total_image_bytes > MAX_TOTAL_IMAGE_BYTES, Err(format!("total image data exceeds budget ({MAX_TOTAL_IMAGE_BYTES} bytes)")));
                        let index = images.len();
                        image_indexes.insert(key, index);
                        images.push((image, key));
                        frame_size = checked_add(frame_size, 16 + image.rgba().len(), "image table")?;
                        index
                    };
                    image_by_ptr.insert(pointer, index);
                    index
                };
                image_refs[command_index] = index;
                24
            }
            DrawCommand::SetFont(font) => {
                guard_if!(font.family.len() > MAX_STRING_BYTES, Err(format!("font family too large ({} bytes)", font.family.len())));
                15 + font.family.len()
            }
            DrawCommand::Text { text, .. } => {
                guard_if!(text.len() > MAX_STRING_BYTES, Err(format!("text too large ({} bytes)", text.len())));
                16 + text.len()
            }
        };
        frame_size = checked_add(frame_size, command_size, "canvas commands")?;
    }

    let mut out = Vec::with_capacity(frame_size);
    put_i32(&mut out, commands.len() as i32);
    put_i32(&mut out, images.len() as i32);
    for (image, key) in &images {
        out.extend_from_slice(&key.to_be_bytes());
        put_i32(&mut out, image.width() as i32);
        put_i32(&mut out, image.height() as i32);
        out.extend_from_slice(image.rgba());
    }

    for (command_index, command) in commands.iter().enumerate() {
        match command {
            DrawCommand::Clear(color) => put_ints(&mut out, &[OP_CLEAR, color_argb(*color)]),
            DrawCommand::SetColor(color) => put_ints(&mut out, &[OP_SET_COLOR, color_argb(*color)]),
            DrawCommand::SetFill(color) => put_ints(&mut out, &[OP_SET_FILL, color_argb(*color)]),
            DrawCommand::SetStrokeWidth(width) => put_ints(&mut out, &[OP_SET_STROKE_WIDTH, *width]),
            DrawCommand::Line { x1, y1, x2, y2 } => {
                put_ints(&mut out, &[OP_LINE, *x1, *y1, *x2, *y2]);
            }
            DrawCommand::Rect { x, y, w, h, fill } => {
                put_ints(&mut out, &[OP_RECT, *x, *y, *w, *h]);
                out.push((*fill) as u8);
            }
            DrawCommand::Ellipse { x, y, w, h, fill } => {
                put_ints(&mut out, &[OP_ELLIPSE, *x, *y, *w, *h]);
                out.push((*fill) as u8);
            }
            DrawCommand::RoundRect { x, y, w, h, radius, fill } => {
                put_ints(&mut out, &[OP_ROUND_RECT, *x, *y, *w, *h, *radius]);
                out.push((*fill) as u8);
            }
            DrawCommand::PushClip { x, y, w, h } => {
                put_ints(&mut out, &[OP_PUSH_CLIP, *x, *y, *w, *h]);
            }
            DrawCommand::PopClip => put_ints(&mut out, &[OP_POP_CLIP]), DrawCommand::Image { x, y, w, h, .. } => {
                let index = image_refs[command_index];
                put_ints(&mut out, &[OP_IMAGE, index as i32, *x, *y, *w, *h]);
            }
            DrawCommand::SetFont(font) => {
                put_ints(&mut out, &[OP_SET_FONT]);
                write_str(&mut out, &font.family)?;
                put_ints(&mut out, &[font.size]);
                out.extend_from_slice(&[font.bold as u8, font.italic as u8, font.underline as u8]);
            }
            DrawCommand::Text { x, y, text } => {
                put_ints(&mut out, &[OP_TEXT, *x, *y]);
                write_str(&mut out, text)?;
            }
        }
    }
    guard_if!(out.len() != frame_size, Err(format!("internal frame size mismatch ({} != {frame_size})", out.len())));
    Ok(out)
}

pub(super) fn create(backend: &mut super::super::AndroidBackend, _id: crate::tree::EltId, handle: u64,
    parent_handle: Option<u64>) -> bool {
    let window_handle = backend.host.as_ref().and_then(|_| {
            backend.window_stack.last().and_then(|window| backend.id_to_handle.get(window).copied())
        }).unwrap_or(0);
    super::create_canvas_view(backend, handle, parent_handle, window_handle, "Self-drawn canvas", true, true, false)
}

pub(super) fn destroy(backend: &mut super::super::AndroidBackend, _id: crate::tree::EltId) {
    let handle = backend.id_to_handle.get(&_id).copied().unwrap_or(0);
    when!(handle != 0, super::destroy_canvas_view(backend, handle););
}

pub(super) fn apply(backend: &mut super::super::AndroidBackend, _id: crate::tree::EltId, handle: u64, prop: PropKind,
    value: &PropValue) -> bool {
    match (prop, value) {
        (PropKind::Canvas, PropValue::Canvas(width, height, commands)) => {
            match encode_commands(commands) {
                Ok(data) => {
                    if let Some(host) = backend.host() {
                        if_err!(err = host.set_canvas(handle, *width, *height, data),
                            support::log_error(&format!("self drawn setCanvas failed: {err}")););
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
