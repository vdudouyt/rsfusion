//! Shared cell rendering helpers for the UIKit `<Table>` and `<Tree>`.
//!
//! Both widgets build a `UIScrollView` document out of native `UIView` rows
//! and cells. The cell decoration markup is the same `\u{1}key=value;…\u{2}text`
//! vocabulary the Qt/AppKit ports accept; parsing and turning a parsed cell
//! into `UILabel`/`UIImageView`/`UIProgressView` lives here so the two widgets
//! stay visually consistent.

use super::super::support;
use crate::types::Color;
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSData;
use objc2_ui_kit::{
    NSLineBreakMode, NSTextAlignment, UIColor, UIFont, UIImage, UIImageView, UILabel,
    UIProgressView, UIProgressViewStyle, UIView, UIViewContentMode,
};

/// Height of the pinned header strip, in points. Matches the compact header
/// height of native iOS tables while remaining a comfortable touch target.
pub(super) const HEADER_HEIGHT: f64 = 34.0;

/// Cell label font size. Larger than the 13pt desktop table label so text
/// stays readable in 44pt touch-target rows.
pub(super) const CELL_FONT_SIZE: f64 = 15.0;

/// A cell string's optional decoration prefix, mirroring the Qt5 port:
/// `\u{1}icon=…;fg=#rrggbb;bg=#rrggbb;bold=1;align=right;progress=123\u{2}text`.
#[derive(Default)]
pub(super) struct CellMarkup {
    pub(super) icon: Option<String>,
    pub(super) fg: Option<Color>,
    pub(super) bg: Option<Color>,
    pub(super) bold: bool,
    pub(super) align: Option<NSTextAlignment>,
    /// Tenths of a percent, as the progress bar's 0..1000 range.
    pub(super) progress: Option<i32>,
    /// Draw the progress bar disabled/grey (paused or errored torrents).
    pub(super) disabled: bool,
    /// Explicit height for this row.
    pub(super) rowheight: Option<i32>,
    pub(super) text: String,
}

pub(super) fn parse_cell_markup(raw: &str) -> CellMarkup {
    let Some(rest) = raw.strip_prefix('\u{1}') else {
        return CellMarkup {
            text: raw.to_string(),
            ..CellMarkup::default()
        };
    };
    let Some(end) = rest.find('\u{2}') else {
        // An opening marker without its closing one is literal text.
        return CellMarkup {
            text: raw.to_string(),
            ..CellMarkup::default()
        };
    };
    let mut markup = CellMarkup {
        text: rest[end + 1..].to_string(),
        ..CellMarkup::default()
    };
    for pair in rest[..end].split(';') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "icon" => markup.icon = Some(value.to_string()),
            "fg" => markup.fg = parse_hex_color(value),
            "bg" => markup.bg = parse_hex_color(value),
            "bold" => markup.bold = value == "1" || value == "true",
            "align" => markup.align = Some(parse_alignment(Some(value))),
            "progress" => markup.progress = value.parse::<i32>().ok().map(|v| v.clamp(0, 1000)),
            "disabled" => markup.disabled = value == "1" || value == "true",
            "rowheight" => markup.rowheight = value.parse::<i32>().ok().filter(|v| *v > 0),
            _ => {}
        }
    }
    markup
}

pub(super) fn parse_alignment(value: Option<&str>) -> NSTextAlignment {
    match value.map(str::trim) {
        Some("right") => NSTextAlignment::Right,
        Some("center") => NSTextAlignment::Center,
        _ => NSTextAlignment::Left,
    }
}

/// `#rrggbb`, or `#aarrggbb` (the alpha is ignored: the cell's colours are
/// opaque). Uses byte-slice validation so non-ASCII input cannot panic.
fn parse_hex_color(value: &str) -> Option<Color> {
    let hex = value.strip_prefix('#')?;
    let hex = if hex.len() == 8 { hex.get(2..)? } else { hex };
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    Some(Color::Custom(byte(0)?, byte(2)?, byte(4)?))
}

/// Collect the explicit row heights from the cells of `rows`. The last cell in
/// a row carrying `rowheight=` wins. Explicit overrides are stored unfiltered
/// so changing the table's default `RowHeight` later still honours them.
pub(super) fn collect_row_heights(rows: &[Vec<String>]) -> std::collections::HashMap<usize, i32> {
    let mut heights = std::collections::HashMap::new();
    for (row, cells) in rows.iter().enumerate() {
        let mut height = None;
        for raw in cells {
            let markup = parse_cell_markup(raw);
            if markup.rowheight.is_some() {
                height = markup.rowheight;
            }
        }
        if let Some(height) = height {
            heights.insert(row, height);
        }
    }
    heights
}

