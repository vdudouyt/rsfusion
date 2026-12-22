use crate::menu::MenuItem;
use crate::ports::{Backend, MsgBoxKind, Services};
use crate::shortcut::Shortcut;
use crate::tree::{EltId, Event, EventKind, InboundUpdate, OutboundUpdate, WidgetKind};
use crate::types::*;
use std::collections::HashMap;
use std::path::PathBuf;

pub struct DummyBackend {
    updates: Vec<OutboundUpdate>,
    event_handler: Option<Box<dyn FnMut(&mut DummyBackend, EltId, Event)>>,
    nodes: HashMap<EltId, WidgetKind>,
    prop_store: HashMap<EltId, Vec<(PropKind, PropValue)>>,
    clipboard: Option<String>,
    running: bool,
    context_menu_response: Option<usize>,
    last_context_menu_items: Vec<MenuItem>,
    context_menu_calls: usize,
    last_msgbox: Option<(MsgBoxKind, String, String)>,
    widget_shortcuts: HashMap<EltId, Vec<Shortcut>>,
    layout_shares_surplus_without_expanding: bool,
    layout_shrinks_unexpanded_tracks: bool,
}

impl DummyBackend {
    pub fn new() -> Self {
        Self {
            updates: Vec::new(),
            event_handler: None,
            nodes: HashMap::new(),
            prop_store: HashMap::new(),
            clipboard: None,
            running: false,
            context_menu_response: None,
            last_context_menu_items: Vec::new(),
            context_menu_calls: 0,
            last_msgbox: None,
            widget_shortcuts: HashMap::new(),
            layout_shares_surplus_without_expanding: true,
            layout_shrinks_unexpanded_tracks: false,
        }
    }

    /// Configure the headless backend for mobile layout semantics: compact
    /// layouts keep their natural size and overflowing non-expanding tracks
    /// shrink toward their MinSizeHint. Defaults preserve desktop behaviour.
    pub fn set_mobile_layout(&mut self, mobile: bool) {
        self.layout_shares_surplus_without_expanding = !mobile;
        self.layout_shrinks_unexpanded_tracks = mobile;
    }

    pub fn fire_event(&mut self, id: EltId, event: Event) {
        if let Some(mut h) = self.event_handler.take() {
            h(self, id, event);
            self.event_handler = Some(h);
        }
    }

