//! Cross-thread channels for pushing work into the single-threaded UI.
//!
//! A [`Sender`] can live on a worker thread. Sending a value first wakes the UI
//! through a port-supplied [`Waker`] — for Qt5 that is a native user event posted
//! to the main window — and the event loop later calls the view's
//! `drain_messages`, which runs the `onmessage` handler on the UI thread.
//!
//! The wake handle is deliberately not a function pointer into the runtime:
//! `with_services` is thread-local, so a worker must never try to reach the
//! backend directly. It only posts.

use std::sync::{mpsc, Arc, Mutex};

/// A thread-safe handle to the port's "wake the UI thread" operation.
#[derive(Clone)]
pub struct Waker(Arc<dyn Fn() + Send + Sync>);

impl Waker {
    pub fn new(f: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(f))
    }

    /// A waker for a headless backend or a test that drains manually.
    pub fn noop() -> Self {
        Self::new(|| {})
    }

    pub fn wake(&self) {
        (self.0)();
    }
}

type SharedWaker = Arc<Mutex<Option<Waker>>>;

pub struct Sender<T> {
    tx: mpsc::Sender<T>,
    waker: SharedWaker,
}

pub struct Receiver<T> {
    rx: mpsc::Receiver<T>,
    waker: SharedWaker,
}

impl<T> Sender<T> {
    /// Send a value and wake the UI after it lands in the queue.
    pub fn send(&self, value: T) -> Result<(), T> {
        self.tx.send(value).map_err(|e| e.0)?;
        // Clone under the lock, then release it before running arbitrary port
        // code: the waker may take its own locks.
        let waker = self
            .waker
            .lock()
            .expect("mpsc waker mutex poisoned")
            .clone();
        if let Some(waker) = waker {
            waker.wake();
        }
        Ok(())
    }

    /// Kept for callers of the old name; [`send`](Self::send) now always wakes.
    pub fn send_and_wake(&self, value: T) -> Result<(), T> {
        self.send(value)
    }
}

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        Self {
            tx: self.tx.clone(),
            waker: Arc::clone(&self.waker),
        }
    }
}

impl<T> Receiver<T> {
    pub fn try_recv(&self) -> Result<T, mpsc::TryRecvError> {
        self.rx.try_recv()
    }

    /// Install the port's wake handle. Called by the runner when the view is
    /// mounted, before the event loop starts.
    pub fn set_waker(&self, waker: Waker) {
        *self.waker.lock().expect("mpsc waker mutex poisoned") = Some(waker);
    }

    pub fn clear_waker(&self) {
        *self.waker.lock().expect("mpsc waker mutex poisoned") = None;
    }

    /// Compatibility spelling for the old callback-style registration.
    pub fn set_wake(&self, wake: impl Fn() + Send + Sync + 'static) {
        self.set_waker(Waker::new(wake));
    }

    pub fn clear_wake(&self) {
        self.clear_waker();
    }
}

pub fn channel<T>() -> (Sender<T>, Receiver<T>) {
    let (tx, rx) = mpsc::channel();
    let waker = Arc::new(Mutex::new(None));
    (
        Sender {
            tx,
            waker: Arc::clone(&waker),
        },
        Receiver { rx, waker },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn sending_wakes_once() {
        let (tx, rx) = channel::<u32>();
        let hits = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&hits);
        rx.set_waker(Waker::new(move || {
            observed.fetch_add(1, Ordering::SeqCst);
        }));

        tx.send(7).unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(rx.try_recv(), Ok(7));
    }

    #[test]
    fn a_sender_can_wake_from_another_thread() {
        let (tx, rx) = channel::<u32>();
        let hits = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&hits);
        rx.set_waker(Waker::new(move || {
            observed.fetch_add(1, Ordering::SeqCst);
        }));

        std::thread::spawn(move || tx.send(11).unwrap())
            .join()
            .unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(rx.try_recv(), Ok(11));
    }

    #[test]
    fn clearing_the_waker_stops_the_wake() {
        let (tx, rx) = channel::<u32>();
        let hits = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&hits);
        rx.set_waker(Waker::new(move || {
            observed.fetch_add(1, Ordering::SeqCst);
        }));
        rx.clear_waker();

        tx.send(1).unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 0);
    }
}
