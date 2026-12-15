use super::image::*;
use super::object::*;
use super::shortcut::*;
use super::slots::*;
use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;

#[repr(C, align(8))]
pub struct QMenu {
    _data: [u8; SIZEOF_QMENU],
}

#[repr(C, align(8))]
pub struct QMenuBar {
    _data: [u8; SIZEOF_QMENUBAR],
}

/// Opaque QAction* (we never need to access its memory directly).
#[repr(C)]
pub struct QAction {
    _opaque: [u8; 0],
}

/// Connect a QAction's triggered(bool) signal to a Rust closure.
/// Used by menu bar / context menu items so the action runs when the user
/// picks the entry.
pub unsafe fn connect_action_triggered<F: Fn() + 'static>(action: *mut QAction, f: F) {
    let slot_obj = make_slot_object(f);
    let signal_ptr = MemberFnPtr {
        ptr: QAction_triggered as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        action as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        action as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QAction_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}
extern "C" {

    // ---- QMenu / QAction / QCursor ----
    #[link_name = "_ZN5QMenuC1EP7QWidget"]
    pub fn QMenu_init(this: *mut QMenu, parent: *mut QWidget);

    #[link_name = "_ZN5QMenuD1Ev"]
    pub fn QMenu_destroy(this: *mut QMenu);

    /// addAction(const QString&) -> QAction*
    #[link_name = "_ZN5QMenu9addActionERK7QString"]
    pub fn QMenu_addAction(this: *mut QMenu, text: *const QString) -> *mut QAction;

    /// addSeparator() -> QAction*
    #[link_name = "_ZN5QMenu12addSeparatorEv"]
    pub fn QMenu_addSeparator(this: *mut QMenu) -> *mut QAction;

    /// addMenu(const QString& title) -> QMenu*
    #[link_name = "_ZN5QMenu7addMenuERK7QString"]
    pub fn QMenu_addMenu(this: *mut QMenu, title: *const QString) -> *mut QMenu;

    /// setToolTipsVisible(bool) — Qt hides action tooltips in menus by default.
    #[link_name = "_ZN5QMenu18setToolTipsVisibleEb"]
    pub fn QMenu_setToolTipsVisible(this: *mut QMenu, visible: bool);

    /// menuAction() const -> QAction* — the action a parent menu uses to show
    /// this submenu; the place an icon belongs.
    #[link_name = "_ZNK5QMenu10menuActionEv"]
    pub fn QMenu_menuAction(this: *const QMenu) -> *mut QAction;

    /// exec(const QPoint&, QAction* = nullptr) -> QAction*
    #[link_name = "_ZN5QMenu4execERK6QPointP7QAction"]
    pub fn QMenu_exec(
        this: *mut QMenu,
        point: *const QPoint,
        default_action: *mut QAction,
    ) -> *mut QAction;

    /// QAction(QObject* parent)
    #[link_name = "_ZN7QActionC1EP7QObject"]
    pub fn QAction_init(this: *mut QAction, parent: *mut c_void);

    /// QAction::setIcon(const QIcon&)
    #[link_name = "_ZN7QAction7setIconERK5QIcon"]
    pub fn QAction_setIcon(this: *mut QAction, icon: *const QIcon);

    /// QAction::setShortcut(const QKeySequence&)
    #[link_name = "_ZN7QAction11setShortcutERK12QKeySequence"]
    pub fn QAction_setShortcut(this: *mut QAction, shortcut: *const QKeySequence);

    /// QAction::setCheckable(bool)
    #[link_name = "_ZN7QAction12setCheckableEb"]
    pub fn QAction_setCheckable(this: *mut QAction, checkable: bool);

    /// QAction::setChecked(bool)
    #[link_name = "_ZN7QAction10setCheckedEb"]
    pub fn QAction_setChecked(this: *mut QAction, checked: bool);

    /// QAction::setToolTip(const QString&). The Rust name differs from the
    /// tray binding's `QAction_setToolTip` so the two glob re-exports do not
    /// collide in `qmini`.
    #[link_name = "_ZN7QAction10setToolTipERK7QString"]
    pub fn QAction_setToolTipText(this: *mut QAction, tooltip: *const QString);

    /// QAction::triggered(bool) signal address — used by Connect helpers.
    #[link_name = "_ZN7QAction9triggeredEb"]
    pub fn QAction_triggered(this: *mut c_void, checked: bool);

    /// QAction::staticMetaObject — needed for QObject::connectImpl.
    #[link_name = "_ZN7QAction16staticMetaObjectE"]
    pub static QAction_staticMetaObject: QMetaObject;

    // ---- QMenuBar ----
    /// QMenuBar::QMenuBar(QWidget* parent = nullptr)
    #[link_name = "_ZN8QMenuBarC1EP7QWidget"]
    pub fn QMenuBar_init(this: *mut QMenuBar, parent: *mut QWidget);

    /// QMenuBar::~QMenuBar()
    #[link_name = "_ZN8QMenuBarD1Ev"]
    pub fn QMenuBar_destroy(this: *mut QMenuBar);

    /// QMenuBar::addMenu(const QString& title) -> QMenu*
    /// Creates and returns a new QMenu owned by the menu bar.
    #[link_name = "_ZN8QMenuBar7addMenuERK7QString"]
    pub fn QMenuBar_addMenu(this: *mut QMenuBar, title: *const QString) -> *mut QMenu;

    #[link_name = "_ZNK8QMenuBar8sizeHintEv"]
    pub fn QMenuBar_sizeHint(this: *const QMenuBar) -> QSize;
}
