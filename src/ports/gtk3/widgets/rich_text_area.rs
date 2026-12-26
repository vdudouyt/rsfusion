//! `<RichTextArea>` / `<Editor>` — a `GtkTextView` backed by a tagged
//! `GtkTextBuffer`, with Qt `QTextEdit`-compatible HTML import/export for the
//! common formatting subset (paragraphs, headings, inline styles, links and
//! `<br>` soft breaks).

use super::super::callbacks;
use super::super::ffi::*;
use super::super::support;
use super::super::Gtk3Backend;
use crate::tree::{EltId, Event};
use crate::types::{Color, PropKind, PropValue};
use std::ffi::c_void;

#[derive(Clone, PartialEq, Default)]
struct InlineStyle {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    href: Option<String>,
}

#[derive(Clone)]
enum Run {
    Text(String, InlineStyle),
    Break,
}

#[derive(Clone)]
struct Block {
    heading: u8,
    runs: Vec<Run>,
    keep_empty: bool,
}

#[derive(Clone)]
enum TagKind {
    Bold,
    Italic,
    Underline,
    Strike,
    Link(String),
}

struct ParseState {
    blocks: Vec<Block>,
    current: Option<Block>,
    inline_tags: Vec<TagKind>,
    pending_space: Option<InlineStyle>,
}

impl ParseState {
    fn new() -> Self {
        Self {
            blocks: Vec::new(),
            current: None,
            inline_tags: Vec::new(),
            pending_space: None,
        }
    }

    fn style(&self) -> InlineStyle {
        let mut style = InlineStyle::default();
        for tag in &self.inline_tags {
            match tag {
                TagKind::Bold => style.bold = true,
                TagKind::Italic => style.italic = true,
                TagKind::Underline => style.underline = true,
                TagKind::Strike => style.strike = true,
                TagKind::Link(href) => style.href = Some(href.clone()),
            }
        }
        style
    }

    fn flush_block(&mut self) {
        if let Some(block) = self.current.take() {
            if !block.runs.is_empty() || block.keep_empty {
                self.blocks.push(block);
            }
        }
        self.pending_space = None;
    }

    fn ensure_block(&mut self) -> &mut Block {
        if self.current.is_none() {
            self.current = Some(Block {
                heading: 0,
                runs: Vec::new(),
                keep_empty: false,
            });
        }
        self.current.as_mut().expect("current block")
    }

    fn has_content(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|block| !block.runs.is_empty())
    }

    fn open_block(&mut self, heading: u8, keep_empty: bool) {
        self.flush_block();
        self.current = Some(Block {
            heading,
            runs: Vec::new(),
            keep_empty,
        });
        self.pending_space = None;
    }

    fn close_block(&mut self) {
        self.flush_block();
    }

    fn push_text(&mut self, ch: char, style: InlineStyle) {
        let block = self.ensure_block();
        if let Some(Run::Text(text, prev)) = block.runs.last_mut() {
            if *prev == style {
                text.push(ch);
                return;
            }
        }
        let mut text = String::new();
        text.push(ch);
        block.runs.push(Run::Text(text, style));
    }

    fn add_text(&mut self, ch: char) {
        let style = self.style();
        if ch.is_whitespace() && ch != '\u{00a0}' {
            if self.has_content() {
                // Remember the style active at the whitespace itself: a space
                // before <b>rich</b> must stay plain, not become bold.
                self.pending_space = Some(style);
            }
            return;
        }
        if let Some(space_style) = self.pending_space.take() {
            if self.has_content()
                && !matches!(
                    self.current.as_ref().and_then(|b| b.runs.last()),
                    Some(Run::Break)
                )
            {
                let already_space = matches!(
                    self.current.as_ref().and_then(|b| b.runs.last()),
                    Some(Run::Text(text, _)) if text.ends_with(' ')
                );
                if !already_space {
                    self.push_text(' ', space_style);
                }
            }
        }
        self.push_text(ch, style);
    }

    fn add_break(&mut self) {
        let block = self.ensure_block();
        block.runs.push(Run::Break);
        self.pending_space = None;
    }

    fn push_inline(&mut self, tag: TagKind) {
        self.inline_tags.push(tag);
    }

    fn close_inline(&mut self, kind: &str) {
        let matches = |tag: &TagKind| match (kind, tag) {
            ("b", TagKind::Bold)
            | ("i", TagKind::Italic)
            | ("u", TagKind::Underline)
            | ("s", TagKind::Strike)
            | ("a", TagKind::Link(_)) => true,
            _ => false,
        };
        if let Some(pos) = self.inline_tags.iter().rposition(matches) {
            self.inline_tags.remove(pos);
        }
    }

    fn finish(mut self) -> Vec<Block> {
        self.flush_block();
        self.blocks
    }
}

