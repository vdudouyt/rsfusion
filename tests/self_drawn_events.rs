//! Typed `#[event]` callbacks on self-drawn widgets are wired from XML, carry
//! typed payloads, and dispatch through the tree's deferred FIFO queue.

use rsfusion::canvas::{Canvas, SelfDrawn};
use rsfusion::core::{EventCallback, EventQueue, Scalar, View, Widget};
use rsfusion::decl::{Declarative, FromAttrs};
use rsfusion::input::{InputEvent, KeyEvent, MouseButton};
use rsfusion::ports::dummy::DummyBackend;
use rsfusion::runner::{event_public, flush_view_public, run_with, IntoView};
use rsfusion::shortcut::Key;
use rsfusion::tree::{EltId, Event, WidgetKind, WidgetTree};
use rsfusion::types::{PropKind, PropValue};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Eq)]
enum TestAction {
    Value(i32),
    Named { id: u32, label: String },
    Drawn,
    Mouse,
    Tick,
}

#[derive(Default, Widget)]
#[widget(draw)]
struct EventWidget {
    #[event]
    onaction: EventCallback<TestAction>,
    #[prop]
    behavior: String,
    #[prop]
    on_color: String,
    #[prop(state)]
    log: Rc<RefCell<Vec<String>>>,
    #[prop(state)]
    gate: Rc<RefCell<bool>>,
    drawn: bool,
    sized: Cell<bool>,
}

impl EventWidget {
    fn note(&self, entry: &str) {
        self.log.borrow_mut().push(entry.to_string());
    }
}

impl SelfDrawn for EventWidget {
    fn size(&self) -> (i32, i32) {
        if self.behavior == "size-once" && !self.sized.replace(true) {
            self.onaction.emit(TestAction::Value(9));
        }
        (120, 40)
    }

    fn draw(&mut self, _canvas: &mut Canvas) {
        match self.behavior.as_str() {
            "draw-once" if !self.drawn => {
                self.drawn = true;
                self.note("draw-before");
                self.onaction.emit(TestAction::Drawn);
                self.note("draw-after");
            }
            "draw-always" => {
                self.onaction.emit(TestAction::Tick);
            }
            "draw-gated" => {
                self.note("draw");
                if *self.gate.borrow() {
                    self.onaction.emit(TestAction::Drawn);
                }
            }
            _ => {}
        }
    }

    fn on_key(&mut self, event: &KeyEvent) -> bool {
        match event.key {
            Key::Char('f') => {
                self.note("hook-before");
                self.onaction.emit(TestAction::Value(1));
                self.onaction.emit(TestAction::Value(2));
                self.onaction.emit(TestAction::Value(3));
                self.note("hook-after");
                true
            }
            Key::Char('d') => {
                self.onaction.emit(TestAction::Named {
                    id: 7,
                    label: self.on_color.clone(),
                });
                true
            }
            _ => false,
        }
    }

    fn on_mouse_down(&mut self, _x: i32, _y: i32) {
        self.note("mouse-before");
        self.onaction.emit(TestAction::Mouse);
        self.note("mouse-after");
    }
}

#[derive(Default, View)]
#[view(path = "self_drawn_events.xml")]
struct EventApp {
    bound: Scalar<String>,
    show: Scalar<bool>,
    log: Rc<RefCell<Vec<String>>>,
    seen: Vec<TestAction>,
}

impl EventApp {
    fn on_action(&mut self, action: TestAction) {
        self.log.borrow_mut().push(format!("handler:{action:?}"));
        self.seen.push(action.clone());
        self.bound.set(format!("{action:?}"));
        self.show.set(true);
    }
}

#[derive(Default, View)]
#[view(path = "self_drawn_draw_event.xml")]
struct DrawApp {
    bound: Scalar<String>,
    log: Rc<RefCell<Vec<String>>>,
    seen: Vec<TestAction>,
}

impl DrawApp {
    fn on_action(&mut self, action: TestAction) {
        self.log.borrow_mut().push(format!("handler:{action:?}"));
        self.seen.push(action.clone());
        self.bound.set(format!("{action:?}"));
    }
}

#[derive(Default, View)]
#[view(path = "self_drawn_event_loop.xml")]
struct LoopApp {
    bound: Scalar<String>,
    log: Rc<RefCell<Vec<String>>>,
    ticks: Scalar<i32>,
}

