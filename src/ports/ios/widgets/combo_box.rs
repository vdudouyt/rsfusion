//! `<ComboBox>` — a native `UIButton` presenting a pull-down `UIMenu`.
//!
//! `Options` rebuilds the menu and selects the first entry, matching
//! `NSComboBox`'s `addItemsWithObjectValues:` behavior in the AppKit port.
//! `Text` chooses one of the listed items. A user selection updates the button
//! title and reports [`Event::TextChanged`] with the chosen string; programmatic
//! writes run inside the backend's echo guard.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;

use super::super::targets::{self, CallbackContext};
use super::super::{support, IosBackend};
use crate::tree::{EltId, Event};
use crate::types::{Color, PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_core_foundation::CGSize;
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol};
use objc2_ui_kit::{
    NSDirectionalRectEdge, UIAction, UIActionHandler, UIButton, UIButtonConfiguration,
    UIButtonConfigurationTitleAlignment, UIButtonType, UIColor,
    UIControlContentHorizontalAlignment, UIImage, UIMenu, UIMenuElement, UIView,
};

struct ComboState {
    options: Vec<String>,
    target: Option<Retained<ComboTarget>>,
}

impl Default for ComboState {
    fn default() -> Self {
        Self {
            options: Vec::new(),
            target: None,
        }
    }
}

thread_local! {
    /// Live options and callback target for each ComboBox node. The target is
    /// also retained by the backend; the clone here lets menu rebuilds capture
    /// it in their action blocks.
    static COMBO_BOXES: RefCell<HashMap<EltId, ComboState>> = RefCell::new(HashMap::new());
}

pub(super) fn forget(id: EltId) {
    COMBO_BOXES.with(|boxes| {
        boxes.borrow_mut().remove(&id);
    });
}

pub(super) fn clear() {
    COMBO_BOXES.with(|boxes| boxes.borrow_mut().clear());
}

struct ComboTargetIvars {
    context: CallbackContext,
    id: EltId,
}

define_class!(
    /// Callback target retained per ComboBox so its backend pointer is detached
    /// when the widget or backend goes away. Menu actions call the Rust helper
    /// below through a captured strong reference.
    // SAFETY: NSObject has no subclassing requirements, the class has no
    // `Drop`, and UIKit invokes menus on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ComboTargetIvars]
    struct ComboTarget;

    impl ComboTarget {}

    unsafe impl NSObjectProtocol for ComboTarget {}
);

impl ComboTarget {
    fn new(mtm: MainThreadMarker, backend: *mut IosBackend, id: EltId) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ComboTargetIvars {
            context: CallbackContext::new(backend),
            id,
        });
        unsafe { msg_send![super(this), init] }
    }

    fn set_backend(&self, backend: *mut IosBackend) {
        self.ivars().context.set(backend);
    }

    fn clear_backend(&self) {
        self.ivars().context.clear();
    }

    fn fire_text(&self, text: String) {
        let object = self as *const Self as usize;
        let id = self.ivars().id;
        self.ivars().context.with(|backend| {
            if backend.is_echoing() {
                return;
            }
            if let Some(view) = backend.widgets.get(&id).cloned() {
                if let Some(button) = view.downcast_ref::<UIButton>() {
                    set_title(button, &text);
                }
            }
            backend.texts.insert(id, text.clone());
            backend.fire_target_event(object, Event::TextChanged(text));
        });
    }
}

targets::impl_backend_callback!(ComboTarget);

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    forget(id);
    let mtm = backend.mtm();
    let button = UIButton::buttonWithType(UIButtonType::System, mtm);
    let config = UIButtonConfiguration::borderedButtonConfiguration(mtm);
    config.setTitle(Some(&support::ns_string("")));
    config.setTitleAlignment(UIButtonConfigurationTitleAlignment::Leading);
    if let Some(image) = UIImage::systemImageNamed(&support::ns_string("chevron.up.chevron.down")) {
        config.setImage(Some(&image));
        config.setImagePlacement(NSDirectionalRectEdge::Trailing);
        config.setImagePadding(6.0);
    }
    config.setBaseForegroundColor(Some(&UIColor::labelColor()));
    button.setConfiguration(Some(&config));
    button.setContentHorizontalAlignment(UIControlContentHorizontalAlignment::Leading);
    button.setShowsMenuAsPrimaryAction(true);
    button.setChangesSelectionAsPrimaryAction(false);

    let target = ComboTarget::new(mtm, backend as *mut IosBackend, id);
    backend.retain_target(id, target.clone());
    COMBO_BOXES.with(|boxes| {
        boxes.borrow_mut().insert(
            id,
            ComboState {
                options: Vec::new(),
                target: Some(target),
            },
        );
    });

    parent.addSubview(&button);
    Retained::into_super(Retained::into_super(button))
}

