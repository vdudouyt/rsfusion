use rsfusion::canvas::{Canvas, DrawCommand, FontSpec, RgbaImage};
use rsfusion::theme::{self, Theme};
use rsfusion::types::Color;

#[test]
fn headless_theme_is_deterministic_and_complete() {
    let current = theme::current();
    let light = Theme::light();
    assert_eq!(current, light);
    assert!(!current.dark);
    for color in [
        current.palette.foreground,
        current.palette.background,
        current.palette.surface,
        current.palette.border,
        current.palette.muted_foreground,
        current.palette.accent,
        current.palette.selection,
        current.palette.link,
        current.palette.error,
        current.palette.success,
    ] {
        assert_ne!(color, Color::Inherit);
    }
    assert_eq!(current.palette.base(), current.palette.surface);
    assert!(!current.ui_font.family.is_empty());
    assert!(current.ui_font.size > 0);
    assert!(!current.monospace_font.family.is_empty());
    assert!(current.monospace_font.size > 0);

    let dark = Theme::dark();
    assert!(dark.dark);
    assert_ne!(dark.palette.background, light.palette.background);
}

#[test]
fn inherit_resolves_against_theme_while_explicit_colors_win() {
    let theme = Theme::dark();
    let bg = theme.palette.background;
    let fg = theme.palette.foreground;
    let mut canvas = Canvas::with_theme(100, 50, theme.clone());

    canvas.clear(Color::Inherit);
    canvas.set_color(Color::Inherit);
    canvas.set_fill(Color::Inherit);
    canvas.clear(Color::Custom(1, 2, 3));
    canvas.set_color(Color::Red);
    canvas.set_fill(Color::White);

    assert!(matches!(canvas.commands[0], DrawCommand::Clear(c) if c == bg));
    assert!(matches!(canvas.commands[1], DrawCommand::SetColor(c) if c == fg));
    assert!(matches!(canvas.commands[2], DrawCommand::SetFill(c) if c == bg));
    assert!(matches!(
        canvas.commands[3],
        DrawCommand::Clear(Color::Custom(1, 2, 3))
    ));
    assert!(matches!(canvas.commands[4], DrawCommand::SetColor(Color::Red)));
    assert!(matches!(canvas.commands[5], DrawCommand::SetFill(Color::White)));
    assert_eq!(canvas.theme(), &theme);
}

#[test]
fn clips_intersect_and_unmatched_pop_is_ignored() {
    let mut canvas = Canvas::new(100, 100);
    canvas.pop_clip();
    assert!(canvas.commands.is_empty());

    canvas.push_clip(10, 10, 50, 50);
    canvas.push_clip(30, 30, 100, 10);
    canvas.push_clip(0, 0, 0, 10);
    canvas.pop_clip();
    canvas.pop_clip();
    canvas.push_clip(-10, -10, 5, 5); // outer intersection is empty

    assert_eq!(canvas.commands.len(), 6);
    assert!(matches!(
        canvas.commands[0],
        DrawCommand::PushClip {
            x: 10,
            y: 10,
            w: 50,
            h: 50
        }
    ));
    assert!(matches!(
        canvas.commands[1],
        DrawCommand::PushClip {
            x: 30,
            y: 30,
            w: 30,
            h: 10
        }
    ));
    // Intersecting with the empty inner clip keeps x/y but collapses w/h.
    assert!(matches!(
        canvas.commands[2],
        DrawCommand::PushClip {
            x: 30,
            y: 30,
            w: 0,
            h: 0
        }
    ));
    assert!(matches!(canvas.commands[3], DrawCommand::PopClip));
    assert!(matches!(canvas.commands[4], DrawCommand::PopClip));
    assert!(matches!(
        canvas.commands[5],
        DrawCommand::PushClip { w: 0, h: 0, .. }
    ));
}

