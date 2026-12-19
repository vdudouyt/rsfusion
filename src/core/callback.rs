//! Fields behind `on*=` attributes and typed custom-widget events.
//!
//! The view macro fills these in when it expands a template: it captures the view
//! by raw pointer (the view is pinned behind a `Box` for exactly this reason) and
//! wraps the named method in a closure. A callback the template never mentions
//! stays `None` and is not registered on the node.
//!
//! Not to be confused with a port's `event_handler`, which is the single sink a
//! backend installs to push events back into the runtime.

use super::event::{EventQueue, EventQueueInner};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

/// `onclick=`, `onchange=`, `oninit=` — a nullary view method.
#[derive(Default)]
pub struct Callback(Option<Box<dyn Fn()>>);

impl Callback {
    pub fn new(f: impl Fn() + 'static) -> Self {
        Callback(Some(Box::new(f)))
    }

    pub fn take(&mut self) -> Option<Box<dyn Fn()>> {
        self.0.take()
    }

    pub fn is_set(&self) -> bool {
        self.0.is_some()
    }
}

/// `onrowclick=`, `onheaderclick=` — a view method taking an index.
///
/// Named for the common case; `onheaderclick=` passes a *column* index rather than
/// a row, so read the argument as "which one", not strictly "which row".
#[derive(Default)]
pub struct RowCallback(Option<Box<dyn Fn(usize)>>);

impl RowCallback {
    pub fn new(f: impl Fn(usize) + 'static) -> Self {
        RowCallback(Some(Box::new(f)))
    }

    pub fn take(&mut self) -> Option<Box<dyn Fn(usize)>> {
        self.0.take()
    }

    pub fn is_set(&self) -> bool {
        self.0.is_some()
    }
}

/// A typed event emitted by a custom widget, usually declared with `#[event]`.
///
/// `emit` never calls the controller synchronously while a widget tree is
/// borrowed: when bound to a live queue (as XML-mounted widgets are), it appends
/// a closure to that tree's [`EventQueue`] for the runner to drain FIFO after
/// the current draw/event pass. Queues are held weakly, so a callback that
/// outlives its tree falls back to the active queue or direct delivery instead
/// of pushing into a dead queue. [`EventCallback::new`] does not capture a
/// queue from construction time; [`EventCallback::bind`] always replaces any
/// previous binding with the currently active queue (or clears it when none is
/// active).
pub struct EventCallback<T: 'static> {
    handler: Option<Rc<dyn Fn(T)>>,
    queue: Option<Weak<EventQueueInner>>,
}

impl<T: 'static> Default for EventCallback<T> {
    fn default() -> Self {
        Self {
            handler: None,
            queue: None,
        }
    }
}

impl<T: 'static> EventCallback<T> {
    /// Build a callback from a closure. The payload type `T` is inferred by the
    /// field it is assigned to.
    pub fn new(handler: impl Fn(T) + 'static) -> Self {
        Self {
            handler: Some(Rc::new(handler)),
            queue: None,
        }
    }

    /// Bind a controller method to this callback using the currently active
    /// tree queue when one exists. This is the programmatic counterpart to the
    /// XML `onaction="#method"` wiring.
    pub fn bind<S: 'static>(
        &mut self,
        state: Rc<RefCell<S>>,
        handler: impl Fn(&mut S, T) + 'static,
    ) {
        self.set_handler(state, handler);
        // Always replace the previous queue binding: capture the active tree
        // queue when there is one, otherwise clear an old/dead binding.
        self.queue = EventQueue::current().map(|queue| queue.downgrade());
    }

    /// Bind a controller method to an explicit queue. Used by the generated
    /// XML binder so delivery is deferred to the enclosing widget tree's queue.
    pub fn bind_with_queue<S: 'static>(
        &mut self,
        queue: EventQueue,
        state: Rc<RefCell<S>>,
        handler: impl Fn(&mut S, T) + 'static,
    ) {
        self.set_handler(state, handler);
        self.queue = Some(queue.downgrade());
    }

    fn set_handler<S: 'static>(
        &mut self,
        state: Rc<RefCell<S>>,
        handler: impl Fn(&mut S, T) + 'static,
    ) {
        self.handler = Some(Rc::new(move |event| {
            handler(&mut state.borrow_mut(), event);
        }));
    }

    pub fn is_set(&self) -> bool {
        self.handler.is_some()
    }

    /// Emit a typed event. Enqueues a safe closure when a queue is active;
    /// never borrows the controller state or widget tree until the runner drains
    /// the queue outside widget/tree borrows.
    pub fn emit(&self, event: T) {
        let Some(handler) = self.handler.as_ref().map(Rc::clone) else {
            return;
        };
        if let Some(queue) = self.queue.as_ref().and_then(EventQueue::upgrade) {
            queue.push(Box::new(move || handler(event)));
            return;
        }
        if let Some(queue) = EventQueue::current() {
            queue.push(Box::new(move || handler(event)));
            return;
        }
        handler(event);
    }
}
