//! `#[prop(state)]` custom-widget attributes receive shared controller values
//! through `attr="{{ field }}"` in XML.

use rsfusion::canvas::{Canvas, SelfDrawn};
use rsfusion::core::Widget;
use rsfusion::decl::FromAttrs;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default, Widget)]
#[widget(draw)]
struct Stateful {
    #[prop(state)]
    shared: Rc<RefCell<u32>>,
    #[prop]
    label: String,
}

impl SelfDrawn for Stateful {
    fn size(&self) -> (i32, i32) {
        (10, 10)
    }

    fn draw(&mut self, _canvas: &mut Canvas) {}
}

#[test]
fn state_prop_clones_matching_controller_field() {
    let mut widget = Stateful::from_attrs(&[("label", "hello")]);
    assert_eq!(widget.label, "hello");
    assert!(Stateful::STATE_PROP_NAMES.contains(&"shared"));

    let shared = Rc::new(RefCell::new(7));
    assert!(widget.set_state_attr("shared", &shared));
    assert!(Rc::ptr_eq(&widget.shared, &shared));
    assert_eq!(*widget.shared.borrow(), 7);

    // Wrong value type and unknown names are rejected, not silently assigned.
    assert!(!widget.set_state_attr("shared", &5u32));
    assert!(!widget.set_state_attr("label", &"x".to_string()));
}