impl LoopApp {
    fn on_action(&mut self, action: TestAction) {
        if action == TestAction::Tick {
            let value = *self.ticks.get() + 1;
            self.ticks.set(value);
            self.bound.set(format!("tick {value}"));
        }
    }
}

#[derive(Default, View)]
#[view(path = "self_drawn_gate_event.xml")]
struct GateApp {
    bound: Scalar<String>,
    log: Rc<RefCell<Vec<String>>>,
    gate: Rc<RefCell<bool>>,
    seen: Vec<TestAction>,
}

impl GateApp {
    fn on_action(&mut self, action: TestAction) {
        self.log.borrow_mut().push(format!("handler:{action:?}"));
        self.seen.push(action);
        *self.gate.borrow_mut() = false;
        self.bound.set("handled".into());
    }
}

#[derive(Default, View)]
#[view(path = "self_drawn_dialog_event.xml")]
struct DialogEventApp {
    bound: Scalar<String>,
    log: Rc<RefCell<Vec<String>>>,
    seen: Vec<TestAction>,
}

impl DialogEventApp {
    fn on_action(&mut self, action: TestAction) {
        self.log.borrow_mut().push(format!("handler:{action:?}"));
        self.seen.push(action.clone());
        self.bound.set(format!("{action:?}"));
    }
}

fn nodes_of(tree: &WidgetTree, kind: WidgetKind) -> Vec<EltId> {
    tree.all_nodes()
        .into_iter()
        .filter(|id| tree.node(*id).kind == kind)
        .collect()
}

fn only_widget(tree: &WidgetTree) -> EltId {
    let widgets = nodes_of(tree, WidgetKind::SelfDrawn);
    assert_eq!(widgets.len(), 1, "expected one self-drawn widget");
    widgets[0]
}

fn text_nodes(tree: &WidgetTree) -> Vec<EltId> {
    nodes_of(tree, WidgetKind::Text)
}

fn key_event(ch: char) -> Event {
    Event::Input(InputEvent::Key(KeyEvent::new(Key::Char(ch))))
}

#[test]
fn event_fields_are_not_literal_or_state_props() {
    assert!(EventWidget::EVENT_NAMES.contains(&"onaction"));
    assert!(!EventWidget::STATE_PROP_NAMES.contains(&"onaction"));
    let widget = EventWidget::from_attrs(&[("onaction", "ignored"), ("behavior", "input")]);
    assert_eq!(widget.behavior, "input");
    assert!(!widget.onaction.is_set());
}

#[test]
fn callback_created_during_build_does_not_capture_a_queue() {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let stored = Rc::new(RefCell::new(None));
    let calls_for_build = Rc::clone(&calls);
    let stored_for_build = Rc::clone(&stored);
    let view = Declarative::new((), move |ui| {
        let calls = Rc::clone(&calls_for_build);
        let callback = EventCallback::<i32>::new(move |value| calls.borrow_mut().push(value));
        *stored_for_build.borrow_mut() = Some(callback);
        ui.window().with(|_| {});
    });
    run_with(view, DummyBackend::new());
    let callback = stored.borrow_mut().take().expect("callback built");
    // The run and its tree are gone. The callback must deliver directly rather
    // than pushing into the build-time tree queue.
    callback.emit(42);
    assert_eq!(*calls.borrow(), vec![42]);
    callback.emit(43);
    assert_eq!(*calls.borrow(), vec![42, 43]);
}

#[test]
fn bind_uses_a_live_tree_queue_and_falls_back_after_the_tree_dies() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let stored = Rc::new(RefCell::new(None));
    let seen_for_build = Rc::clone(&seen);
    let stored_for_build = Rc::clone(&stored);
    let mut view = Declarative::new((), move |ui| {
        let mut callback = EventCallback::<TestAction>::default();
        callback.bind(Rc::clone(&seen_for_build), |log, action: TestAction| {
            log.push(action)
        });
        *stored_for_build.borrow_mut() = Some(callback);
        ui.window().with(|_| {});
    });
    let mut tree = view.view();
    let mut backend = DummyBackend::new();
    flush_view_public(&mut view, &mut tree, &mut backend);

    let callback = stored.borrow_mut().take().expect("bound callback");
    callback.emit(TestAction::Mouse);
    assert!(
        seen.borrow().is_empty(),
        "a live bound tree queue must defer delivery"
    );
    flush_view_public(&mut view, &mut tree, &mut backend);
    assert_eq!(*seen.borrow(), vec![TestAction::Mouse]);

    drop(tree);
    drop(view);
    callback.emit(TestAction::Value(9));
    assert_eq!(
        *seen.borrow(),
        vec![TestAction::Mouse, TestAction::Value(9)],
        "a callback whose tree queue died must deliver, not enqueue into it"
    );
}