/// Build a native cell view for one parsed cell. Callers position the returned
/// view in its row and add grid separators when requested.
pub(super) fn make_cell(
    mtm: MainThreadMarker,
    width: f64,
    height: f64,
    markup: &CellMarkup,
    column_align: NSTextAlignment,
    wrap: bool,
    indent: f64,
    default_fg: Option<Color>,
) -> Retained<UIView> {
    let width = width.max(1.0);
    let height = height.max(1.0);
    let cell = UIView::initWithFrame(
        mtm.alloc::<UIView>(),
        CGRect::new(CGPoint::ZERO, CGSize::new(width, height)),
    );
    cell.setClipsToBounds(true);
    if let Some(bg) = markup.bg {
        cell.setBackgroundColor(Some(&support::ui_color(bg)));
    }

    if let Some(progress) = markup.progress {
        let bar_height = (height - 6.0).clamp(6.0, 20.0);
        let x = indent + 4.0;
        let bar = UIProgressView::initWithProgressViewStyle(
            mtm.alloc::<UIProgressView>(),
            UIProgressViewStyle::Default,
        );
        bar.setFrame(CGRect::new(
            CGPoint::new(x, ((height - bar_height) / 2.0).max(0.0)),
            CGSize::new((width - x - 4.0).max(1.0), bar_height),
        ));
        bar.setProgress((progress as f32 / 1000.0).clamp(0.0, 1.0));
        // `UIProgressView` has no enabled state; a disabled cell is shown dimmed,
        // which is how the Qt bar reads too.
        if markup.disabled {
            bar.setAlpha(0.4);
        }
        cell.addSubview(&bar);
        return cell;
    }

    let label = UILabel::initWithFrame(
        mtm.alloc::<UILabel>(),
        CGRect::new(CGPoint::ZERO, CGSize::new(width, height)),
    );
    label.setText(Some(&support::ns_string(&markup.text)));
    label.setNumberOfLines(if wrap { 0 } else { 1 });
    label.setLineBreakMode(if wrap {
        NSLineBreakMode::ByWordWrapping
    } else {
        NSLineBreakMode::ByTruncatingTail
    });
    let font = if markup.bold {
        UIFont::boldSystemFontOfSize(CELL_FONT_SIZE)
    } else {
        UIFont::systemFontOfSize(CELL_FONT_SIZE)
    };
    let color = markup
        .fg
        .or(default_fg)
        .map(support::ui_color)
        .unwrap_or_else(UIColor::labelColor);
    // SAFETY: UIKit is main-thread-only and this runs on the main thread; the
    // font/color setters are marked unsafe only because UIKit has no internal
    // locking.
    unsafe {
        label.setFont(Some(&font));
        label.setTextColor(Some(&color));
    }
    label.setTextAlignment(markup.align.unwrap_or(column_align));

    let mut icon_total = 0.0;
    if let Some(name) = &markup.icon {
        if let Some(bytes) = crate::icon::icon_bytes(name) {
            let data = NSData::with_bytes(bytes);
            if let Some(image) = UIImage::initWithData(mtm.alloc::<UIImage>(), &data) {
                let (pixel_width, pixel_height) = support::png_pixels(bytes).unwrap_or_else(|| {
                    // SAFETY: main-thread UIKit accessor for an image we just made.
                    let size = unsafe { image.size() };
                    (
                        (size.width.round() as u32).max(1),
                        (size.height.round() as u32).max(1),
                    )
                });
                // Embedded PNGs are 1x. Shrink an icon that would not fit the
                // row, but never stretch a small one.
                let scale = ((height - 8.0) / pixel_height as f64).clamp(0.1, 1.0);
                let icon_height = (pixel_height as f64 * scale).max(1.0);
                let icon_width = (pixel_width as f64 * scale).max(1.0);
                let icon_y = ((height - icon_height) / 2.0).max(0.0);
                let image_view = UIImageView::initWithFrame(
                    mtm.alloc::<UIImageView>(),
                    CGRect::new(
                        CGPoint::new(indent + 4.0, icon_y),
                        CGSize::new(icon_width, icon_height),
                    ),
                );
                image_view.setImage(Some(&image));
                image_view.setContentMode(UIViewContentMode::ScaleAspectFit);
                cell.addSubview(&image_view);
                icon_total = icon_width + 4.0;
            }
        }
    }

    let text_x = indent
        + if icon_total > 0.0 {
            icon_total + 4.0
        } else {
            4.0
        };
    let label_width = (width - text_x - 4.0).max(1.0);
    let natural = label
        .sizeThatFits(CGSize::new(10_000.0, 10_000.0))
        .height
        .max(1.0);
    let fitted = label.sizeThatFits(CGSize::new(label_width, height));
    let centered = !wrap || fitted.height <= natural * 1.25;
    let block_height = if centered {
        natural.min(height)
    } else {
        fitted.height.min(height).max(1.0)
    };
    let block_y = if centered {
        ((height - block_height) / 2.0).max(0.0)
    } else {
        0.0
    };
    label.setFrame(CGRect::new(
        CGPoint::new(text_x, block_y),
        CGSize::new(label_width, block_height),
    ));
    cell.addSubview(&label);
    cell
}

