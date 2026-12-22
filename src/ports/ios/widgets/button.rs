//! `<Button>` — a contemporary `UIButton` using a filled system configuration.
//!
//! The target/action pair is retained by the backend because `UIControl`'s
//! target property is unretained. Icon, icon size, flat and down props rebuild
//! the configuration from a small per-button side table; `default` is accepted
//! as a no-op because iOS has no dialog-default button styling (the hardware
//! Enter key is handled through shortcuts).

use std::cell::RefCell;
use std::collections::HashMap;

use super::super::{support, targets, IosBackend};
use crate::tree::EltId;
use crate::types::{Color, PropKind, PropValue};
use objc2::rc::Retained;
use objc2::sel;
use objc2::MainThreadMarker;
use objc2_foundation::NSData;
use objc2_ui_kit::{
    NSDirectionalRectEdge, NSLineBreakMode, UIButton, UIButtonConfiguration, UIButtonType,
    UIControlEvents, UIControlState, UIImage, UIView,
};

#[derive(Clone, Default)]
struct ButtonStyle {
    icon: Option<String>,
    icon_size: i32,
    flat: bool,
    down: bool,
    fg: Option<Color>,
}

thread_local! {
    static BUTTONS: RefCell<HashMap<EltId, ButtonStyle>> = RefCell::new(HashMap::new());
}

pub(super) fn forget(id: EltId) {
    BUTTONS.with(|buttons| {
        buttons.borrow_mut().remove(&id);
    });
}

pub(super) fn clear() {
    BUTTONS.with(|buttons| buttons.borrow_mut().clear());
}

fn style_of(id: EltId) -> ButtonStyle {
    BUTTONS.with(|buttons| buttons.borrow().get(&id).cloned().unwrap_or_default())
}

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    forget(id);
    let mtm = backend.mtm();
    let button = UIButton::buttonWithType(UIButtonType::System, mtm);
    let config = UIButtonConfiguration::filledButtonConfiguration(mtm);
    configure_title(&config, "");
    button.setConfiguration(Some(&config));
    parent.addSubview(&button);

    let target = targets::ActionTarget::new(mtm, backend as *mut IosBackend);
    // SAFETY: `target` is retained by the backend for the lifetime of the
    // button and implements the `tap:` selector on the main thread.
    unsafe {
        button.addTarget_action_forControlEvents(
            Some(&target),
            sel!(tap:),
            UIControlEvents::TouchUpInside,
        );
    }
    backend.retain_target(id, target);
    BUTTONS.with(|buttons| {
        buttons.borrow_mut().insert(id, ButtonStyle::default());
    });

    Retained::into_super(Retained::into_super(button))
}

/// Keep button titles single-line and tail-truncated; the layout passes the
/// full measured width including slack so normal titles never truncate.
pub(crate) fn configure_title(config: &UIButtonConfiguration, text: &str) {
    config.setTitle(Some(&support::ns_string(text)));
    config.setTitleLineBreakMode(NSLineBreakMode::ByTruncatingTail);
}

/// Replace the button's title, keeping the configuration-based styling.
pub(crate) fn set_title(button: &UIButton, text: &str) {
    let title = support::ns_string(text);
    if let Some(config) = button.configuration() {
        configure_title(&config, text);
        button.setConfiguration(Some(&config));
    } else {
        button.setTitle_forState(Some(&title), UIControlState::Normal);
    }
}

fn icon_image(mtm: MainThreadMarker, name: &str, size: i32) -> Option<Retained<UIImage>> {
    let bytes = crate::icon::icon_bytes(name)?;
    let data = NSData::with_bytes(bytes);
    if size > 0 {
        if let Some((width, height)) = support::png_pixels(bytes) {
            let scale = width.max(height).max(1) as f64 / size.max(1) as f64;
            // SAFETY: main-thread UIKit constructor with valid PNG data.
            return UIImage::initWithData_scale(mtm.alloc::<UIImage>(), &data, scale);
        }
    }
    // SAFETY: main-thread UIKit constructor with valid PNG data.
    UIImage::initWithData(mtm.alloc::<UIImage>(), &data)
}

fn refresh(backend: &IosBackend, id: EltId, button: &UIButton) {
    let style = style_of(id);
    let mtm = backend.mtm();
    let config = if style.flat {
        UIButtonConfiguration::plainButtonConfiguration(mtm)
    } else {
        UIButtonConfiguration::filledButtonConfiguration(mtm)
    };
    let title = backend.texts.get(&id).cloned().unwrap_or_else(|| {
        button
            .currentTitle()
            .map(|title| title.to_string())
            .unwrap_or_default()
    });
    configure_title(&config, &title);
    if let Some(color) = style.fg {
        config.setBaseForegroundColor(Some(&support::ui_color(color)));
    }
    if let Some(name) = style.icon.as_deref() {
        if let Some(image) = icon_image(mtm, name, style.icon_size) {
            config.setImage(Some(&image));
            config.setImagePlacement(NSDirectionalRectEdge::Leading);
            config.setImagePadding(4.0);
        }
    }
    button.setConfiguration(Some(&config));
    button.setSelected(style.down);
}

pub(super) fn apply(
    backend: &mut IosBackend,
    id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(button) = view.downcast_ref::<UIButton>() else {
        return false;
    };
    match (prop, value) {
        (PropKind::FgColor, PropValue::Color(color)) => {
            let fg = (*color != Color::Inherit).then_some(*color);
            BUTTONS.with(|buttons| {
                if let Some(style) = buttons.borrow_mut().get_mut(&id) {
                    style.fg = fg;
                }
            });
            refresh(backend, id, button);
            true
        }
        (PropKind::Icon, PropValue::Text(name)) => {
            if crate::icon::icon_bytes(name).is_some() {
                BUTTONS.with(|buttons| {
                    if let Some(style) = buttons.borrow_mut().get_mut(&id) {
                        style.icon = Some(name.clone());
                    }
                });
                refresh(backend, id, button);
            }
            true
        }
        (PropKind::IconSize, PropValue::Int(size)) => {
            let size = (*size).clamp(0, i32::MAX as i64) as i32;
            BUTTONS.with(|buttons| {
                if let Some(style) = buttons.borrow_mut().get_mut(&id) {
                    style.icon_size = size;
                }
            });
            refresh(backend, id, button);
            true
        }
        (PropKind::Flat, PropValue::Bool(flat)) => {
            BUTTONS.with(|buttons| {
                if let Some(style) = buttons.borrow_mut().get_mut(&id) {
                    style.flat = *flat;
                }
            });
            refresh(backend, id, button);
            true
        }
        (PropKind::Down, PropValue::Bool(down)) => {
            BUTTONS.with(|buttons| {
                if let Some(style) = buttons.borrow_mut().get_mut(&id) {
                    style.down = *down;
                }
            });
            button.setSelected(*down);
            true
        }
        // iOS has no dialog-default button styling; accept the prop without
        // creating a fake native state.
        (PropKind::Default, PropValue::Bool(_)) => true,
        _ => false,
    }
}