#[test]
fn bind_replaces_or_clears_a_previous_queue_binding() {
    let old_queue = EventQueue::new();
    let old_state = Rc::new(RefCell::new(Vec::new()));
    let new_state = Rc::new(RefCell::new(Vec::new()));
    let mut callback = EventCallback::<i32>::default();
    callback.bind_with_queue(
        old_queue.clone(),
        Rc::clone(&old_state),
        |log, value| log.push(value),
    );
    // Outside any active guard, bind must clear the explicit binding.
    callback.bind(Rc::clone(&new_state), |log, value| log.push(value));
    callback.emit(7);
    assert_eq!(*new_state.borrow(), vec![7]);
    assert!(old_state.borrow().is_empty());
    assert!(old_queue.is_empty(), "old queue must not receive the event");
}

#[test]
fn xml_wires_typed_payload_and_flushes_native_bindings_and_conditions() {
    let mut view = IntoView::into_view(EventApp::default());
    let mut tree = view.view();
    let mut backend = DummyBackend::new();
    flush_view_public(&mut view, &mut tree, &mut backend);

    let widget = only_widget(&tree);
    let bound_id = text_nodes(&tree)[0];
    let conditional = text_nodes(&tree)[1];
    assert_eq!(
        tree.node(conditional).get_prop(PropKind::Visible),
        Some(&PropValue::Bool(false))
    );

    event_public(&mut view, &mut tree, widget, key_event('d'));
    // Emitting from a hook only queues; the controller has not run yet.
    assert!(view.state().seen.is_empty());
    assert_eq!(*view.state().show.get(), false);

    flush_view_public(&mut view, &mut tree, &mut backend);
    let expected_action = TestAction::Named {
        id: 7,
        label: "#ff0000".to_string(),
    };
    let expected_text = format!("{expected_action:?}");
    assert_eq!(view.state().seen, vec![expected_action]);
    assert_eq!(*view.state().bound.get(), expected_text);
    assert_eq!(*view.state().show.get(), true);
    assert_eq!(
        tree.node(bound_id).get_prop(PropKind::Text),
        Some(&PropValue::Text(expected_text.clone()))
    );
    assert_eq!(
        backend.prop_value(bound_id, PropKind::Text),
        Some(&PropValue::Text(expected_text))
    );
    assert_eq!(
        tree.node(conditional).get_prop(PropKind::Visible),
        Some(&PropValue::Bool(true))
    );
    assert_eq!(
        backend.prop_value(conditional, PropKind::Visible),
        Some(&PropValue::Bool(true))
    );
}

#[test]
fn key_hook_delivers_multiple_events_fifo_and_deferred() {
    let mut view = IntoView::into_view(EventApp::default());
    let mut tree = view.view();
    let mut backend = DummyBackend::new();
    flush_view_public(&mut view, &mut tree, &mut backend);
    let widget = only_widget(&tree);

    event_public(&mut view, &mut tree, widget, key_event('f'));
    assert!(view.state().seen.is_empty());
    assert_eq!(
        *view.state().log.borrow(),
        vec!["hook-before".to_string(), "hook-after".to_string()]
    );

    flush_view_public(&mut view, &mut tree, &mut backend);
    assert_eq!(
        view.state().seen,
        vec![
            TestAction::Value(1),
            TestAction::Value(2),
            TestAction::Value(3),
        ]
    );
    assert_eq!(
        *view.state().log.borrow(),
        vec![
            "hook-before".to_string(),
            "hook-after".to_string(),
            "handler:Value(1)".to_string(),
            "handler:Value(2)".to_string(),
            "handler:Value(3)".to_string(),
        ]
    );
}

#[test]
fn mouse_hook_event_is_deferred_until_flush() {
    let mut view = IntoView::into_view(EventApp::default());
    let mut tree = view.view();
    let mut backend = DummyBackend::new();
    flush_view_public(&mut view, &mut tree, &mut backend);
    let widget = only_widget(&tree);

    event_public(
        &mut view,
        &mut tree,
        widget,
        Event::Input(InputEvent::MouseDown {
            x: 12,
            y: 8,
            button: MouseButton::Left,
        }),
    );
    assert!(view.state().seen.is_empty());
    assert_eq!(
        *view.state().log.borrow(),
        vec!["mouse-before".to_string(), "mouse-after".to_string()]
    );

    flush_view_public(&mut view, &mut tree, &mut backend);
    assert_eq!(view.state().seen, vec![TestAction::Mouse]);
    assert_eq!(
        *view.state().log.borrow(),
        vec![
            "mouse-before".to_string(),
            "mouse-after".to_string(),
            "handler:Mouse".to_string(),
        ]
    );
}

