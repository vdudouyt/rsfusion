//! `<Hyperlink>` — a plain `UIButton` with an underlined, link-colored title.
//!
//! Clicking reports `Event::Clicked`; the runner then opens `href=` unless the
//! template installed a callback. There is no field editor, matching AppKit's
//! custom hyperlink label.

use std::cell::RefCell;
use std::collections::HashMap;

use super::super::{support, targets, IosBackend};
use crate::tree::EltId;
use crate::types::{Color, PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{sel, AnyThread};
use objc2_core_foundation::CGSize;
use objc2_foundation::{NSAttributedString, NSMutableAttributedString, NSNumber, NSRange};
use objc2_ui_kit::{
    NSDirectionalEdgeInsets, NSFontAttributeName, NSForegroundColorAttributeName, NSUnderlineStyle,
    NSUnderlineStyleAttributeName, UIButton, UIButtonConfiguration, UIButtonType, UIColor,
    UIControlContentHorizontalAlignment, UIControlEvents, UIFont, UIView,
};

thread_local! {
    /// Explicit link colors from `fgcolor=`, per node. Removed on destroy.
    static FG_COLORS: RefCell<HashMap<EltId, Color>> = RefCell::new(HashMap::new());
}

pub(super) fn forget(id: EltId) {
    FG_COLORS.with(|colors| {
        colors.borrow_mut().remove(&id);
    });
}

pub(super) fn clear() {
    FG_COLORS.with(|colors| colors.borrow_mut().clear());
}

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    forget(id);
    let mtm = backend.mtm();
    let button = UIButton::buttonWithType(UIButtonType::System, mtm);
    let config = UIButtonConfiguration::plainButtonConfiguration(mtm);
    config.setContentInsets(NSDirectionalEdgeInsets {
        top: 0.0,
        leading: 0.0,
        bottom: 0.0,
        trailing: 0.0,
    });
    button.setConfiguration(Some(&config));
    button.setContentHorizontalAlignment(UIControlContentHorizontalAlignment::Left);

    let target = targets::ActionTarget::new(mtm, backend as *mut IosBackend);
    // SAFETY: `target` is retained by the backend for the widget's lifetime
    // and implements `tap:` on the main thread.
    unsafe {
        button.addTarget_action_forControlEvents(
            Some(&target),
            sel!(tap:),
            UIControlEvents::TouchUpInside,
        );
    }
    backend.retain_target(id, target);

    parent.addSubview(&button);
    Retained::into_super(Retained::into_super(button))
}

/// The label's attributed string: link-colored, underlined and carrying an
/// explicit system font so UIKit does not fall back to another size.
fn link_title(text: &str, color: &UIColor) -> Retained<NSAttributedString> {
    let string = support::ns_string(text);
    let attributed =
        NSMutableAttributedString::initWithString(NSMutableAttributedString::alloc(), &string);
    let length = attributed.length();
    if length > 0 {
        let range = NSRange::from(0..length);
        let underline = NSNumber::numberWithInteger(NSUnderlineStyle::Single.0);
        let font = UIFont::systemFontOfSize(17.0);
        // SAFETY: `as_object` only erases the static type for the duration of
        // the dictionary call; every retained value outlives the call.
        let color_object: &AnyObject = unsafe { support::as_object(color) };
        let underline_object: &AnyObject = unsafe { support::as_object(&*underline) };
        let font_object: &AnyObject = unsafe { support::as_object(&*font) };
        // SAFETY: main-thread UIKit attributed-string call with valid range and
        // attribute value types.
        unsafe {
            attributed.addAttribute_value_range(
                NSForegroundColorAttributeName,
                color_object,
                range,
            );
            attributed.addAttribute_value_range(
                NSUnderlineStyleAttributeName,
                underline_object,
                range,
            );
            attributed.addAttribute_value_range(NSFontAttributeName, font_object, range);
        }
    }
    Retained::into_super(attributed)
}

fn apply_title(button: &UIButton, text: &str, fg: Option<Color>) {
    let color = fg.map(support::ui_color).unwrap_or_else(UIColor::linkColor);
    let attributed = link_title(text, &color);
    if let Some(config) = button.configuration() {
        config.setAttributedTitle(Some(&attributed));
        config.setBaseForegroundColor(Some(&color));
        button.setConfiguration(Some(&config));
    } else {
        button.setAttributedTitle_forState(Some(&attributed), objc2_ui_kit::UIControlState::Normal);
    }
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
        (PropKind::Text, PropValue::Text(text)) => {
            let unchanged = backend.texts.get(&id) == Some(text);
            backend.texts.insert(id, text.clone());
            if unchanged {
                return true;
            }
            let color = FG_COLORS.with(|colors| colors.borrow().get(&id).copied());
            apply_title(button, text, color);
            true
        }
        (PropKind::Href, PropValue::Text(_)) => {
            // The runner reads `href` from the widget tree when a click fires;
            // the native button only needs the link appearance.
            true
        }
        (PropKind::FgColor, PropValue::Color(color)) => {
            let explicit = (*color != Color::Inherit).then_some(*color);
            FG_COLORS.with(|colors| {
                if let Some(color) = explicit {
                    colors.borrow_mut().insert(id, color);
                } else {
                    colors.borrow_mut().remove(&id);
                }
            });
            let text = backend.texts.get(&id).cloned().unwrap_or_else(|| {
                button
                    .currentTitle()
                    .map(|title| title.to_string())
                    .unwrap_or_default()
            });
            apply_title(button, &text, explicit);
            true
        }
        (PropKind::Align, PropValue::Text(align)) => {
            let horizontal = match align.trim().to_ascii_lowercase().as_str() {
                "center" | "centre" => UIControlContentHorizontalAlignment::Center,
                "right" | "end" => UIControlContentHorizontalAlignment::Right,
                _ => UIControlContentHorizontalAlignment::Left,
            };
            button.setContentHorizontalAlignment(horizontal);
            true
        }
        _ => false,
    }
}

pub(super) fn query(
    _backend: &IosBackend,
    _id: EltId,
    view: &UIView,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let button = view.downcast_ref::<UIButton>()?;
    let size = button.sizeThatFits(CGSize::new(10_000.0, 10_000.0));
    if size.width <= 0.0 || size.height <= 0.0 {
        return None;
    }
    let width = size.width.ceil() as i32;
    let height = size.height.ceil() as i32;
    Some(match what {
        QueryKind::SizeHint => (width, height),
        QueryKind::MinSizeHint => (width.min(80), height),
    })
}
