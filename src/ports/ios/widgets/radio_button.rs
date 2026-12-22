//! `<RadioButton>` — a `UIButton` with an SF Symbol radio indicator.
//!
//! Grouping is entirely model-driven, like the AppKit and Qt5 ports: clicking a
//! radio only reports `Event::Clicked`; the runner updates the shared model
//! field and the next update pass sets each member's `Checked` prop. The
//! indicator is `checkmark.circle.fill` when checked and `circle` otherwise,
//! using UIKit's built-in SF Symbols so no asset catalog is needed.

use std::cell::RefCell;
use std::collections::HashMap;

use super::super::{support, targets, IosBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::sel;
use objc2::MainThreadMarker;
use objc2_core_foundation::CGSize;
use objc2_ui_kit::{
    NSDirectionalEdgeInsets, UIButton, UIButtonConfiguration, UIButtonType, UIColor,
    UIControlEvents, UIImage, UIImageRenderingMode, UIView,
};

thread_local! {
    /// The checked state last sent by the model for each radio, kept so a
    /// later `Text` update can rebuild the symbol/title pair consistently.
    static CHECKED: RefCell<HashMap<EltId, bool>> = RefCell::new(HashMap::new());
}

fn is_checked(id: EltId) -> bool {
    CHECKED.with(|states| states.borrow().get(&id).copied().unwrap_or(false))
}

fn set_checked(id: EltId, checked: bool) {
    CHECKED.with(|states| {
        states.borrow_mut().insert(id, checked);
    });
}

pub(super) fn forget(id: EltId) {
    CHECKED.with(|states| {
        states.borrow_mut().remove(&id);
    });
}

pub(super) fn clear() {
    CHECKED.with(|states| states.borrow_mut().clear());
}

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    let mtm = backend.mtm();
    let button = UIButton::buttonWithType(UIButtonType::System, mtm);
    let config = UIButtonConfiguration::plainButtonConfiguration(mtm);
    config.setContentInsets(NSDirectionalEdgeInsets {
        top: 0.0,
        leading: 0.0,
        bottom: 0.0,
        trailing: 0.0,
    });
    config.setImagePadding(6.0);
    button.setConfiguration(Some(&config));
    button.setContentHorizontalAlignment(objc2_ui_kit::UIControlContentHorizontalAlignment::Left);
    refresh_button(mtm, &button, id, false, "");

    parent.addSubview(&button);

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

    Retained::into_super(Retained::into_super(button))
}

fn refresh_button(mtm: MainThreadMarker, button: &UIButton, id: EltId, checked: bool, text: &str) {
    let config = button
        .configuration()
        .unwrap_or_else(|| UIButtonConfiguration::plainButtonConfiguration(mtm));
    config.setTitle(Some(&support::ns_string(text)));
    let symbol = if checked {
        "checkmark.circle.fill"
    } else {
        "circle"
    };
    if let Some(image) = UIImage::systemImageNamed(&support::ns_string(symbol)) {
        // Keep the symbol as a template image backed by a dynamic system color
        // so a light/dark trait change updates it without rebuilding the button.
        let rendered = image.imageWithRenderingMode(UIImageRenderingMode::AlwaysTemplate);
        config.setImage(Some(&rendered));
    }
    config.setBaseForegroundColor(Some(&UIColor::labelColor()));
    button.setConfiguration(Some(&config));
    button.setSelected(checked);
    set_checked(id, checked);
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
            backend.texts.insert(id, text.clone());
            let checked = is_checked(id);
            refresh_button(backend.mtm(), button, id, checked, text);
            true
        }
        (PropKind::Checked, PropValue::Bool(checked)) => {
            let text = backend.texts.get(&id).cloned().unwrap_or_else(|| {
                button
                    .currentTitle()
                    .map(|title| title.to_string())
                    .unwrap_or_default()
            });
            refresh_button(backend.mtm(), button, id, *checked, &text);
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