/// Rebuild a header strip in place. The strip stays in the document view so
/// horizontal scrolling moves it with the columns; the scroll delegate pins it
/// vertically.
pub(super) fn rebuild_header(
    header: &UIView,
    mtm: MainThreadMarker,
    labels: &[(String, NSTextAlignment)],
    widths: &[f64],
    total_width: f64,
    height: f64,
    show_grid: bool,
    default_fg: Option<Color>,
    default_bg: Option<Color>,
) {
    let existing = header.subviews();
    for index in 0..existing.count() {
        existing.objectAtIndex(index).removeFromSuperview();
    }
    let width = total_width.max(1.0);
    let header_bg = default_bg
        .map(support::ui_color)
        .unwrap_or_else(UIColor::systemGray5Color);
    header.setBackgroundColor(Some(&header_bg));
    header.setClipsToBounds(true);
    let font = UIFont::boldSystemFontOfSize(CELL_FONT_SIZE);
    let header_fg = default_fg
        .map(support::ui_color)
        .unwrap_or_else(UIColor::labelColor);
    let mut x = 0.0;
    for (index, (text, align)) in labels.iter().enumerate() {
        let column_width = widths.get(index).copied().unwrap_or(0.0).max(0.0);
        if column_width <= 0.0 {
            continue;
        }
        let label = UILabel::initWithFrame(
            mtm.alloc::<UILabel>(),
            CGRect::new(
                CGPoint::new(x + 4.0, 0.0),
                CGSize::new((column_width - 8.0).max(1.0), height),
            ),
        );
        label.setText(Some(&support::ns_string(text)));
        label.setNumberOfLines(1);
        label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        label.setTextAlignment(*align);
        // SAFETY: main-thread UIKit calls; UILabel has no internal locking.
        unsafe {
            label.setFont(Some(&font));
            label.setTextColor(Some(&header_fg));
        }
        header.addSubview(&label);
        x += column_width;
        if show_grid && index + 1 < labels.len() && x < width - 0.5 {
            let separator = UIView::initWithFrame(
                mtm.alloc::<UIView>(),
                CGRect::new(
                    CGPoint::new((x - 0.5).max(0.0), 0.0),
                    CGSize::new(0.5, height),
                ),
            );
            separator.setBackgroundColor(Some(&UIColor::separatorColor()));
            header.addSubview(&separator);
        }
    }
    if show_grid {
        let bottom = UIView::initWithFrame(
            mtm.alloc::<UIView>(),
            CGRect::new(
                CGPoint::new(0.0, (height - 0.5).max(0.0)),
                CGSize::new(width, 0.5),
            ),
        );
        bottom.setBackgroundColor(Some(&UIColor::separatorColor()));
        header.addSubview(&bottom);
    }
}

/// Add a hairline separator at the right/bottom edge of a cell.
pub(super) fn add_cell_grid_lines(
    cell: &UIView,
    mtm: MainThreadMarker,
    width: f64,
    height: f64,
    right: bool,
    bottom: bool,
) {
    if right && width > 1.0 {
        let line = UIView::initWithFrame(
            mtm.alloc::<UIView>(),
            CGRect::new(
                CGPoint::new((width - 0.5).max(0.0), 0.0),
                CGSize::new(0.5, height),
            ),
        );
        line.setBackgroundColor(Some(&UIColor::separatorColor()));
        cell.addSubview(&line);
    }
    if bottom && height > 1.0 {
        let line = UIView::initWithFrame(
            mtm.alloc::<UIView>(),
            CGRect::new(
                CGPoint::new(0.0, (height - 0.5).max(0.0)),
                CGSize::new(width, 0.5),
            ),
        );
        line.setBackgroundColor(Some(&UIColor::separatorColor()));
        cell.addSubview(&line);
    }
}
