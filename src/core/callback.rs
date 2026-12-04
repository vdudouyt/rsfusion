//! Fields behind `on*=` attributes.
//!
//! The view macro fills these in when it expands a template: it captures the view
//! by raw pointer (the view is pinned behind a `Box` for exactly this reason) and
//! wraps the named method in a closure. A callback the template never mentions
//! stays `None` and is not registered on the node.
//!
//! Not to be confused with a port's `event_handler`, which is the single sink a
//! backend installs to push events back into the runtime.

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
