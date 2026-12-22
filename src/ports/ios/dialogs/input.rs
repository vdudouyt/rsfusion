//! Message boxes and the four one-line prompts.
//!
//! UIKit expresses these prompts with `UIAlertController`: alerts with OK or
//! OK+Cancel for messages and single-line text/number input, a text field for
//! editable item prompts, and an action sheet for fixed item lists. Every
//! action handler is a `block2::RcBlock` guarded by `catch_unwind`; it writes
//! its outcome into an `Rc<Cell<…>>` slot and sets the `done` flag that the
//! nested run loop waits on.
//!
//! `input_int` ignores its `step` argument: `UIAlertController` has no stepper
//! accessory, so the typed integer is parsed directly and clamped to
//! `min..=max` (the AppKit/Qt ports expose the stepper increment).

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::ClassType;
use objc2_ui_kit::{
    UIAlertAction, UIAlertActionStyle, UIAlertController, UIAlertControllerStyle, UIKeyboardType,
    UIReturnKeyType, UITextField, UITextInputTraits, UIViewController,
};

use super::super::{support, IosBackend};
use crate::ports::MsgBoxKind;

type ActionBlock = RcBlock<dyn Fn(NonNull<UIAlertAction>)>;

fn action_block(done: Rc<Cell<bool>>, body: impl Fn() + 'static) -> ActionBlock {
    RcBlock::new(move |_action: NonNull<UIAlertAction>| {
        let _ = crate::panic_guard::catch_handler(|| body());
        done.set(true);
    })
}

fn add_action(
    alert: &UIAlertController,
    title: &str,
    style: UIAlertActionStyle,
    block: &ActionBlock,
) {
    let action = UIAlertAction::actionWithTitle_style_handler(
        Some(&support::ns_string(title)),
        style,
        Some(block),
        objc2::MainThreadMarker::new().expect("dialogs run on the main thread"),
    );
    alert.addAction(&action);
}

fn present(
    backend: &mut IosBackend,
    alert: &UIAlertController,
    presenter: &UIViewController,
    done: Rc<Cell<bool>>,
) {
    let _ = backend;
    super::common::present_and_wait(presenter, alert.as_super(), done);
}

pub(super) fn msgbox(backend: &mut IosBackend, kind: MsgBoxKind, title: &str, msg: &str) {
    let Some(presenter) = backend.top_presenter() else {
        return;
    };
    let mtm = backend.mtm();
    let alert = UIAlertController::alertControllerWithTitle_message_preferredStyle(
        Some(&support::ns_string(title)),
        Some(&support::ns_string(msg)),
        UIAlertControllerStyle::Alert,
        mtm,
    );
    // UIKit alert controllers have no severity style; keep the title/message
    // mapping and the same OK confirmation as the AppKit port.
    let _ = kind;
    let done = Rc::new(Cell::new(false));
    let ok = action_block(Rc::clone(&done), || {});
    add_action(&alert, "OK", UIAlertActionStyle::Default, &ok);
    present(backend, &alert, &presenter, Rc::clone(&done));
    super::common::dismiss_controller(alert.as_super(), &presenter);
}

pub(super) fn confirm(backend: &mut IosBackend, title: &str, msg: &str) -> bool {
    let Some(presenter) = backend.top_presenter() else {
        return false;
    };
    let mtm = backend.mtm();
    let alert = UIAlertController::alertControllerWithTitle_message_preferredStyle(
        Some(&support::ns_string(title)),
        Some(&support::ns_string(msg)),
        UIAlertControllerStyle::Alert,
        mtm,
    );
    let done = Rc::new(Cell::new(false));
    let accepted = Rc::new(Cell::new(false));
    let ok_slot = Rc::clone(&accepted);
    let ok = action_block(Rc::clone(&done), move || ok_slot.set(true));
    let cancel = action_block(Rc::clone(&done), || {});
    add_action(&alert, "OK", UIAlertActionStyle::Default, &ok);
    add_action(&alert, "Cancel", UIAlertActionStyle::Cancel, &cancel);
    present(backend, &alert, &presenter, Rc::clone(&done));
    super::common::dismiss_controller(alert.as_super(), &presenter);
    accepted.get()
}

fn prompt(mtm: objc2::MainThreadMarker, title: &str, label: &str) -> Retained<UIAlertController> {
    UIAlertController::alertControllerWithTitle_message_preferredStyle(
        Some(&support::ns_string(title)),
        (!label.is_empty())
            .then(|| support::ns_string(label))
            .as_deref(),
        UIAlertControllerStyle::Alert,
        mtm,
    )
}