fn decode_entity(chars: &[char], start: usize) -> Option<(char, usize)> {
    // `start` points at '&'. Returns (char, index just past ';').
    let mut i = start + 1;
    if i >= chars.len() {
        return None;
    }
    if chars[i] == '#' {
        i += 1;
        let hex = i < chars.len() && (chars[i] == 'x' || chars[i] == 'X');
        if hex {
            i += 1;
        }
        let mut value = 0u32;
        let digits_start = i;
        while i < chars.len() && chars[i] != ';' {
            let c = chars[i];
            let d = if hex {
                c.to_digit(16)
            } else {
                c.to_digit(10)
            };
            let Some(d) = d else {
                return None;
            };
            value = value.saturating_mul(if hex { 16 } else { 10 }).saturating_add(d);
            i += 1;
        }
        if i == digits_start || i >= chars.len() || chars[i] != ';' {
            return None;
        }
        let ch = char::from_u32(value)?;
        return Some((ch, i + 1));
    }
    let name_start = i;
    while i < chars.len() && chars[i] != ';' && chars[i].is_ascii_alphanumeric() {
        i += 1;
    }
    if i >= chars.len() || chars[i] != ';' || i == name_start {
        return None;
    }
    let name: String = chars[name_start..i].iter().collect();
    let decoded = match name.as_str() {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{00a0}',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "laquo" => '«',
        "raquo" => '»',
        _ => return None,
    };
    Some((decoded, i + 1))
}

