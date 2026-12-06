//! `<RichTextArea>` uses the RichEdit control.
//!
//! The portable model carries HTML; RichEdit has no HTML importer. The adapter
//! here keeps the same model shape but renders the document's text content and
//! reports plain text back as HTML paragraphs. That is enough for editing,
//! while the other ports keep full markup when they run.

use super::super::{support, Win32Backend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use std::sync::OnceLock;
use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::LoadLibraryW;
use windows::Win32::UI::WindowsAndMessaging::*;

static RICH_EDIT: OnceLock<bool> = OnceLock::new();

fn load_rich_edit() -> bool {
    *RICH_EDIT.get_or_init(|| unsafe {
        let name = support::wide("Msftedit.dll");
        LoadLibraryW(PCWSTR(name.as_ptr())).is_ok()
    })
}

pub(crate) fn create(backend: &Win32Backend, _id: EltId, parent: HWND) -> HWND {
    let class = if load_rich_edit() {
        support::wide("RICHEDIT50W")
    } else {
        support::wide("EDIT")
    };
    let empty = support::wide("");
    let style = WS_CHILD
        | WS_VISIBLE
        | WS_TABSTOP
        | WS_VSCROLL
        | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN | ES_LEFT) as u32);
    unsafe {
        CreateWindowExW(
            WS_EX_CLIENTEDGE,
            PCWSTR(class.as_ptr()),
            PCWSTR(empty.as_ptr()),
            style,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(backend.hinstance),
            None,
        )
        .expect("CreateWindowExW(rich edit) failed")
    }
}

pub(crate) fn apply(
    backend: &mut Win32Backend,
    id: EltId,
    hwnd: HWND,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    if let (PropKind::Text, PropValue::Text(html)) = (prop, value) {
        let text = html_to_text(html);
        backend.texts.insert(id, html.clone());
        backend.set_text_silent(hwnd, &text);
        return true;
    }
    false
}

/// A deliberately small HTML-to-text pass: block tags become newlines, the
/// remaining tags are dropped, and the five XML entities are decoded.
pub(crate) fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut chars = html.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '<' {
            if c == '&' {
                let mut entity = String::new();
                while let Some(&n) = chars.peek() {
                    if n == ';' || n.is_whitespace() || entity.len() > 8 {
                        break;
                    }
                    entity.push(n);
                    chars.next();
                }
                if chars.peek() == Some(&';') {
                    chars.next();
                }
                out.push_str(match entity.as_str() {
                    "amp" => "&",
                    "lt" => "<",
                    "gt" => ">",
                    "quot" => "\"",
                    "apos" => "'",
                    "nbsp" => " ",
                    _ => "",
                });
            } else {
                out.push(c);
            }
            continue;
        }
        let mut tag = String::new();
        for n in chars.by_ref() {
            if n == '>' {
                break;
            }
            tag.push(n);
        }
        let name = tag
            .trim_start_matches('/')
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(
            name.as_str(),
            "p" | "div" | "br" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li"
        ) {
            if !out.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    out.trim().to_string()
}

/// The model is HTML; a user edit leaves the control as plain text, so wrap the
/// paragraphs back into the smallest HTML the other ports accept.
pub(crate) fn text_to_html(text: &str) -> String {
    let mut out = String::new();
    for line in text.split('\n') {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str("<p>");
        for c in line.chars() {
            match c {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                _ => out.push(c),
            }
        }
        out.push_str("</p>");
    }
    out
}