fn add_field(alert: &UIAlertController) -> Option<Retained<UITextField>> {
    let configure: RcBlock<dyn Fn(NonNull<UITextField>)> =
        RcBlock::new(|_field: NonNull<UITextField>| {});
    alert.addTextFieldWithConfigurationHandler(Some(&configure));
    alert
        .textFields()
        .and_then(|fields| (fields.count() > 0).then(|| fields.objectAtIndex(0)))
}

pub(super) fn text(
    backend: &mut IosBackend,
    title: &str,
    label: &str,
    initial: &str,
    password: bool,
) -> Option<String> {
    let Some(presenter) = backend.top_presenter() else {
        return None;
    };
    let mtm = backend.mtm();
    let alert = prompt(mtm, title, label);
    let field = add_field(&alert)?;
    field.setText(Some(&support::ns_string(initial)));
    UITextInputTraits::setSecureTextEntry(&*field, password);
    UITextInputTraits::setReturnKeyType(&*field, UIReturnKeyType::Done);

    let done = Rc::new(Cell::new(false));
    let result: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let field_for_ok = field.clone();
    let result_for_ok = Rc::clone(&result);
    let ok = action_block(Rc::clone(&done), move || {
        let text = field_for_ok
            .text()
            .map(|value| value.to_string())
            .unwrap_or_default();
        *result_for_ok.borrow_mut() = Some(text);
    });
    let cancel = action_block(Rc::clone(&done), || {});
    add_action(&alert, "OK", UIAlertActionStyle::Default, &ok);
    add_action(&alert, "Cancel", UIAlertActionStyle::Cancel, &cancel);
    present(backend, &alert, &presenter, Rc::clone(&done));
    super::common::dismiss_controller(alert.as_super(), &presenter);
    let value = result.borrow_mut().take();
    value
}

/// Single-field integer prompt. The alert has no stepper accessory, so `step`
/// is intentionally ignored; the entered value is parsed and clamped to
/// `min..=max`.
pub(super) fn int(
    backend: &mut IosBackend,
    title: &str,
    label: &str,
    initial: i64,
    min: i64,
    max: i64,
    step: i64,
) -> Option<i64> {
    // UIAlertController has no stepper; `step` only affects native stepper
    // increments in the AppKit/Qt ports.
    let _ = step;
    let Some(presenter) = backend.top_presenter() else {
        return None;
    };
    let mtm = backend.mtm();
    let alert = prompt(mtm, title, label);
    let field = add_field(&alert)?;
    field.setText(Some(&support::ns_string(&initial.to_string())));
    UITextInputTraits::setKeyboardType(&*field, UIKeyboardType::NumbersAndPunctuation);
    UITextInputTraits::setReturnKeyType(&*field, UIReturnKeyType::Done);

    let done = Rc::new(Cell::new(false));
    let result = Rc::new(Cell::new(None));
    let field_for_ok = field.clone();
    let result_for_ok = Rc::clone(&result);
    let ok = action_block(Rc::clone(&done), move || {
        let entered = field_for_ok
            .text()
            .map(|value| value.to_string())
            .unwrap_or_default()
            .trim()
            .parse::<i64>()
            .unwrap_or(initial);
        result_for_ok.set(Some(clamp_i64(entered, min, max)));
    });
    let cancel = action_block(Rc::clone(&done), || {});
    add_action(&alert, "OK", UIAlertActionStyle::Default, &ok);
    add_action(&alert, "Cancel", UIAlertActionStyle::Cancel, &cancel);
    present(backend, &alert, &presenter, Rc::clone(&done));
    super::common::dismiss_controller(alert.as_super(), &presenter);
    result.get()
}

