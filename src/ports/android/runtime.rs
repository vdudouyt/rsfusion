//! UI-thread-side Rust state shared by the JNI bridge and UI task trampoline.

use jni::objects::GlobalRef;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub(in crate::ports::android) struct ViewEntry {
    pub view: GlobalRef,
    pub parent: Option<u64>,
    pub window: u64,
}

#[derive(Clone)]
pub(super) struct FocusTarget {
    pub view: GlobalRef,
    pub owner_handle: u64,
    pub window: u64,
}

#[derive(Default)]
pub(super) struct FocusState {
    pub focused_handle: Option<u64>,
    pub last_focused_by_window: HashMap<u64, u64>,
    /// Widget handle -> generation token for focus requested before attach/layout.
    pub pending_focus: HashMap<u64, u64>,
}

#[derive(Clone, Debug)]
pub(super) struct ShortcutBinding {
    pub key: String,
    pub mods: i32,
    pub target: u64,
    pub action: String,
    pub menu_action: bool,
}

#[derive(Default)]
pub(super) struct ShortcutState {
    pub window: HashMap<u64, Vec<ShortcutBinding>>,
    pub toolbar: HashMap<u64, Vec<ShortcutBinding>>,
    pub widget: HashMap<u64, Vec<ShortcutBinding>>,
    pub consumed: HashSet<i32>,
}

/// Generic dialog window registry for teardown and focus/key lifecycle.
pub(super) struct DialogUiState {
    pub dialog: GlobalRef,
    pub wrapper: GlobalRef,
    pub content: GlobalRef,
    pub title_view: GlobalRef,
    pub desired_width: i32,
    pub desired_height: i32,
    pub applied_width: i32,
    pub applied_height: i32,
    pub last_width: i32,
    pub last_height: i32,
    pub shown: bool,
    pub dismissing: bool,
    pub destroyed: bool,
    pub cancel_notified: bool,
    pub global_layout_installed: bool,
    pub layout_callback_id: u64,
    pub cancel_callback_id: u64,
    pub insets_callback_id: u64,
    pub cached_insets: Option<GlobalRef>,
}

pub(super) struct ToolbarSlot {
    pub view: GlobalRef,
    pub separator: bool,
    pub label: String,
    pub action: String,
    pub tooltip: String,
    pub enabled: bool,
    pub checked: bool,
    pub has_checked: bool,
    pub bitmap: Option<GlobalRef>,
    pub width_px: i32,
    pub focus_target_id: u64,
}

pub(super) struct ToolbarUiState {
    pub root_handle: u64,
    pub bottom: bool,
    pub height_px: i32,
    pub last_width_px: i32,
    pub toolbar: GlobalRef,
    pub strip: GlobalRef,
    pub overflow_button: Option<GlobalRef>,
    pub slots: Vec<ToolbarSlot>,
    pub overflow_slots: Vec<ToolbarSlot>,
    pub layout_callback_id: u64,
    pub overflow_callback_id: u64,
    pub popup_callback_id: u64,
    pub slot_callback_ids: Vec<u64>,
    pub overflow_focus_target_id: u64,
    pub active_popup: Option<GlobalRef>,
}

pub(super) struct FileRequestUi {
    pub kind: i32, // 0 = open document, 1 = directory tree
    pub request_id: u64,
}

pub(super) struct RichEditState {
    pub user_edited: bool,
    pub initial_reset_pending: bool,
    pub generation: u64,
}

pub(super) struct ProgressUiState {
    pub dialog: GlobalRef,
    pub bar: GlobalRef,
    pub label: GlobalRef,
    pub min: i64,
    pub max: i64,
    pub cancelable: bool,
    pub cancelled: bool,
    pub cancel_notified: bool,
    pub closed: bool,
}

pub(super) struct ProgressPending {
    pub value: i64,
    pub label: String,
    pub value_dirty: bool,
    pub label_dirty: bool,
    pub has_applied: bool,
    pub last_value: i64,
    pub last_label: String,
    pub scheduled: bool,
    pub cancelled: bool,
}

pub(super) struct UiRuntime {
    pub views: Mutex<HashMap<u64, ViewEntry>>,
    pub focus: Mutex<FocusState>,
    /// Focus target id (widget handle or synthetic item id) -> actual view + owner.
    pub focus_targets: Mutex<HashMap<u64, FocusTarget>>,
    pub tooltip_callbacks: Mutex<HashMap<u64, u64>>,
    pub shortcuts: Mutex<ShortcutState>,
    pub rich_edits: Mutex<HashMap<u64, RichEditState>>,
    /// Custom dialog windows keyed by their window handle.
    pub dialog_windows: Mutex<HashMap<u64, DialogUiState>>,
    /// Every currently shown Android Dialog (services/custom/progress) so host
    /// teardown can dismiss all native windows.
    pub active_dialogs: Mutex<HashMap<u64, GlobalRef>>,
    pub toolbar: Mutex<Option<ToolbarUiState>>,
    pub file_requests: Mutex<HashMap<i32, FileRequestUi>>,
    pub file_copies: Mutex<HashMap<u64, Arc<AtomicBool>>>,
    pub progress_dialogs: Mutex<HashMap<u64, ProgressUiState>>,
    pub progress_pending: Mutex<HashMap<u64, Arc<Mutex<ProgressPending>>>>,
    /// Widget handles whose model-driven text updates must not echo back as
    /// user edits (currently used for RichTextArea HTML round-tripping).
    pub suppressed_text: Mutex<HashSet<u64>>,
}

impl UiRuntime {
    pub(super) fn new() -> Self {
        Self {
            views: Mutex::new(HashMap::new()),
            focus: Mutex::new(FocusState::default()),
            focus_targets: Mutex::new(HashMap::new()),
            tooltip_callbacks: Mutex::new(HashMap::new()),
            shortcuts: Mutex::new(ShortcutState::default()),
            rich_edits: Mutex::new(HashMap::new()),
            dialog_windows: Mutex::new(HashMap::new()),
            active_dialogs: Mutex::new(HashMap::new()),
            toolbar: Mutex::new(None),
            file_requests: Mutex::new(HashMap::new()),
            file_copies: Mutex::new(HashMap::new()),
            progress_dialogs: Mutex::new(HashMap::new()),
            progress_pending: Mutex::new(HashMap::new()),
            suppressed_text: Mutex::new(HashSet::new()),
        }
    }
}
