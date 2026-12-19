//! Per-tree deferred event delivery.
//!
//! Self-drawn widgets can emit typed events from `draw` and from input hooks.
//! Those hooks run while the widget tree (and possibly the controller state) is
//! borrowed, or in the middle of a paint pass, so invoking the controller
//! synchronously would be re-entrant. [`EventQueue`] owns the FIFO of pending
//! callbacks for one [`WidgetTree`](crate::tree::WidgetTree); the runner drains
//! it after the paint/event pass and flushes the view again.
//!
//! The tree owns the queue strongly. [`EventCallback`](crate::core::EventCallback)
//! bindings keep only a weak reference to an explicitly bound tree queue, so a
//! callback that outlives its tree does not revive a dead queue. A thread-local
//! *current queue* is installed only for the duration of a guarded operation, so
//! callbacks without an explicit queue still target the tree being drawn or
//! updated and no stale global queue survives a run.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

type PendingCallback = Box<dyn FnOnce()>;

pub(crate) struct EventQueueInner {
    pending: RefCell<VecDeque<PendingCallback>>,
}

/// FIFO queue of deferred callbacks for one widget tree.
#[derive(Clone)]
pub struct EventQueue {
    inner: Rc<EventQueueInner>,
}

impl Default for EventQueue {
    fn default() -> Self {
        Self {
            inner: Rc::new(EventQueueInner {
                pending: RefCell::new(VecDeque::new()),
            }),
        }
    }
}

impl EventQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.inner.pending.borrow().is_empty()
    }

    pub fn len(&self) -> usize {
        self.inner.pending.borrow().len()
    }

    pub(crate) fn push(&self, callback: PendingCallback) {
        self.inner.pending.borrow_mut().push_back(callback);
    }

    /// Remove up to `limit` callbacks in FIFO order. The queue borrow is
    /// released before callers run them.
    pub(crate) fn take(&self, limit: usize) -> Vec<PendingCallback> {
        let mut pending = self.inner.pending.borrow_mut();
        let count = limit.min(pending.len());
        pending.drain(..count).collect()
    }

    /// Drop every queued callback and return how many were discarded.
    ///
    /// The deque is moved out of the `RefCell` before its callbacks are
    /// dropped: a callback's destructor may inspect or re-enter the queue.
    pub(crate) fn clear(&self) -> usize {
        let old = {
            let mut pending = self.inner.pending.borrow_mut();
            std::mem::take(&mut *pending)
        };
        let count = old.len();
        drop(old);
        count
    }

    pub(crate) fn downgrade(&self) -> Weak<EventQueueInner> {
        Rc::downgrade(&self.inner)
    }

    pub(crate) fn upgrade(weak: &Weak<EventQueueInner>) -> Option<Self> {
        weak.upgrade().map(|inner| Self { inner })
    }

    /// The queue installed for the current guarded operation, if any.
    pub(crate) fn current() -> Option<Self> {
        ACTIVE_QUEUE.with(|slot| slot.borrow().clone())
    }
}

thread_local! {
    static ACTIVE_QUEUE: RefCell<Option<EventQueue>> = RefCell::new(None);
}

/// Restores the previous active queue when dropped, including on unwind.
pub(crate) struct EventQueueGuard {
    previous: Option<EventQueue>,
}

impl Drop for EventQueueGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        ACTIVE_QUEUE.with(|slot| {
            *slot.borrow_mut() = previous;
        });
    }
}

/// Install `queue` as the active queue for this thread until the returned
/// guard is dropped. Nested scopes restore the enclosing queue.
pub(crate) fn enter_event_queue(queue: EventQueue) -> EventQueueGuard {
    let previous = ACTIVE_QUEUE.with(|slot| slot.borrow_mut().replace(queue));
    EventQueueGuard { previous }
}

pub(crate) fn clear_active_event_queue() {
    ACTIVE_QUEUE.with(|slot| {
        slot.borrow_mut().take();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ReentrantDrop(EventQueue);

    impl Drop for ReentrantDrop {
        fn drop(&mut self) {
            assert!(self.0.is_empty(), "clear must release its borrow first");
            self.0.push(Box::new(|| {}));
        }
    }

    #[test]
    fn clear_releases_queue_borrow_before_dropping_callbacks() {
        let queue = EventQueue::new();
        let reentrant = ReentrantDrop(queue.clone());
        queue.push(Box::new(move || {
            let _ = &reentrant;
        }));
        assert_eq!(queue.len(), 1);
        assert_eq!(queue.clear(), 1);
        // Dropping the old callback pushed a fresh one after the borrow released.
        assert_eq!(queue.len(), 1);
    }
}
