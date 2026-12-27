//! Native `UIToolbar` installation for `<ToolBar>` roots.
//!
//! The bar lives inside the root view controller's view, anchored at the top
//! or bottom of the safe area; `left` and `right` fall back to the top because
//! iOS toolbars are horizontal bars. [`super::toolbar_layout`] reserves the
//! bar's height from the main content view so rsfusion lays widgets out in the
//! remaining safe area.
//!
//! Labels and embedded icons (`crate::icon`) are drawn on custom `UIButton`
//! views carried by `UIBarButtonItem`s. Checkable entries keep a tinted filled
//! style, disabled entries disable the button, and every action fires
//! `Event::MenuAction` on the view root through [`super::ActionTarget`].

use objc2::rc::Retained;
use objc2::{sel, ClassType};
use objc2_foundation::NSArray;
use objc2_ui_kit::{
    NSDirectionalRectEdge, NSLineBreakMode, NSObjectUIAccessibility, UIBarButtonItem, UIButton,
    UIButtonConfiguration, UIButtonType, UIColor, UIControlEvents, UIImage, UIToolbar,
    UIToolbarAppearance, UIViewAutoresizing,
};

use super::super::support;
use super::super::IosBackend;
use super::{store_toolbar, ActionTarget, ToolbarPosition, ToolbarShortcut};
use crate::toolbar::ToolBarConfig;
use crate::tree::EltId;

/// Install (or replace) the toolbar for `root`.
pub(crate) fn install(backend: &mut IosBackend, root: EltId, config: &ToolBarConfig) {
    super::clear_toolbar();
    if config.hidden {
        super::shortcuts::refresh(backend);
        backend.refresh_content_layout(true);
        return;
    }
    let mtm = backend.mtm();
    let position = match config.position.trim().to_ascii_lowercase().as_str() {
        "bottom" => ToolbarPosition::Bottom,
        // iOS has no vertical toolbar; left and right fall back to the top.
        _ => ToolbarPosition::Top,
    };

    let mut items: Vec<Retained<UIBarButtonItem>> = Vec::new();
    let mut targets: Vec<Retained<ActionTarget>> = Vec::new();
    let mut shortcuts: Vec<ToolbarShortcut> = Vec::new();
    for item in &config.items {
        if item.separator {
            items.push(UIBarButtonItem::flexibleSpaceItem(mtm));
            continue;
        }
        let has_action = item.action.as_deref().is_some_and(|name| !name.is_empty());
        if item.label.is_empty()
            && !has_action
            && item.icon.is_none()
            && item.tooltip.is_none()
            && item.shortcut.is_none()
            && item.checked.is_none()
        {
            continue;
        }

        let checked = item.checked == Some(true);
        let button = UIButton::buttonWithType(UIButtonType::System, mtm);
        let config = if checked {
            UIButtonConfiguration::filledButtonConfiguration(mtm)
        } else {
            UIButtonConfiguration::plainButtonConfiguration(mtm)
        };
        config.setTitle(Some(&support::ns_string(&item.label)));
        config.setTitleLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        if let Some(name) = item.icon.as_deref().filter(|name| !name.is_empty()) {
            if let Some(bytes) = crate::icon::icon_bytes(name) {
                let data = objc2_foundation::NSData::with_bytes(bytes);
                if let Some(image) = UIImage::imageWithData(&data) {
                    config.setImage(Some(&image));
                    config.setImagePlacement(NSDirectionalRectEdge::Leading);
                    config.setImagePadding(4.0);
                }
            }
        }
        if checked {
            let tint = UIColor::tintColor().colorWithAlphaComponent(0.22);
            config.setBaseBackgroundColor(Some(&tint));
            // A filled configuration defaults to white text, which loses
            // contrast on the light/dark tinted background; use the dynamic
            // label color so checked items stay readable in both appearances.
            config.setBaseForegroundColor(Some(&UIColor::labelColor()));
        }
        button.setConfiguration(Some(&config));
        if let Some(tooltip) = item.tooltip.as_deref().filter(|tip| !tip.is_empty()) {
            button.setToolTip(Some(&support::ns_string(tooltip)));
            button.setAccessibilityHint(Some(&support::ns_string(tooltip)), mtm);
        }
        if !item.label.is_empty() {
            button.setAccessibilityLabel(Some(&support::ns_string(&item.label)), mtm);
        }
        // Custom-view bar items need an intrinsic frame; size to the label/icon
        // with a minimum touch target.
        let fitted = button.sizeThatFits(objc2_core_foundation::CGSize::new(10_000.0, 44.0));
        button.setFrame(objc2_core_foundation::CGRect::new(
            objc2_core_foundation::CGPoint::ZERO,
            objc2_core_foundation::CGSize::new(fitted.width.max(44.0).min(240.0), 36.0),
        ));
        let enabled = has_action && item.children.is_empty();
        button.setEnabled(enabled);

        if has_action && item.children.is_empty() {
            let action = item.action.clone().unwrap_or_default();
            if let Some(spec) = item
                .shortcut
                .as_deref()
                .and_then(super::shortcuts::parse_shortcut_spec)
            {
                shortcuts.push(ToolbarShortcut {
                    key: spec.0,
                    mods: spec.1,
                    root,
                    action: action.clone(),
                });
            }
            let target = ActionTarget::new(mtm, backend as *mut IosBackend, root, action);
            // SAFETY: the target is retained in the toolbar state and
            // implements `fire:` on the main thread.
            unsafe {
                button.addTarget_action_forControlEvents(
                    Some(&target),
                    sel!(fire:),
                    UIControlEvents::TouchUpInside,
                );
            }
            targets.push(target);
        }

        let bar_item = UIBarButtonItem::initWithCustomView(mtm.alloc(), &button);
        // SAFETY: inherited UIBarItem setter; `bar_item` is a valid bar item.
        bar_item.as_super().setEnabled(enabled);
        items.push(bar_item);
    }
    if items.is_empty() {
        super::shortcuts::refresh(backend);
        backend.refresh_content_layout(true);
        return;
    }

    let bar = UIToolbar::initWithFrame(
        mtm.alloc::<UIToolbar>(),
        objc2_core_foundation::CGRect::new(
            objc2_core_foundation::CGPoint::ZERO,
            objc2_core_foundation::CGSize::new(0.0, 0.0),
        ),
    );
    bar.setAutoresizingMask(UIViewAutoresizing::None);
    // Use an opaque system-background appearance instead of the default
    // translucent blur, which can sample the wallpaper/underlying content and
    // tint the whole bar unexpectedly in dark mode.
    let appearance = UIToolbarAppearance::new(mtm);
    appearance.configureWithOpaqueBackground();
    appearance.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
    appearance.setShadowColor(Some(&UIColor::separatorColor()));
    bar.setStandardAppearance(&appearance);
    bar.setCompactAppearance(Some(&appearance));
    bar.setScrollEdgeAppearance(Some(&appearance));
    bar.setTranslucent(false);
    bar.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
    bar.setOpaque(true);
    let array = NSArray::from_retained_slice(&items);
    bar.setItems(Some(&array));
    let Some(root_view) = backend.root_controller.view() else {
        super::shortcuts::refresh(backend);
        backend.refresh_content_layout(true);
        return;
    };
    // Keep the bar above the content view in z-order.
    store_toolbar(&root_view, bar, position, targets, shortcuts);
    super::shortcuts::refresh(backend);
    backend.refresh_content_layout(true);
}