#[test]
fn draw_emission_triggers_post_draw_flush() {
    let mut view = IntoView::into_view(DrawApp::default());
    let mut tree = view.view();
    let mut backend = DummyBackend::new();
    let bound_id = text_nodes(&tree)[0];

    flush_view_public(&mut view, &mut tree, &mut backend);
    assert_eq!(view.state().seen, vec![TestAction::Drawn]);
    assert_eq!(
        *view.state().log.borrow(),
        vec![
            "draw-before".to_string(),
            "draw-after".to_string(),
            "handler:Drawn".to_string(),
        ]
    );
    let expected = format!("{:?}", TestAction::Drawn);
    assert_eq!(
        backend.prop_value(bound_id, PropKind::Text),
        Some(&PropValue::Text(expected))
    );
}

#[test]
fn repeatedly_self_emitting_draw_loop_is_bounded() {
    let mut view = IntoView::into_view(LoopApp::default());
    let mut tree = view.view();
    let mut backend = DummyBackend::new();

    flush_view_public(&mut view, &mut tree, &mut backend);
    let ticks = *view.state().ticks.get();
    assert!(ticks > 0, "the draw loop should run at least once");
    assert!(ticks <= 4096, "the drain/flush loop must be bounded: {ticks}");
    assert!(
        !tree.has_pending_events(),
        "bounded loop must not leave queued events behind"
    );
}

#[test]
fn pending_event_survives_widget_destruction_safely() {
    let mut view = IntoView::into_view(EventApp::default());
    let mut tree = view.view();
    let mut backend = DummyBackend::new();
    flush_view_public(&mut view, &mut tree, &mut backend);
    let widget = only_widget(&tree);

    event_public(&mut view, &mut tree, widget, key_event('f'));
    tree.remove_subtree(widget);
    flush_view_public(&mut view, &mut tree, &mut backend);
    assert_eq!(
        view.state().seen,
        vec![
            TestAction::Value(1),
            TestAction::Value(2),
            TestAction::Value(3),
        ]
    );
}

#[test]
fn programmatic_event_callback_new_is_deferred_by_the_active_tree_queue() {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let calls_for_build = Rc::clone(&calls);
    let mut view = Declarative::new((), move |ui| {
        let calls = Rc::clone(&calls_for_build);
        ui.window().with(|ui| {
            ui.self_drawn(EventWidget {
                onaction: EventCallback::new(move |action| calls.borrow_mut().push(action)),
                behavior: "draw-once".to_string(),
                on_color: String::new(),
                log: Rc::new(RefCell::new(Vec::new())),
                gate: Rc::new(RefCell::new(false)),
                drawn: false,
                sized: Cell::new(false),
            });
        });
    });
    let mut tree = view.view();
    let mut backend = DummyBackend::new();
    flush_view_public(&mut view, &mut tree, &mut backend);
    assert_eq!(*calls.borrow(), vec![TestAction::Drawn]);
}

#[test]
fn programmatic_bind_uses_the_active_tree_queue_and_state_handle() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let seen_for_build = Rc::clone(&seen);
    let mut view = Declarative::new((), move |ui| {
        let seen = Rc::clone(&seen_for_build);
        let mut callback = EventCallback::default();
        callback.bind(Rc::clone(&seen), |log, action: TestAction| log.push(action));
        ui.window().with(|ui| {
            ui.self_drawn(EventWidget {
                onaction: callback,
                behavior: "draw-once".to_string(),
                on_color: String::new(),
                log: Rc::new(RefCell::new(Vec::new())),
                gate: Rc::new(RefCell::new(false)),
                drawn: false,
                sized: Cell::new(false),
            });
        });
    });
    let mut tree = view.view();
    let mut backend = DummyBackend::new();
    flush_view_public(&mut view, &mut tree, &mut backend);
    assert_eq!(*seen.borrow(), vec![TestAction::Drawn]);
}

