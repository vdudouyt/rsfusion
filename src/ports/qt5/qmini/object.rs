use super::application::*;
use super::slots::*;
use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;
use std::os::raw::c_int;

// --- Extern declarations ---

// QObject storage for the fabricated event-filter object (sized by the probe).
#[repr(C, align(8))]
pub struct QObject {
    _data: [u8; SIZEOF_QOBJECT],
}
extern "C" {

    /// QObject::deleteLater() — schedules deletion via the next event loop
    /// iteration. Safe to call from inside a slot or destructor.
    #[link_name = "_ZN7QObject11deleteLaterEv"]
    pub fn QObject_deleteLater(this: *mut QWidget);

    /// QObject::objectName() const -> QString (by value / sret).
    #[link_name = "_ZNK7QObject10objectNameEv"]
    pub fn QObject_objectName(ret: *mut QString, this: *const c_void);

    // QObject::connectImpl (public static version)
    // Returns QMetaObject::Connection by value (non-trivial → sret in Itanium ABI).
    // We model the sret pointer as an explicit first parameter.
    #[link_name = "_ZN7QObject11connectImplEPKS_PPvS1_S3_PN9QtPrivate15QSlotObjectBaseEN2Qt14ConnectionTypeEPKiPK11QMetaObject"]
    pub fn QObject_connectImpl(
        ret: *mut c_void, // hidden sret: QMetaObject::Connection
        sender: *const c_void,
        signal: *const *mut c_void, // pointer to member fn pointer
        receiver: *const c_void,    // context object (usually same as sender)
        slot: *const *mut c_void,   // nullptr for functor-based slots
        slot_obj: *mut RustSlotObject,
        conn_type: ConnectionType,
        types: *const c_int,
        sender_meta: *const QMetaObject,
    );

    // QMetaObject::Connection::~Connection()
    #[link_name = "_ZN11QMetaObject10ConnectionD1Ev"]
    pub fn QMetaObjectConnection_destroy(this: *mut c_void);

    // ---- Canvas mouse events (fabricated event-filter QObject) ----
    // QObject(QObject* parent = nullptr) — installs Qt's real vtable.
    #[link_name = "_ZN7QObjectC1EPS_"]
    pub fn QObject_init(this: *mut QObject, parent: *mut QObject);
    // QObject::installEventFilter(QObject*) — a QWidget* is a QObject* (primary
    // base, offset 0), matching how the code already passes widgets as objects
    // (e.g. QObject_deleteLater).
    #[link_name = "_ZN7QObject18installEventFilterEPS_"]
    pub fn QObject_installEventFilter(this: *mut c_void, filter: *mut QObject);
    // QObject::eventFilter default impl — imported ONLY to take its address, so
    // the fabricated-vtable code can locate the eventFilter slot by value
    // instead of hardcoding an index (CLAUDE.md wrong-ordinal trap).
    #[link_name = "_ZN7QObject11eventFilterEPS_P6QEvent"]
    pub fn QObject_eventFilter_default(
        this: *mut QObject,
        watched: *mut QObject,
        event: *mut QEvent,
    ) -> bool;

    /// `~QObject` — the complete-object destructor, which unhooks the object from
    /// everything watching it and frees the `QObjectPrivate` the constructor made.
    /// It does not free the storage: that came from `operator new` here, so it goes
    /// back through `cpp_operator_delete`.
    #[link_name = "_ZN7QObjectD1Ev"]
    pub fn QObject_destroy(this: *mut QObject);
}
