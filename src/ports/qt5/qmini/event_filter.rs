use super::application::*;
use super::memory::*;
use super::object::*;
use super::types::*;
use std::ffi::c_void;

// --- Event filter (fabricated vtable) ---

/// A QObject that reports the events delivered to another object.
///
/// Qt has no signal for "this widget was resized", only the virtual
/// `QObject::eventFilter` hook — and without moc we cannot subclass QObject in
/// C++. So we construct a real QObject (Qt installs its own vtable), copy that
/// vtable, repoint the `eventFilter` slot at a Rust trampoline, and give the
/// object the copy. Qt sees an ordinary QObject; every event it filters reaches
/// the closure.
///
/// The QObject must come first: Qt is handed this pointer as a `QObject*`.
#[repr(C)]
struct FilterObject {
    obj: QObject,
    callback: *mut Box<dyn FnMut(*mut c_void, u16, *mut c_void) -> bool>,
}

/// How many vtable slots to copy. QObject has ~13; copying a generous fixed
/// count means the copy always covers them. Slots past the real end are never
/// called — Qt only dispatches the ones QObject declares.
const VTABLE_SLOTS: usize = 32;

/// Qt calls this in place of `QObject::eventFilter`.
unsafe extern "C" fn rust_event_filter_impl(
    this: *mut QObject,
    watched: *mut QObject,
    event: *mut QEvent,
) -> bool {
    if !event.is_null() {
        // QEvent::t (the type) sits at a probed offset — never a guessed one.
        let ty = *((event as *const u8).add(OFFSET_QEVENT_T) as *const u16);
        let filter = this as *mut FilterObject;
        let cb = &mut *(*filter).callback;
        // A panic must not unwind into C++. A filter that wants to consume the
        // event returns true; filters that only observe return false.
        return crate::panic_guard::guard(|| {
            cb(watched as *mut c_void, ty, event as *mut c_void)
        })
        .unwrap_or(false);
    }
    false
}

/// A filter and the two allocations it points at, kept together because only the
/// code that made them knows how to give them back: a vtable that is a copy rather
/// than Qt's own, and a closure Qt has no idea it is holding. Handing back a bare
/// `QObject*` would leave a caller no way to free either.
pub struct EventFilter {
    obj: *mut QObject,
    vtable: *mut [usize],
    callback: *mut Box<dyn FnMut(*mut c_void, u16, *mut c_void) -> bool>,
}

impl EventFilter {
    /// The `QObject*` Qt is given. Borrowed, never owned: freeing it is
    /// [`destroy`](EventFilter::destroy)'s business.
    pub fn as_ptr(&self) -> *mut QObject {
        self.obj
    }

    /// Take the filter and everything under it back.
    ///
    /// Call it while the objects it watches are still alive, so `~QObject` unhooks
    /// itself from lists that still exist. The vtable pointer comes from this
    /// struct and never from the object: a C++ destructor rewrites an object's
    /// vptr as it runs, so reading it afterwards would hand back Qt's real vtable
    /// — and freeing that would take the process with it.
    pub unsafe fn destroy(self) {
        QObject_destroy(self.obj);
        drop(Box::from_raw(self.callback));
        drop(Box::from_raw(self.vtable));
        cpp_operator_delete(self.obj as *mut u8);
    }
}

/// Build a filter object that reports `(watched, event type)` for every object
/// it is installed on. One object serves every window — install it with
/// [`install_event_filter`] — so watching another window costs nothing.
///
/// Returns `None` if the `eventFilter` slot could not be located, in which case
/// the caller simply gets no events.
pub unsafe fn make_event_filter<F: FnMut(*mut c_void, u16, *mut c_void) -> bool + 'static>(
    f: F,
) -> Option<EventFilter> {
    let filter = cpp_operator_new(std::mem::size_of::<FilterObject>()) as *mut FilterObject;
    std::ptr::write_bytes(filter as *mut u8, 0, std::mem::size_of::<FilterObject>());
    QObject_init(filter as *mut QObject, std::ptr::null_mut());

    // Giving up after the object is built means giving it back too — a filter
    // nobody is returned is a filter nobody can free.
    let abandon = || {
        QObject_destroy(filter as *mut QObject);
        cpp_operator_delete(filter as *mut u8);
        None
    };

    // The constructor installed Qt's vtable pointer at offset 0.
    let vptr = *(filter as *const *const usize);
    if vptr.is_null() {
        return abandon();
    }

    let mut slots: Vec<usize> = (0..VTABLE_SLOTS).map(|i| *vptr.add(i)).collect();

    // Locate `eventFilter` by the value of QObject's own implementation rather
    // than by an ordinal, which shifts between Qt builds.
    let default_impl = QObject_eventFilter_default as *const () as usize;
    let Some(idx) = slots.iter().position(|&slot| slot == default_impl) else {
        return abandon();
    };
    slots[idx] = rust_event_filter_impl as *const () as usize;

    // The vtable and the closure outlive the object, so the pointers to them are
    // kept rather than leaked: `EventFilter` is what can hand all three back.
    let vtable = Box::into_raw(slots.into_boxed_slice());
    *(filter as *mut *const usize) = vtable as *const usize;

    let callback: Box<Box<dyn FnMut(*mut c_void, u16, *mut c_void) -> bool>> =
        Box::new(Box::new(f));
    let callback = Box::into_raw(callback);
    (*filter).callback = callback;

    Some(EventFilter {
        obj: filter as *mut QObject,
        vtable,
        callback,
    })
}

/// Route `watched`'s events through a filter built by [`make_event_filter`].
pub unsafe fn install_event_filter(watched: *mut c_void, filter: *mut QObject) {
    QObject_installEventFilter(watched, filter);
}
extern "C" {
    // The real QObject vtable data (offset-to-top word first). We copy it and
    // repoint one slot; the object's own ctor-installed vptr points 16 bytes
    // in (past offset-to-top + typeinfo).
    #[link_name = "_ZTV7QObject"]
    pub static QOBJECT_VTABLE: usize;
}