#[test]
fn size_hook_emission_from_layout_is_deferred_and_drained() {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let calls_for_widget = Rc::clone(&calls);
    let widget = EventWidget {
        onaction: EventCallback::new(move |action| calls_for_widget.borrow_mut().push(action)),
        behavior: "size-once".to_string(),
        on_color: String::new(),
        log: Rc::new(RefCell::new(Vec::new())),
        gate: Rc::new(RefCell::new(false)),
        drawn: false,
        sized: Cell::new(false),
    };
    let slot = Rc::new(RefCell::new(Some(widget)));
    let mut view = Declarative::new((), move |ui| {
        let widget = slot.borrow_mut().take().expect("widget built once");
        ui.window().with(|ui| {
            ui.self_drawn(widget);
        });
    });
    let mut tree = view.view();
    let backend = DummyBackend::new();
    let root = tree.root().unwrap();
    let _ = rsfusion::layout::natural_size(&tree, root, 0, &backend);
    assert!(calls.borrow().is_empty(), "emission during layout must be deferred");
    assert!(tree.has_pending_events());
    let mut backend = backend;
    flush_view_public(&mut view, &mut tree, &mut backend);
    assert_eq!(*calls.borrow(), vec![TestAction::Value(9)]);
}

#[test]
fn dialog_setup_redraws_and_drains_its_own_event_queue_before_modal() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let dialog = DialogEventApp {
        log: Rc::clone(&log),
        ..Default::default()
    };
    let slot = Rc::new(RefCell::new(Some(dialog)));
    let slot_for_init = Rc::clone(&slot);
    let outer = Declarative::new((), |ui| {
        ui.window().with(|_| {});
    })
    .on_init(move |_| {
        if let Some(dialog) = slot_for_init.borrow_mut().take() {
            let _ = rsfusion::run_dialog(dialog);
        }
    });
    run_with(outer, DummyBackend::new());

    assert_eq!(
        *log.borrow(),
        vec![
            "draw-before".to_string(),
            "draw-after".to_string(),
            "handler:Drawn".to_string(),
        ],
        "dialog setup must redraw with the dialog tree's queue and drain before exec_modal"
    );
}

#[test]
fn unchanged_flush_draws_once_and_does_not_duplicate_draw_events() {
    let gate = Rc::new(RefCell::new(true));
    let log = Rc::new(RefCell::new(Vec::new()));
    let app = GateApp {
        log: Rc::clone(&log),
        gate: Rc::clone(&gate),
        ..Default::default()
    };
    let mut view = IntoView::into_view(app);
    let mut tree = view.view();
    let mut backend = DummyBackend::new();

    flush_view_public(&mut view, &mut tree, &mut backend);
    assert_eq!(view.state().seen, vec![TestAction::Drawn]);
    assert_eq!(
        *log.borrow(),
        vec![
            "draw".to_string(),
            "handler:Drawn".to_string(),
            "draw".to_string(),
        ]
    );

    // An unchanged flush repaints once and emits no new event.
    flush_view_public(&mut view, &mut tree, &mut backend);
    assert_eq!(view.state().seen, vec![TestAction::Drawn]);
    assert_eq!(
        *log.borrow(),
        vec![
            "draw".to_string(),
            "handler:Drawn".to_string(),
            "draw".to_string(),
            "draw".to_string(),
        ]
    );
}

#[derive(Default, Widget)]
#[widget(kind = Container)]
struct NoDrawEventWidget {
    #[event]
    onaction: EventCallback<i32>,
}

#[test]
fn no_draw_no_path_widget_still_gets_typed_event_binding() {
    assert!(NoDrawEventWidget::EVENT_NAMES.contains(&"onaction"));
    let mut widget = NoDrawEventWidget::default();
    let state = Rc::new(RefCell::new(Vec::new()));
    let queue = EventQueue::new();
    widget.__rsf_bind_event_onaction(
        queue.clone(),
        Rc::clone(&state),
        |log, value| log.push(value),
    );
    assert!(widget.onaction.is_set());
    drop(queue);
    widget.onaction.emit(5);
    assert_eq!(*state.borrow(), vec![5]);
}

#[test]
fn run_cleanup_leaves_no_stale_event_queue_for_unbound_callbacks() {
    run_with(
        Declarative::new((), |ui| {
            ui.window().with(|_| {});
        }),
        DummyBackend::new(),
    );
    let called = Rc::new(RefCell::new(Vec::new()));
    let called_clone = Rc::clone(&called);
    let callback = EventCallback::<i32>::new(move |value| called_clone.borrow_mut().push(value));
    callback.emit(42);
    assert_eq!(*called.borrow(), vec![42]);
}
