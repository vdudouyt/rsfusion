use crate::menu::{Menu, MenuBarEntry, MenuContext};
use crate::mpsc::Waker;
use crate::shortcut::Shortcut;
use crate::toolbar::ToolBarConfig;
use crate::tray::TrayIconConfig;
use crate::tree::WidgetTree;
use crate::types::{Bound, Prop, WindowConfig};

pub trait View {
    /// Configure the controller before its tree is first built. The backend is
    /// already active here, so style-dependent metrics can be queried and stored
    /// in scalars that the first build reads.
    fn prepare(&mut self) {}
    fn view(&mut self) -> WidgetTree;

    fn eval_binding(&self, id: usize) -> Bound {
        unreachable!("no binding {id}")
    }
    fn eval_condition(&self, _id: usize) -> bool {
        true
    }
    fn dirty_fields(&self) -> Vec<usize> {
        Vec::new()
    }
    fn clear_dirty(&mut self) {}
    fn apply_prop_change(&mut self, _field: usize, _prop: Prop) {}
    fn sync_collections(&mut self, _tree: &mut WidgetTree) {}
    /// Fallback for native menu actions left as a plain `<MenuItem onpressed="name">`.
    /// The argument is that action name.
    fn handle_menu_action(&mut self, _action: &str) {}
    /// Dispatch a context-menu action registered with `<ContextMenu>` and a
    /// typed handler receiving [`MenuContext`]. Returns `true` when handled;
    /// otherwise the runner falls back to [`handle_menu_action`](Self::handle_menu_action).
    fn handle_context_menu_action(&mut self, _action: &str, _context: MenuContext) -> bool {
        false
    }
    fn handle_shortcut(&mut self, _action: &str) {}
    /// `oninit=` — runs once, after the window is on screen and before the
    /// event loop starts, so it can open a dialog over a window that exists.
    fn on_init(&mut self) {}

    fn window_config(&self) -> Option<WindowConfig> {
        None
    }
    fn menus(&self) -> Vec<Menu> {
        Vec::new()
    }
    fn menu_bar(&self) -> Vec<MenuBarEntry> {
        Vec::new()
    }
    fn tool_bar(&self) -> Option<ToolBarConfig> {
        None
    }
    fn tray_icon(&self) -> Option<TrayIconConfig> {
        None
    }
    fn shortcuts(&self) -> Vec<Shortcut> {
        Vec::new()
    }
    fn drain_messages(&mut self) -> bool {
        false
    }
    fn register_mpsc_wake(&self, _wake: Waker) {}
    fn unregister_mpsc_wake(&self) {}
}