pub(super) fn double(
    backend: &mut IosBackend,
    title: &str,
    label: &str,
    initial: f64,
    min: f64,
    max: f64,
    decimals: i32,
) -> Option<f64> {
    let Some(presenter) = backend.top_presenter() else {
        return None;
    };
    let mtm = backend.mtm();
    let alert = prompt(mtm, title, label);
    let field = add_field(&alert)?;
    let text = format!("{:.*}", decimals.max(0) as usize, initial);
    field.setText(Some(&support::ns_string(&text)));
    UITextInputTraits::setKeyboardType(&*field, UIKeyboardType::NumbersAndPunctuation);
    UITextInputTraits::setReturnKeyType(&*field, UIReturnKeyType::Done);

    let done = Rc::new(Cell::new(false));
    let result = Rc::new(Cell::new(None));
    let field_for_ok = field.clone();
    let result_for_ok = Rc::clone(&result);
    let ok = action_block(Rc::clone(&done), move || {
        let entered = field_for_ok
            .text()
            .map(|value| value.to_string())
            .unwrap_or_default()
            .trim()
            .parse::<f64>()
            .unwrap_or(initial);
        let entered = if entered.is_finite() {
            entered
        } else {
            initial
        };
        result_for_ok.set(Some(clamp_f64(entered, min, max)));
    });
    let cancel = action_block(Rc::clone(&done), || {});
    add_action(&alert, "OK", UIAlertActionStyle::Default, &ok);
    add_action(&alert, "Cancel", UIAlertActionStyle::Cancel, &cancel);
    present(backend, &alert, &presenter, Rc::clone(&done));
    super::common::dismiss_controller(alert.as_super(), &presenter);
    result.get()
}

pub(super) fn item(
    backend: &mut IosBackend,
    title: &str,
    label: &str,
    items: &[String],
    current: usize,
    editable: bool,
) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    let Some(presenter) = backend.top_presenter() else {
        return None;
    };
    let mtm = backend.mtm();
    if editable {
        let alert = prompt(mtm, title, label);
        let field = add_field(&alert)?;
        let initial = items.get(current).map_or("", String::as_str);
        field.setText(Some(&support::ns_string(initial)));
        UITextInputTraits::setReturnKeyType(&*field, UIReturnKeyType::Done);
        let done = Rc::new(Cell::new(false));
        let result = Rc::new(Cell::new(None));
        let items_for_ok = items.to_vec();
        let field_for_ok = field.clone();
        let result_for_ok = Rc::clone(&result);
        let ok = action_block(Rc::clone(&done), move || {
            let chosen = field_for_ok
                .text()
                .map(|value| value.to_string())
                .unwrap_or_default();
            // Match AppKit/Qt: an arbitrary typed value maps back onto
            // `current`, because the public API only returns an index.
            let index = items_for_ok
                .iter()
                .position(|item| item == &chosen)
                .unwrap_or(current);
            result_for_ok.set(Some(index));
        });
        let cancel = action_block(Rc::clone(&done), || {});
        add_action(&alert, "OK", UIAlertActionStyle::Default, &ok);
        add_action(&alert, "Cancel", UIAlertActionStyle::Cancel, &cancel);
        present(backend, &alert, &presenter, Rc::clone(&done));
        super::common::dismiss_controller(alert.as_super(), &presenter);
        return result.get();
    }

    let alert = UIAlertController::alertControllerWithTitle_message_preferredStyle(
        Some(&support::ns_string(title)),
        (!label.is_empty())
            .then(|| support::ns_string(label))
            .as_deref(),
        UIAlertControllerStyle::ActionSheet,
        mtm,
    );
    super::common::anchor_popover(&alert, &presenter);
    let done = Rc::new(Cell::new(false));
    let result = Rc::new(Cell::new(None));
    let mut handlers: Vec<ActionBlock> = Vec::with_capacity(items.len() + 1);
    for (index, item) in items.iter().enumerate() {
        let title = if index == current {
            format!("✓ {item}")
        } else {
            item.clone()
        };
        let result_slot = Rc::clone(&result);
        let block = action_block(Rc::clone(&done), move || {
            result_slot.set(Some(index));
        });
        add_action(&alert, &title, UIAlertActionStyle::Default, &block);
        handlers.push(block);
    }
    let cancel = action_block(Rc::clone(&done), || {});
    add_action(&alert, "Cancel", UIAlertActionStyle::Cancel, &cancel);
    handlers.push(cancel);
    present(backend, &alert, &presenter, Rc::clone(&done));
    super::common::dismiss_controller(alert.as_super(), &presenter);
    let chosen = result.get();
    // Keep the handlers alive until after the spin loop; UIKit copies them,
    // but holding the vector removes any doubt about early release.
    drop(handlers);
    chosen
}

fn clamp_i64(value: i64, min: i64, max: i64) -> i64 {
    if min <= max {
        value.clamp(min, max)
    } else {
        value
    }
}

fn clamp_f64(value: f64, min: f64, max: f64) -> f64 {
    if min.is_finite() && max.is_finite() && min <= max {
        value.clamp(min, max)
    } else {
        value
    }
}