/// Update the button's title while preserving its current configuration.
fn set_title(button: &UIButton, text: &str) {
    let title = support::ns_string(text);
    if let Some(config) = button.configuration() {
        config.setTitle(Some(&title));
        button.setConfiguration(Some(&config));
    } else {
        button.setTitle_forState(Some(&title), objc2_ui_kit::UIControlState::Normal);
    }
}

/// Rebuild the pull-down menu, with one action per option. Selecting an action
/// captures a strong reference to the retained target and reports the item's
/// title through it.
fn rebuild_menu(
    mtm: MainThreadMarker,
    button: &UIButton,
    target: &ComboTarget,
    options: &[String],
) {
    if options.is_empty() {
        button.setMenu(None);
        return;
    }
    let mut elements: Vec<Retained<UIMenuElement>> = Vec::with_capacity(options.len());
    for option in options {
        let owned = target.retain();
        let text = option.clone();
        let block: block2::RcBlock<dyn Fn(NonNull<UIAction>)> =
            block2::RcBlock::new(move |_action: NonNull<UIAction>| {
                support::guard_callback(|| {
                    let target = &*owned;
                    target.fire_text(text.clone());
                });
            });
        let action = unsafe {
            UIAction::actionWithTitle_image_identifier_handler(
                &support::ns_string(option),
                None,
                None,
                block2::RcBlock::as_ptr(&block) as UIActionHandler,
                mtm,
            )
        };
        elements.push(Retained::into_super(action));
    }
    let array = NSArray::from_retained_slice(&elements);
    let menu = UIMenu::menuWithTitle_children(&support::ns_string(""), &array, mtm);
    button.setMenu(Some(&menu));
}

fn apply_config_color(button: &UIButton, fg: Option<Color>, bg: Option<Color>) -> bool {
    let Some(config) = button.configuration() else {
        return false;
    };
    if let Some(color) = fg {
        let ui_color = if color == Color::Inherit {
            UIColor::labelColor()
        } else {
            support::ui_color(color)
        };
        config.setBaseForegroundColor(Some(&ui_color));
    }
    if let Some(color) = bg {
        if color == Color::Inherit {
            config.setBaseBackgroundColor(None);
        } else {
            let ui_color = support::ui_color(color);
            config.setBaseBackgroundColor(Some(&ui_color));
        }
    }
    button.setConfiguration(Some(&config));
    true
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
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            view.setFrame(support::centered_frame(view, *rect));
            true
        }
        (PropKind::Options, PropValue::Options(options)) => {
            let target = COMBO_BOXES.with(|boxes| {
                let mut boxes = boxes.borrow_mut();
                let state = boxes.entry(id).or_default();
                state.options = options.clone();
                state.target.clone()
            });
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            if let Some(target) = target.as_deref() {
                rebuild_menu(backend.mtm(), button, target, options);
            }
            let title = options.first().map(String::as_str).unwrap_or("");
            set_title(button, title);
            backend.texts.insert(id, title.to_string());
            backend.suppress_echo = previous;
            true
        }
        (PropKind::Text, PropValue::Text(text)) => {
            let current = button
                .currentTitle()
                .map(|title| title.to_string())
                .unwrap_or_default();
            if current == *text {
                backend.texts.insert(id, text.clone());
                return true;
            }
            let known = COMBO_BOXES.with(|boxes| {
                boxes
                    .borrow()
                    .get(&id)
                    .is_some_and(|state| state.options.iter().any(|option| option == text))
            });
            // Like the AppKit port, a model value that is not one of the
            // options leaves the current selection alone.
            if !known {
                return true;
            }
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            set_title(button, text);
            backend.suppress_echo = previous;
            backend.texts.insert(id, text.clone());
            true
        }
        (PropKind::FgColor, PropValue::Color(color)) => {
            apply_config_color(button, Some(*color), None)
        }
        (PropKind::BgColor, PropValue::Color(color)) => {
            apply_config_color(button, None, Some(*color))
        }
        (PropKind::Enabled, PropValue::Bool(enabled)) => {
            button.setEnabled(*enabled);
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
    let natural_width = if size.width.is_finite() && size.width > 0.0 {
        size.width
    } else {
        100.0
    };
    let height = if size.height.is_finite() && size.height > 0.0 {
        size.height
    } else {
        22.0
    };
    let width = match what {
        QueryKind::SizeHint => natural_width.max(100.0),
        QueryKind::MinSizeHint => 40.0,
    };
    Some((width.round() as i32, height.round() as i32))
}