#[test]
fn rounded_rects_clamp_radius_and_skip_empty() {
    let mut canvas = Canvas::new(100, 100);
    canvas.draw_round_rect(1, 2, 40, 20, 999);
    canvas.fill_round_rect(3, 4, 10, 10, -4);
    canvas.draw_round_rect(0, 0, 0, 10, 3);
    canvas.fill_round_rect(0, 0, 10, -1, 3);

    assert_eq!(canvas.commands.len(), 2);
    assert!(matches!(
        canvas.commands[0],
        DrawCommand::RoundRect {
            x: 1,
            y: 2,
            w: 40,
            h: 20,
            radius: 10,
            fill: false
        }
    ));
    assert!(matches!(
        canvas.commands[1],
        DrawCommand::RoundRect {
            x: 3,
            y: 4,
            w: 10,
            h: 10,
            radius: 0,
            fill: true
        }
    ));
}

#[test]
fn rgba_images_validate_share_storage_and_draw_scaled() {
    assert!(RgbaImage::from_rgba(2, 2, vec![0; 15]).is_none());
    assert!(RgbaImage::from_rgba(u32::MAX, u32::MAX, vec![]).is_none());

    let image = RgbaImage::from_rgba(
        2,
        1,
        vec![255, 0, 0, 255, 0, 255, 0, 128],
    )
    .unwrap();
    assert_eq!(image.width(), 2);
    assert_eq!(image.height(), 1);
    assert_eq!(image.rgba().len(), 8);
    assert!(!image.is_empty());

    let cheap = image.clone();
    assert_eq!(image.rgba().as_ptr(), cheap.rgba().as_ptr());

    let mut canvas = Canvas::new(100, 100);
    canvas.push_clip(5, 5, 20, 20);
    canvas.draw_image(&image, 10, 12, 40, 30);
    canvas.pop_clip();
    canvas.draw_image(&image, 0, 0, 0, 10);
    canvas.draw_image(&image, 0, 0, 10, 0);

    assert_eq!(canvas.commands.len(), 3);
    match &canvas.commands[1] {
        DrawCommand::Image {
            image: drawn,
            x,
            y,
            w,
            h,
        } => {
            assert_eq!((*x, *y, *w, *h), (10, 12, 40, 30));
            assert_eq!(drawn.width(), 2);
            assert_eq!(drawn.height(), 1);
            assert_eq!(drawn.rgba().as_ptr(), image.rgba().as_ptr());
        }
        other => panic!("expected image command, got {other:?}"),
    }
}

#[test]
fn theme_font_specs_feed_canvas_fonts() {
    let theme = theme::current();
    let mut canvas = Canvas::new(120, 40);
    canvas.set_font_spec(&theme.ui_font);
    let (w, h) = canvas.measure_text("hello");
    assert!(w > 0 && h > 0);
    assert!(canvas.font_metrics().height > 0);

    let mono = FontSpec {
        bold: true,
        ..theme.monospace_font.clone()
    };
    mono.apply(&mut canvas);
    let (mw, _) = canvas.measure_text("iiii");
    assert!(mw > 0);

    match &canvas.commands[0] {
        DrawCommand::SetFont(font) => assert_eq!(font, &theme.ui_font),
        other => panic!("expected SetFont, got {other:?}"),
    }
    match &canvas.commands[1] {
        DrawCommand::SetFont(font) => assert_eq!(font, &mono),
        other => panic!("expected SetFont, got {other:?}"),
    }
}