fn decode_entities_text(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '&' {
            if let Some((ch, next)) = decode_entity(&chars, i) {
                out.push(ch);
                i = next;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

struct ParsedTag {
    closing: bool,
    name: String,
    href: Option<String>,
    self_closing: bool,
    next: usize,
}

fn parse_tag(chars: &[char], start: usize) -> Option<ParsedTag> {
    // `start` points at '<'.
    let mut i = start + 1;
    if i >= chars.len() {
        return None;
    }
    let closing = chars[i] == '/';
    if closing {
        i += 1;
    }
    if i >= chars.len() || !chars[i].is_ascii_alphabetic() {
        return None;
    }
    let name_start = i;
    while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '-' || chars[i] == ':') {
        i += 1;
    }
    let name: String = chars[name_start..i].iter().collect::<String>().to_ascii_lowercase();
    let mut href = None;
    let mut self_closing = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '>' {
            i += 1;
            break;
        }
        if c == '/' {
            if i + 1 < chars.len() && chars[i + 1] == '>' {
                self_closing = true;
                i += 2;
                break;
            }
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        // Attribute name.
        let attr_start = i;
        while i < chars.len()
            && !chars[i].is_whitespace()
            && chars[i] != '='
            && chars[i] != '>'
            && !(chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '>')
        {
            i += 1;
        }
        let attr_name: String = chars[attr_start..i]
            .iter()
            .collect::<String>()
            .to_ascii_lowercase();
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < chars.len() && chars[i] == '=' {
            i += 1;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            if i < chars.len() && (chars[i] == '"' || chars[i] == '\'') {
                let quote = chars[i];
                i += 1;
                while i < chars.len() && chars[i] != quote {
                    value.push(chars[i]);
                    i += 1;
                }
                if i < chars.len() {
                    i += 1;
                }
            } else {
                while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '>' {
                    value.push(chars[i]);
                    i += 1;
                }
            }
        }
        if attr_name == "href" {
            href = Some(decode_entities_text(&value));
        }
        if i >= chars.len() {
            break;
        }
    }
    if i > chars.len() {
        return None;
    }
    Some(ParsedTag {
        closing,
        name,
        href,
        self_closing,
        next: i,
    })
}

fn block_heading(name: &str) -> Option<(u8, bool)> {
    match name {
        "h1" => Some((1, true)),
        "h2" => Some((2, true)),
        "h3" => Some((3, true)),
        "p" | "li" | "blockquote" | "pre" => Some((0, true)),
        "div" => Some((0, false)),
        _ => None,
    }
}

fn parse_html(html: &str) -> Vec<Block> {
    let chars: Vec<char> = html.chars().collect();
    let mut state = ParseState::new();
    let mut skip: Option<(String, usize)> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '<' {
            if chars.get(i + 1) == Some(&'!')
                && chars.get(i + 2) == Some(&'-')
                && chars.get(i + 3) == Some(&'-')
            {
                i += 4;
                while i + 2 < chars.len()
                    && !(chars[i] == '-' && chars[i + 1] == '-' && chars[i + 2] == '>')
                {
                    i += 1;
                }
                i = (i + 3).min(chars.len());
                continue;
            }
            if chars.get(i + 1) == Some(&'!') || chars.get(i + 1) == Some(&'?') {
                i += 2;
                while i < chars.len() && chars[i] != '>' {
                    i += 1;
                }
                i = (i + 1).min(chars.len());
                continue;
            }
            if let Some(tag) = parse_tag(&chars, i) {
                i = tag.next;
                if let Some((skip_name, depth)) = skip.as_mut() {
                    if tag.name == *skip_name {
                        if tag.closing {
                            *depth = depth.saturating_sub(1);
                            if *depth == 0 {
                                skip = None;
                            }
                        } else if !tag.self_closing {
                            *depth += 1;
                        }
                    }
                    continue;
                }
                if !tag.closing
                    && matches!(tag.name.as_str(), "head" | "style" | "script" | "title")
                {
                    if !tag.self_closing {
                        skip = Some((tag.name, 1));
                    }
                    continue;
                }
                if tag.name == "br" {
                    state.add_break();
                    continue;
                }
                if let Some((heading, keep_empty)) = block_heading(&tag.name) {
                    if tag.closing {
                        state.close_block();
                    } else if !tag.self_closing {
                        state.open_block(heading, keep_empty);
                    }
                    continue;
                }
                match tag.name.as_str() {
                    "b" | "strong" => {
                        if tag.closing {
                            state.close_inline("b");
                        } else if !tag.self_closing {
                            state.push_inline(TagKind::Bold);
                        }
                    }
                    "i" | "em" => {
                        if tag.closing {
                            state.close_inline("i");
                        } else if !tag.self_closing {
                            state.push_inline(TagKind::Italic);
                        }
                    }
                    "u" | "ins" => {
                        if tag.closing {
                            state.close_inline("u");
                        } else if !tag.self_closing {
                            state.push_inline(TagKind::Underline);
                        }
                    }
                    "s" | "strike" | "del" => {
                        if tag.closing {
                            state.close_inline("s");
                        } else if !tag.self_closing {
                            state.push_inline(TagKind::Strike);
                        }
                    }
                    "a" => {
                        if tag.closing {
                            state.close_inline("a");
                        } else if !tag.self_closing {
                            state.push_inline(TagKind::Link(
                                tag.href.clone().unwrap_or_default(),
                            ));
                        }
                    }
                    _ => {}
                }
                continue;
            }
        }
        if c == '&' {
            if skip.is_none() {
                if let Some((ch, next)) = decode_entity(&chars, i) {
                    state.add_text(ch);
                    i = next;
                    continue;
                }
            }
        }
        if skip.is_none() {
            state.add_text(c);
        }
        i += 1;
    }
    state.finish()
}

pub(super) unsafe fn create(
    backend: &mut Gtk3Backend,
    self_ptr: *mut Gtk3Backend,
    id: EltId,
) -> *mut GtkWidget {
    let scrolled = gtk_scrolled_window_new(std::ptr::null_mut(), std::ptr::null_mut());
    gtk_scrolled_window_set_policy(scrolled, GTK_POLICY_AUTOMATIC, GTK_POLICY_AUTOMATIC);
    gtk_scrolled_window_set_shadow_type(scrolled, GTK_SHADOW_ETCHED_IN);
    gtk_widget_set_size_request(scrolled, 120, 60);

    let view = gtk_text_view_new();
    gtk_text_view_set_wrap_mode(view, GTK_WRAP_WORD_CHAR);
    gtk_text_view_set_editable(view, 1);
    gtk_text_view_set_left_margin(view, 4);
    gtk_text_view_set_right_margin(view, 4);
    gtk_text_view_set_top_margin(view, 4);
    gtk_text_view_set_bottom_margin(view, 4);
    gtk_widget_set_can_focus(view, 1);
    gtk_container_add(scrolled, view);

    backend.rich_text_areas.insert(id, view);
    callbacks::connect_rich_text_area_changed(view, self_ptr, id);
    callbacks::connect_rich_text_area_draw(view, self_ptr, id);
    scrolled
}

unsafe fn set_html(view: *mut GtkWidget, html: &str) {
    if view.is_null() {
        return;
    }
    rsf_rt_clear(view);
    let blocks = parse_html(html);
    for (bi, block) in blocks.iter().enumerate() {
        if bi > 0 {
            rsf_rt_insert_newline(view, 0);
        }
        for run in &block.runs {
            match run {
                Run::Text(text, style) => {
                    let text_c = support::cstring(text);
                    let href_c = style
                        .href
                        .as_deref()
                        .filter(|href| !href.is_empty())
                        .map(support::cstring);
                    rsf_rt_insert_run(
                        view,
                        text_c.as_ptr(),
                        style.bold as i32,
                        style.italic as i32,
                        style.underline as i32,
                        style.strike as i32,
                        block.heading as i32,
                        href_c
                            .as_ref()
                            .map_or(std::ptr::null(), |c| c.as_ptr()),
                    );
                }
                Run::Break => rsf_rt_insert_newline(view, 1),
            }
        }
    }
}

unsafe fn get_html(view: *mut GtkWidget) -> String {
    let ptr = rsf_rt_get_html(view);
    if ptr.is_null() {
        return String::new();
    }
    let text = support::cstr_to_string(ptr);
    g_free(ptr as *mut c_void);
    text
}

pub(crate) unsafe fn apply(
    backend: &mut Gtk3Backend,
    id: EltId,
    widget: *mut GtkWidget,
    kind: PropKind,
    value: &PropValue,
) -> bool {
    match (kind, value) {
        (PropKind::Text, PropValue::Text(html)) => {
            if backend.texts.get(&id) == Some(html) {
                return true;
            }
            backend.texts.insert(id, html.clone());
            let Some(&view) = backend.rich_text_areas.get(&id) else {
                return true;
            };
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            set_html(view, html);
            backend.suppress_echo = previous;
            gtk_widget_queue_draw(view);
            true
        }
        (PropKind::Placeholder, PropValue::Text(text)) => {
            backend.placeholders.insert(id, text.clone());
            if let Some(&view) = backend.rich_text_areas.get(&id) {
                gtk_widget_queue_draw(view);
            }
            let _ = widget;
            true
        }
        _ => false,
    }
}

pub(crate) unsafe fn on_changed(backend: &mut Gtk3Backend, id: EltId) {
    if backend.suppress_echo || backend.dropping {
        return;
    }
    let Some(&view) = backend.rich_text_areas.get(&id) else {
        return;
    };
    let html = get_html(view);
    backend.texts.insert(id, html.clone());
    gtk_widget_queue_draw(view);
    backend.fire_event(id, Event::TextChanged(html));
}

pub(crate) unsafe fn on_draw(
    backend: &Gtk3Backend,
    id: EltId,
    view: *mut GtkWidget,
    cr: *mut cairo_t,
) {
    let Some(placeholder) = backend.placeholders.get(&id) else {
        return;
    };
    if placeholder.is_empty() || rsf_gtk_text_view_is_empty(view) == 0 {
        return;
    }
    let theme = crate::theme::cached_shared();
    let explicit = backend
        .colors
        .get(&id)
        .map(|pair| pair.0)
        .filter(|c| *c != Color::Inherit);
    let color = explicit.unwrap_or(theme.palette.muted_foreground);
    if let Some((r, g, b)) = support::color_rgb(color) {
        cairo_set_source_rgba(
            cr,
            r as f64 / 255.0,
            g as f64 / 255.0,
            b as f64 / 255.0,
            1.0,
        );
    }
    let font = &theme.ui_font;
    let family = support::cstring(&font.family);
    let text = support::cstring(placeholder);
    let metrics = support::font_metrics(font);
    let baseline = 6.0 + metrics.ascent as f64;
    rsf_cairo_draw_text(
        cr,
        family.as_ptr(),
        font.size,
        if font.bold { 1 } else { 0 },
        if font.italic { 1 } else { 0 },
        if font.underline { 1 } else { 0 },
        6.0,
        baseline,
        text.as_ptr(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocks_to_display(blocks: &[Block]) -> Vec<String> {
        blocks
            .iter()
            .map(|block| {
                let mut s = String::new();
                for run in &block.runs {
                    match run {
                        Run::Text(text, style) => {
                            if style.bold {
                                s.push_str("<b>");
                            }
                            if style.italic {
                                s.push_str("<i>");
                            }
                            s.push_str(text);
                            if style.italic {
                                s.push_str("</i>");
                            }
                            if style.bold {
                                s.push_str("</b>");
                            }
                        }
                        Run::Break => s.push_str("<br>"),
                    }
                }
                s
            })
            .collect()
    }

    #[test]
    fn parses_basic_html_blocks_and_inline_style() {
        let blocks = parse_html("<h2>Hello</h2><p>This is <b>rich</b> &amp; <i>text</i>.</p>");
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].heading, 2);
        assert_eq!(blocks_to_display(&blocks), vec![
            "Hello",
            "This is <b>rich</b> & <i>text</i>."
        ]);
    }

    #[test]
    fn parses_links_breaks_and_entities() {
        let blocks = parse_html("<p>a<br>b &lt;c&gt; <a href=\"https://x/y?a=1&amp;b=2\">link</a></p>");
        assert_eq!(blocks.len(), 1);
        assert!(matches!(blocks[0].runs[1], Run::Break));
        let link = blocks[0]
            .runs
            .iter()
            .find_map(|run| match run {
                Run::Text(_, style) if style.href.is_some() => style.href.clone(),
                _ => None,
            })
            .unwrap();
        assert_eq!(link, "https://x/y?a=1&b=2");
    }

    #[test]
    fn ignores_head_and_style_content_and_decodes_numeric_entities() {
        let blocks = parse_html("<html><head><style>p{color:red}</style></head><body><p>&#65;&#x42;</p></body></html>");
        assert_eq!(blocks_to_display(&blocks), vec!["AB"]);
    }

    #[test]
    fn collapses_html_whitespace() {
        let blocks = parse_html("<p>  hello\n   world  </p>");
        assert_eq!(blocks_to_display(&blocks), vec!["hello world"]);
    }
}
