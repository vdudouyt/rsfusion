#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Delete,
    Escape,
    Enter,
    Tab,
    Backspace,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Left,
    Right,
    Up,
    Down,
    F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12,
}

impl Key {
    pub fn parse(s: &str) -> Option<Key> {
        match s {
            "Delete" => Some(Key::Delete),
            "Escape" | "Esc" => Some(Key::Escape),
            "Enter" | "Return" => Some(Key::Enter),
            "Tab" => Some(Key::Tab),
            "Backspace" => Some(Key::Backspace),
            "Insert" => Some(Key::Insert),
            "Home" => Some(Key::Home),
            "End" => Some(Key::End),
            "PageUp" | "PgUp" => Some(Key::PageUp),
            "PageDown" | "PgDown" => Some(Key::PageDown),
            "Left" => Some(Key::Left),
            "Right" => Some(Key::Right),
            "Up" => Some(Key::Up),
            "Down" => Some(Key::Down),
            "F1" => Some(Key::F1), "F2" => Some(Key::F2), "F3" => Some(Key::F3),
            "F4" => Some(Key::F4), "F5" => Some(Key::F5), "F6" => Some(Key::F6),
            "F7" => Some(Key::F7), "F8" => Some(Key::F8), "F9" => Some(Key::F9),
            "F10" => Some(Key::F10), "F11" => Some(Key::F11), "F12" => Some(Key::F12),
            s if s.len() == 1 => Some(Key::Char(s.chars().next().unwrap())),
            _ => None,
        }
    }

    pub fn to_qt_string(&self) -> String {
        match self {
            Key::Char(c) => c.to_uppercase().to_string(),
            Key::Delete => "Delete".to_string(),
            Key::Escape => "Esc".to_string(),
            Key::Enter => "Return".to_string(),
            Key::Tab => "Tab".to_string(),
            Key::Backspace => "Backspace".to_string(),
            Key::Insert => "Insert".to_string(),
            Key::Home => "Home".to_string(),
            Key::End => "End".to_string(),
            Key::PageUp => "PgUp".to_string(),
            Key::PageDown => "PgDown".to_string(),
            Key::Left => "Left".to_string(),
            Key::Right => "Right".to_string(),
            Key::Up => "Up".to_string(),
            Key::Down => "Down".to_string(),
            Key::F1 => "F1".to_string(), Key::F2 => "F2".to_string(),
            Key::F3 => "F3".to_string(), Key::F4 => "F4".to_string(),
            Key::F5 => "F5".to_string(), Key::F6 => "F6".to_string(),
            Key::F7 => "F7".to_string(), Key::F8 => "F8".to_string(),
            Key::F9 => "F9".to_string(), Key::F10 => "F10".to_string(),
            Key::F11 => "F11".to_string(), Key::F12 => "F12".to_string(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Modifiers {
    pub fn parse(s: &str) -> Self {
        let mut m = Modifiers::default();
        for part in s.split('|') {
            match part.trim() {
                "Ctrl" => m.ctrl = true,
                "Shift" => m.shift = true,
                "Alt" => m.alt = true,
                _ => {}
            }
        }
        m
    }
}

#[derive(Clone, Debug)]
pub struct Shortcut {
    pub key: Key,
    pub mods: Modifiers,
    pub action: Option<String>,
}

impl Shortcut {
    pub fn new(key: Key, mods: Modifiers, action: impl Into<String>) -> Self {
        Self { key, mods, action: Some(action.into()) }
    }

    pub fn key_sequence_string(&self) -> String {
        let mut s = String::new();
        if self.mods.ctrl { s.push_str("Ctrl+"); }
        if self.mods.alt { s.push_str("Alt+"); }
        if self.mods.shift { s.push_str("Shift+"); }
        s.push_str(&self.key.to_qt_string());
        s
    }
}