    pub fn fire_prop_changed(&mut self, id: EltId, prop: crate::types::Prop) {
        self.updates.push(OutboundUpdate::PropChanged { id, prop });
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn stop(&mut self) {
        self.running = false;
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn node_kind(&self, id: EltId) -> Option<WidgetKind> {
        self.nodes.get(&id).copied()
    }

    pub fn prop_value(&self, id: EltId, kind: PropKind) -> Option<&PropValue> {
        self.prop_store
            .get(&id)
            .and_then(|props| props.iter().find(|(k, _)| *k == kind).map(|(_, v)| v))
    }

    /// Configure the next `show_context_menu` call to choose `response` (or
    /// cancel when `None`). Used by headless tests to exercise popup dispatch.
    pub fn set_context_menu_response(&mut self, response: Option<usize>) {
        self.context_menu_response = response;
    }

    /// The filtered items passed to the most recent `show_context_menu` call.
    pub fn last_context_menu_items(&self) -> &[MenuItem] {
        &self.last_context_menu_items
    }

    /// How many times `show_context_menu` has been invoked.
    pub fn context_menu_calls(&self) -> usize {
        self.context_menu_calls
    }

    /// The last message box shown through the headless backend.
    pub fn last_msgbox(&self) -> Option<&(MsgBoxKind, String, String)> {
        self.last_msgbox.as_ref()
    }

    /// The widget-scoped shortcuts currently installed for a node.
    pub fn widget_shortcuts(&self, id: EltId) -> Option<&[Shortcut]> {
        self.widget_shortcuts.get(&id).map(Vec::as_slice)
    }
}

impl Services for DummyBackend {
    fn push_updates(&mut self, updates: Vec<InboundUpdate>) {
        for u in updates {
            match u {
                InboundUpdate::Create {
                    id,
                    parent: _,
                    kind,
                } => {
                    self.nodes.insert(id, kind);
                }
                InboundUpdate::Destroy { id } => {
                    self.nodes.remove(&id);
                    self.prop_store.remove(&id);
                    self.widget_shortcuts.remove(&id);
                }
                InboundUpdate::SetProp {
                    id,
                    prop: (kind, value),
                } => {
                    let props = self.prop_store.entry(id).or_default();
                    if let Some(e) = props.iter_mut().find(|(k, _)| *k == kind) {
                        e.1 = value;
                    } else {
                        props.push((kind, value));
                    }
                }
                InboundUpdate::SetCell { .. } => {
                    // No native table in the headless backend.
                }
                InboundUpdate::SetShortcuts { id, shortcuts } => {
                    if shortcuts.is_empty() {
                        self.widget_shortcuts.remove(&id);
                    } else {
                        self.widget_shortcuts.insert(id, shortcuts);
                    }
                }
            }
        }
    }

    fn pull_updates(&mut self) -> Vec<OutboundUpdate> {
        std::mem::take(&mut self.updates)
    }

    fn process_events(&mut self) {
        // Dummy: no events to process
    }

    fn layout_shares_surplus_without_expanding(&self) -> bool {
        self.layout_shares_surplus_without_expanding
    }

    fn layout_shrinks_unexpanded_tracks(&self) -> bool {
        self.layout_shrinks_unexpanded_tracks
    }

    // Headless: no real window, so layout falls back to the declared size.
    fn content_size(&self) -> Option<(i32, i32)> {
        None
    }

    // Headless: there is no event loop to run, so a modal is never accepted —
    // callers drive the outcome through `dialog_accept`/`dialog_cancel`.
    fn exec_modal(&mut self, _id: EltId) -> bool {
        false
    }

    fn end_modal(&mut self, _accept: bool) {}

    fn query(&self, id: EltId, what: crate::types::QueryKind) -> (i32, i32) {
        let kind = self.nodes.get(&id).copied();
        let text = self
            .prop_store
            .get(&id)
            .and_then(|props| {
                props
                    .iter()
                    .find(|(k, _)| *k == crate::types::PropKind::Text)
            })
            .and_then(|(_, v)| match v {
                crate::types::PropValue::Text(s) => Some(s.as_str()),
                _ => None,
            })
            .unwrap_or("");
        match what {
            crate::types::QueryKind::SizeHint => match kind {
                Some(crate::tree::WidgetKind::Button) => (text.len() as i32 * 7 + 20, 28),
                Some(crate::tree::WidgetKind::TextField) => (120, 24),
                Some(crate::tree::WidgetKind::Table) => (200, 150),
                Some(crate::tree::WidgetKind::ScrollBar) => (20, 100),
                Some(crate::tree::WidgetKind::Spacer) => (0, 0),
                Some(crate::tree::WidgetKind::HLine) => (0, 2),
                Some(crate::tree::WidgetKind::VLine) => (2, 0),
                _ => (text.len() as i32 * 7 + 4, 20),
            },
            crate::types::QueryKind::MinSizeHint => match kind {
                Some(crate::tree::WidgetKind::Table) => (80, 60),
                Some(crate::tree::WidgetKind::ScrollBar) => (16, 60),
                Some(crate::tree::WidgetKind::Spacer) => (0, 0),
                Some(crate::tree::WidgetKind::HLine) => (0, 2),
                Some(crate::tree::WidgetKind::VLine) => (2, 0),
                _ => (40, 20),
            },
        }
    }

    fn msgbox(&mut self, kind: MsgBoxKind, title: &str, msg: &str) {
        self.last_msgbox = Some((kind, title.to_string(), msg.to_string()));
        println!("[msgbox {:?}] {}: {}", kind, title, msg);
    }

    fn confirm(&mut self, title: &str, msg: &str) -> bool {
        println!("[confirm] {}: {}", title, msg);
        false
    }

    fn open_file_dialog(&mut self, title: &str, _filter: &str) -> Option<PathBuf> {
        println!("[open_file_dialog] {}", title);
        None
    }

    fn save_file_dialog(&mut self, title: &str, _filter: &str) -> Option<PathBuf> {
        println!("[save_file_dialog] {}", title);
        None
    }

    fn pick_directory_dialog(&mut self, title: &str) -> Option<PathBuf> {
        println!("[pick_directory_dialog] {}", title);
        None
    }

    fn set_clipboard_text(&mut self, text: &str) {
        println!("[clipboard] {}", text);
        self.clipboard = Some(text.to_string());
    }

    fn get_clipboard_text(&mut self) -> Option<String> {
        self.clipboard.clone()
    }

    fn show_context_menu(&mut self, items: &[MenuItem]) -> Option<usize> {
        self.context_menu_calls += 1;
        self.last_context_menu_items = items.to_vec();
        println!("[context_menu]");
        for (i, item) in items.iter().enumerate() {
            println!("  {}: {}", i, item.label);
        }
        self.context_menu_response
            .take()
            .filter(|&index| index < items.len())
    }

    fn color_dialog(&mut self, _initial: crate::types::Color) -> Option<crate::types::Color> {
        println!("[color_dialog]");
        None
    }

    fn font_dialog(&mut self, _initial: crate::types::Font) -> Option<crate::types::Font> {
        println!("[font_dialog]");
        None
    }

    fn input_text(
        &mut self,
        title: &str,
        label: &str,
        _initial: &str,
        _password: bool,
    ) -> Option<String> {
        println!("[input_text] {}: {}", title, label);
        None
    }

    fn input_int(
        &mut self,
        title: &str,
        label: &str,
        _initial: i64,
        _min: i64,
        _max: i64,
        _step: i64,
    ) -> Option<i64> {
        println!("[input_int] {}: {}", title, label);
        None
    }

    fn input_double(
        &mut self,
        title: &str,
        label: &str,
        _initial: f64,
        _min: f64,
        _max: f64,
        _decimals: i32,
    ) -> Option<f64> {
        println!("[input_double] {}: {}", title, label);
        None
    }

    fn input_item(
        &mut self,
        title: &str,
        label: &str,
        items: &[String],
        _current: usize,
        _editable: bool,
    ) -> Option<usize> {
        println!("[input_item] {}: {} ({} items)", title, label, items.len());
        None
    }

    fn progress_dialog_open(
        &mut self,
        title: &str,
        label: &str,
        _min: i64,
        _max: i64,
        _cancelable: bool,
    ) -> u64 {
        println!("[progress_dialog_open] {}: {}", title, label);
        0
    }

    fn progress_dialog_set_value(&mut self, id: u64, value: i64, label: &str) {
        println!("[progress_dialog_set_value] {id}: {value} {label}");
    }

    fn progress_dialog_cancelled(&self, _id: u64) -> bool {
        false
    }

    fn progress_dialog_close(&mut self, id: u64) -> bool {
        println!("[progress_dialog_close] {id}");
        false
    }

    fn window_handle(&self) -> WindowHandle {
        WindowHandle::NULL
    }

    fn wake(&self) {}

    fn waker(&self) -> crate::mpsc::Waker {
        crate::mpsc::Waker::noop()
    }

    fn install_shortcuts(&mut self, _root: EltId, _shortcuts: &[crate::shortcut::Shortcut]) {}

    fn install_menu_bar(&mut self, _root: EltId, _entries: &[crate::menu::MenuBarEntry]) {}

    fn install_tool_bar(&mut self, _root: EltId, _config: &crate::toolbar::ToolBarConfig) {}

    fn install_tray_icon(&mut self, _root: EltId, _config: &crate::tray::TrayIconConfig) {}

    fn quit(&mut self) {
        self.running = false;
    }
}

impl Backend for DummyBackend {
    fn set_event_handler<F>(&mut self, f: F)
    where
        F: FnMut(&mut DummyBackend, EltId, Event) + 'static,
    {
        self.event_handler = Some(Box::new(f));
    }

    fn unmask_event(&mut self, _id: EltId, _kind: EventKind) {}

    fn show_window(&mut self) {}

    fn run_event_loop(&mut self) {
        self.running = true;
        while self.running {
            // In test mode, this returns immediately after one iteration
            // In interactive mode, it would read from stdin
            break;
        }
    }
}

impl Default for DummyBackend {
    fn default() -> Self {
        Self::new()
    }
}
