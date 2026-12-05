use crate::tree::{EltId, Event, EventKind, InboundUpdate, OutboundUpdate, WidgetKind};
use crate::types::*;
use crate::ports::{Backend, MsgBoxKind, Services};
use crate::menu::MenuItem;
use std::collections::HashMap;
use std::path::PathBuf;

pub struct DummyBackend {
    updates: Vec<OutboundUpdate>,
    event_handler: Option<Box<dyn FnMut(&mut DummyBackend, EltId, Event)>>,
    nodes: HashMap<EltId, WidgetKind>,
    prop_store: HashMap<EltId, Vec<(PropKind, PropValue)>>,
    running: bool,
}

impl DummyBackend {
    pub fn new() -> Self {
        Self {
            updates: Vec::new(),
            event_handler: None,
            nodes: HashMap::new(),
            prop_store: HashMap::new(),
            running: false,
        }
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
}

impl Services for DummyBackend {
    fn push_updates(&mut self, updates: Vec<InboundUpdate>) {
        for u in updates {
            match u {
                InboundUpdate::Create { id, parent: _, kind } => {
                    self.nodes.insert(id, kind);
                }
                InboundUpdate::Destroy { id } => {
                    self.nodes.remove(&id);
                    self.prop_store.remove(&id);
                }
                InboundUpdate::SetProp { id, prop: (kind, value) } => {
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
            }
        }
    }

    fn pull_updates(&mut self) -> Vec<OutboundUpdate> {
        std::mem::take(&mut self.updates)
    }

    fn process_events(&mut self) {
        // Dummy: no events to process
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
        let text = self.prop_store.get(&id)
            .and_then(|props| props.iter().find(|(k, _)| *k == crate::types::PropKind::Text))
            .and_then(|(_, v)| match v {
                crate::types::PropValue::Text(s) => Some(s.as_str()),
                _ => None,
            }).unwrap_or("");
        match what {
            crate::types::QueryKind::SizeHint => match kind {
                Some(crate::tree::WidgetKind::Button) => (text.len() as i32 * 7 + 20, 28),
                Some(crate::tree::WidgetKind::TextField) => (120, 24),
                Some(crate::tree::WidgetKind::Table) => (200, 150),
                Some(crate::tree::WidgetKind::Spacer) => (0, 0),
                Some(crate::tree::WidgetKind::HLine) => (0, 2),
                Some(crate::tree::WidgetKind::VLine) => (2, 0),
                _ => (text.len() as i32 * 7 + 4, 20),
            },
            crate::types::QueryKind::MinSizeHint => match kind {
                Some(crate::tree::WidgetKind::Table) => (80, 60),
                Some(crate::tree::WidgetKind::Spacer) => (0, 0),
                Some(crate::tree::WidgetKind::HLine) => (0, 2),
                Some(crate::tree::WidgetKind::VLine) => (2, 0),
                _ => (40, 20),
            },
        }
    }

    fn msgbox(&mut self, kind: MsgBoxKind, title: &str, msg: &str) {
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
    }

    fn show_context_menu(&mut self, items: &[MenuItem]) -> Option<usize> {
        println!("[context_menu]");
        for (i, item) in items.iter().enumerate() {
            println!("  {}: {}", i, item.label);
        }
        None
    }

    fn window_handle(&self) -> WindowHandle {
        WindowHandle::NULL
    }

    fn wake(&self) {}

    fn waker(&self) -> crate::mpsc::Waker {
        crate::mpsc::Waker::noop()
    }

    fn install_shortcuts(&mut self, _root: EltId, _shortcuts: &[crate::shortcut::Shortcut]) {}

    fn install_menu_bar(
        &mut self,
        _root: EltId,
        _entries: &[crate::menu::MenuBarEntry],
    ) {
    }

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
