use std::sync::mpsc;
use std::cell::Cell;

pub struct Sender<T>(mpsc::Sender<T>);
pub struct Receiver<T> {
    rx: mpsc::Receiver<T>,
    wake: Cell<Option<fn()>>,
}

impl<T> Sender<T> {
    pub fn send(&self, value: T) -> Result<(), T> {
        self.0.send(value).map_err(|e| e.0)
    }
}

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        Sender(self.0.clone())
    }
}

impl<T> Receiver<T> {
    pub fn try_recv(&self) -> Result<T, mpsc::TryRecvError> {
        self.rx.try_recv()
    }

    pub fn set_wake(&self, wake: fn()) {
        self.wake.set(Some(wake));
    }

    pub fn clear_wake(&self) {
        self.wake.set(None);
    }
}

pub fn channel<T>() -> (Sender<T>, Receiver<T>) {
    let (tx, rx) = mpsc::channel();
    (
        Sender(tx),
        Receiver {
            rx,
            wake: Cell::new(None),
        },
    )
}

impl<T> Sender<T> {
    pub fn send_and_wake(&self, value: T) -> Result<(), T> {
        self.0.send(value).map_err(|e| e.0)?;
        Ok(())
    }
}
