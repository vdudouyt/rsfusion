//! `<Button>` — a contemporary `UIButton` using a filled system configuration.
//!
//! The target/action pair is retained by the backend because `UIControl`'s
//! target property is unretained.

use super::super::{support, targets, IosBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2::sel;
use objc2_ui_kit::{
    UIButton, UIButtonConfiguration, UIButtonType, UIControlEvents, UIControlState, UIView,
};

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    let mtm = backend.mtm();
    let button = UIButton::buttonWithType(UIButtonType::System, mtm);
    let config = UIButtonConfiguration::filledButtonConfiguration(mtm);
    config.setTitle(Some(&support::ns_string("")));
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

    Retained::into_super(Retained::into_super(button))
}

/// Replace the button's title, keeping the configuration-based styling.
pub(crate) fn set_title(button: &UIButton, text: &str) {
    let title = support::ns_string(text);
    if let Some(config) = button.configuration() {
        config.setTitle(Some(&title));
        button.setConfiguration(Some(&config));
    } else {
        button.setTitle_forState(Some(&title), UIControlState::Normal);
    }
}

pub(super) fn apply(
    _backend: &mut IosBackend,
    _id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(button) = view.downcast_ref::<UIButton>() else {
        return false;
    };
    match (prop, value) {
        (PropKind::FgColor, PropValue::Color(color)) => {
            let ui_color = if *color == crate::types::Color::Inherit {
                None
            } else {
                Some(support::ui_color(*color))
            };
            if let Some(config) = button.configuration() {
                config.setBaseForegroundColor(ui_color.as_deref());
                button.setConfiguration(Some(&config));
            } else {
                button.setTitleColor_forState(ui_color.as_deref(), UIControlState::Normal);
            }
            true
        }
        _ => false,
    }
}