#[test]
fn clips_normalize_overflowing_endpoints() {
    let mut canvas = Canvas::new(100, 100);
    canvas.push_clip(i32::MAX, i32::MAX, i32::MAX, 10);
    assert_eq!(canvas.commands.len(), 1);
    match canvas.commands[0] {
        DrawCommand::PushClip { x, y, w, h } => {
            assert_eq!((x, y), (i32::MAX, i32::MAX));
            assert_eq!((w, h), (0, 0));
            assert!(x.checked_add(w).is_some());
            assert!(y.checked_add(h).is_some());
        }
        ref other => panic!("expected clip, got {other:?}"),
    }

    let mut oversized = Canvas::new(100, 100);
    oversized.push_clip(i32::MAX - 5, 0, 100, 10);
    match oversized.commands[0] {
        DrawCommand::PushClip { x, w, .. } => {
            assert_eq!((x, w), (i32::MAX - 5, 5));
            assert_eq!(x.checked_add(w), Some(i32::MAX));
        }
        ref other => panic!("expected clip, got {other:?}"),
    }

    let mut min_origin = Canvas::new(100, 100);
    min_origin.push_clip(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
    match min_origin.commands[0] {
        DrawCommand::PushClip { x, y, w, h } => {
            assert_eq!((x, y), (i32::MIN, i32::MIN));
            assert_eq!((w, h), (i32::MAX, i32::MAX));
            assert!(x.checked_add(w).is_some());
            assert!(y.checked_add(h).is_some());
        }
        ref other => panic!("expected clip, got {other:?}"),
    }
}

#[test]
fn rgba_images_reject_overflowing_dimensions_and_dest_rects_are_safe() {
    assert!(RgbaImage::from_rgba(u32::MAX, 0, vec![]).is_none());
    assert!(RgbaImage::from_rgba(0x4000_0000, 0, vec![]).is_none());
    assert!(RgbaImage::from_rgba(0, 0x8000_0000, vec![]).is_none());
    assert!(RgbaImage::from_rgba(2, 2, vec![0; 17]).is_none());

    let image = RgbaImage::from_rgba(1, 1, vec![1, 2, 3, 4]).unwrap();
    let mut canvas = Canvas::new(100, 100);
    canvas.draw_image(&image, i32::MAX, 0, 10, 10); // clamped to zero width
    canvas.draw_image(&image, i32::MAX - 3, 0, 10, 10);
    canvas.draw_round_rect(i32::MAX - 3, 0, 10, 10, 50);
    assert_eq!(canvas.commands.len(), 2);
    assert!(matches!(
        canvas.commands[0],
        DrawCommand::Image {
            x,
            w,
            h,
            ..
        } if x == i32::MAX - 3 && w == 3 && h == 10 && x.checked_add(w) == Some(i32::MAX)
    ));
    assert!(matches!(
        canvas.commands[1],
        DrawCommand::RoundRect {
            x,
            w,
            radius: 1,
            ..
        } if x == i32::MAX - 3 && w == 3 && x.checked_add(w) == Some(i32::MAX)
    ));
}


#[test]
fn rect_and_ellipse_destinations_normalize_overflow() {
    let mut canvas = Canvas::new(100, 100);
    canvas.draw_rect(i32::MAX - 3, i32::MIN, 10, i32::MAX);
    canvas.fill_ellipse(i32::MIN, i32::MAX - 2, i32::MAX, 10);
    canvas.fill_rect(0, 0, 0, 10);
    canvas.draw_ellipse(0, 0, 10, -1);
    assert_eq!(canvas.commands.len(), 2);
    match canvas.commands[0] {
        DrawCommand::Rect { x, y, w, h, fill } => {
            assert!(!fill);
            assert_eq!(x, i32::MAX - 3);
            assert_eq!(w, 3);
            assert_eq!(x.checked_add(w), Some(i32::MAX));
            assert_eq!(y, i32::MIN);
            assert_eq!(h, i32::MAX);
            assert!(y.checked_add(h).is_some());
        }
        ref other => panic!("expected rect, got {other:?}"),
    }
    match canvas.commands[1] {
        DrawCommand::Ellipse { x, y, w, h, fill } => {
            assert!(fill);
            assert_eq!(x, i32::MIN);
            assert_eq!(w, i32::MAX);
            assert!(x.checked_add(w).is_some());
            assert_eq!(y, i32::MAX - 2);
            assert_eq!(h, 2);
            assert_eq!(y.checked_add(h), Some(i32::MAX));
        }
        ref other => panic!("expected ellipse, got {other:?}"),
    }

    let mut zero_clip = Canvas::new(10, 10);
    zero_clip.push_clip(i32::MIN, i32::MIN, 0, 0);
    match zero_clip.commands[0] {
        DrawCommand::PushClip { x, y, w, h } => {
            assert_eq!((x, y, w, h), (i32::MIN, i32::MIN, 0, 0));
            assert!(x.checked_add(w).is_some());
            assert!(y.checked_add(h).is_some());
        }
        ref other => panic!("expected clip, got {other:?}"),
    }
}
