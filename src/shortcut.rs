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
    /// Parse the strict portable modifier vocabulary: empty, or a
    /// pipe-separated list of `Ctrl`, `Shift`, and `Alt`. Duplicate tokens are
    /// idempotent; empty or unknown tokens are rejected.
    pub fn try_parse(s: &str) -> Result<Self, String> {
        let mut m = Modifiers::default();
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return Ok(m);
        }
        for part in trimmed.split('|') {
            let token = part.trim();
            match token {
                "Ctrl" => m.ctrl = true,
                "Shift" => m.shift = true,
                "Alt" => m.alt = true,
                "" => {
                    return Err(format!(
                        "empty shortcut modifier token in `{s}`; expected Ctrl, Shift or Alt"
                    ))
                }
                other => {
                    return Err(format!(
                        "unknown shortcut modifier `{other}` in `{s}`; expected Ctrl, Shift or Alt"
                    ))
                }
            }
        }
        Ok(m)
    }

    /// Strict parser used by the builder APIs; invalid tokens panic with a
    /// clear message instead of silently becoming an unmodified key.
    pub fn parse(s: &str) -> Self {
        Self::try_parse(s).unwrap_or_else(|err| panic!("invalid shortcut modifiers: {err}"))
    }

    /// Exact modifier match. `meta` stands for platform modifiers outside the
    /// portable Ctrl/Alt/Shift vocabulary (Qt Meta/Command, Windows keys,
    /// macOS physical Control); any such modifier prevents a match because
    /// `mods="…"` only names the portable bits. Keypad and lock states are not
    /// part of this check.
    pub fn matches(self, ctrl: bool, shift: bool, alt: bool, meta: bool) -> bool {
        self.ctrl == ctrl && self.shift == shift && self.alt == alt && !meta
    }
}

/// Compare shortcut keys. Letters compare case-insensitively because declared
/// `"Z"` and physical `z` represent the same shortcut; non-character keys must
/// match exactly.
pub fn keys_match(declared: Key, pressed: Key) -> bool {
    match (declared, pressed) {
        (Key::Char(a), Key::Char(b)) => a == b || a.eq_ignore_ascii_case(&b),
        (a, b) => a == b,
    }
}

/// Parse a toolbar/menu shortcut spelling (`"Ctrl+O"`, `"Alt+F4"`,
/// `"Shift+2"`, `"Ctrl+Shift++"`) into a portable key/modifier pair.
///
/// This is the shared parser for every native port. Modifier aliases are
/// case-insensitive: `Ctrl`, `Control`, `Cmd`, `Command`, `Meta`, `Super`,
/// `Hyper` and `Mod4` map onto the portable Ctrl bit (physical Meta remains an
/// extra modifier in matching and blocks a match); `Alt` and `Option` map to
/// Alt; `Shift` maps to Shift. Unknown modifier tokens are ignored for this
/// spec grammar, while malformed trailing separators (`"Ctrl+"`,
/// `"Ctrl+Shift+"`) return `None`.
#[cfg_attr(
    not(any(
        rsfusion_android,
        rsfusion_ios,
        rsfusion_appkit,
        rsfusion_gtk3,
        rsfusion_haiku,
        rsfusion_qt5
    )),
    allow(dead_code)
)]
pub(crate) fn parse_spec(text: &str) -> Option<(Key, Modifiers)> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let (mods_text, key_text) = if text == "+" {
        ("", "+")
    } else if let Some(prefix) = text.strip_suffix("++") {
        (prefix, "+")
    } else if let Some(index) = text.rfind('+') {
        (&text[..index], &text[index + 1..])
    } else {
        ("", text)
    };
    let key_text = key_text.trim();
    if key_text.is_empty() {
        return None;
    }
    let key = Key::parse(key_text).or_else(|| {
        if key_text.eq_ignore_ascii_case("Space") {
            Some(Key::Char(' '))
        } else if key_text.eq_ignore_ascii_case("Plus") {
            Some(Key::Char('+'))
        } else {
            None
        }
    })?;
    let mut mods = Modifiers::default();
    if !mods_text.trim().is_empty() {
        for part in mods_text.split('+') {
            let token = part.trim();
            if token.is_empty() {
                return None;
            }
            let token = token.to_ascii_lowercase();
            match token.as_str() {
                "ctrl" | "control" | "cmd" | "command" | "meta" | "super" | "hyper"
                | "mod4" => mods.ctrl = true,
                "alt" | "option" => mods.alt = true,
                "shift" => mods.shift = true,
                _ => {}
            }
        }
    }
    Some((key, mods))
}

/// Format a portable key/modifier pair in the spelling Qt's `QKeySequence`
/// portable-text parser accepts.
pub(crate) fn sequence_string(key: Key, mods: Modifiers) -> String {
    let mut s = String::new();
    if mods.ctrl {
        s.push_str("Ctrl+");
    }
    if mods.alt {
        s.push_str("Alt+");
    }
    if mods.shift {
        s.push_str("Shift+");
    }
    s.push_str(&key.to_qt_string());
    s
}

/// Deterministic precedence for two candidate widget-shortcut targets on the
/// same focus ancestry chain: an exact target wins, otherwise the deeper
/// (descendant) target wins. Used by the Win32 port when several shortcut
/// targets are ancestors of the focused control.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn target_precedes(
    candidate_exact: bool,
    best_exact: bool,
    candidate_below_best: bool,
    best_below_candidate: bool,
) -> bool {
    if candidate_exact != best_exact {
        return candidate_exact;
    }
    if candidate_below_best != best_below_candidate {
        return candidate_below_best;
    }
    false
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

    /// Whether this shortcut matches a pressed key and exact modifier state.
    /// `meta` must be true for modifiers outside Ctrl/Alt/Shift (see
    /// [`Modifiers::matches`]).
    pub fn matches_pressed(
        &self,
        key: Key,
        ctrl: bool,
        shift: bool,
        alt: bool,
        meta: bool,
    ) -> bool {
        self.mods.matches(ctrl, shift, alt, meta) && keys_match(self.key, key)
    }

    pub fn key_sequence_string(&self) -> String {
        sequence_string(self.key, self.mods)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_match_exactly_and_ignore_no_extra_modifier() {
        let enter = Shortcut::new(Key::Enter, Modifiers::default(), "send");
        assert!(enter.matches_pressed(Key::Enter, false, false, false, false));
        assert!(!enter.matches_pressed(Key::Enter, false, true, false, false));
        assert!(!enter.matches_pressed(Key::Enter, true, false, false, false));
        assert!(!enter.matches_pressed(Key::Enter, false, false, true, false));
        assert!(!enter.matches_pressed(Key::Enter, false, false, false, true));

        let ctrl_shift = Shortcut::new(
            Key::Char('z'),
            Modifiers::parse("Ctrl|Shift"),
            "redo",
        );
        assert!(ctrl_shift.matches_pressed(Key::Char('Z'), true, true, false, false));
        assert!(!ctrl_shift.matches_pressed(Key::Char('Z'), true, false, false, false));
        assert!(!ctrl_shift.matches_pressed(Key::Char('Z'), true, true, false, true));
    }

    #[test]
    fn modifiers_parse_rejects_unknown_and_empty_tokens() {
        assert_eq!(Modifiers::try_parse("").unwrap(), Modifiers::default());
        assert_eq!(Modifiers::try_parse("  ").unwrap(), Modifiers::default());
        assert_eq!(
            Modifiers::try_parse(" Ctrl | Shift ").unwrap(),
            Modifiers {
                ctrl: true,
                shift: true,
                alt: false
            }
        );
        // Duplicate tokens are idempotent rather than becoming a plain key.
        assert_eq!(
            Modifiers::try_parse("Ctrl|Ctrl").unwrap(),
            Modifiers {
                ctrl: true,
                shift: false,
                alt: false
            }
        );
        for bad in ["Ctlr", "Ctrl|Bogus", "Ctrl|", "|Shift", "Ctrl||Alt"] {
            let err = Modifiers::try_parse(bad).unwrap_err();
            assert!(
                err.contains("modifier") || err.contains("empty"),
                "unexpected error for {bad:?}: {err}"
            );
        }
        let panic = std::panic::catch_unwind(|| Modifiers::parse("Ctlr")).unwrap_err();
        let message = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap_or("");
        assert!(message.contains("unknown shortcut modifier `Ctlr`"), "{message}");
    }

    #[test]
    fn nested_target_precedence_prefers_exact_then_deepest() {
        // Exact beats an ancestor.
        assert!(target_precedes(true, false, false, false));
        assert!(!target_precedes(false, true, false, false));
        // A deeper descendant beats its ancestor.
        assert!(target_precedes(false, false, true, false));
        assert!(!target_precedes(false, false, false, true));
        // Unrelated/same-depth candidates keep the existing choice stable.
        assert!(!target_precedes(false, false, false, false));
    }

    #[test]
    fn enter_and_keypad_enter_parse_to_the_same_key() {
        assert_eq!(Key::parse("Enter"), Some(Key::Enter));
        assert_eq!(Key::parse("Return"), Some(Key::Enter));
    }

    #[test]
    fn toolbar_specs_handle_escaped_plus_and_reject_trailing_plus() {
        assert_eq!(parse_spec("+"), Some((Key::Char('+'), Modifiers::default())));
        assert_eq!(
            parse_spec("Ctrl++"),
            Some((Key::Char('+'), Modifiers::parse("Ctrl")))
        );
        assert_eq!(
            parse_spec("Ctrl+Shift++"),
            Some((Key::Char('+'), Modifiers::parse("Ctrl|Shift")))
        );
        assert_eq!(parse_spec("Ctrl+"), None);
        assert_eq!(parse_spec("Ctrl+Shift+"), None);
        assert_eq!(parse_spec("Ctrl+O"), Some((Key::Char('O'), Modifiers::parse("Ctrl"))));
    }

    #[test]
    fn toolbar_specs_capture_shifted_character_intent() {
        // `Shift+2` names the physical/base key; Android resolves its key event
        // unicode to '@'. `Shift+@` names the resulting character explicitly.
        assert_eq!(
            parse_spec("Shift+2"),
            Some((Key::Char('2'), Modifiers::parse("Shift")))
        );
        assert_eq!(
            parse_spec("Shift+@"),
            Some((Key::Char('@'), Modifiers::parse("Shift")))
        );
        assert_eq!(
            parse_spec("Shift+="),
            Some((Key::Char('='), Modifiers::parse("Shift")))
        );
        assert_eq!(
            parse_spec("Shift++"),
            Some((Key::Char('+'), Modifiers::parse("Shift")))
        );
        assert_eq!(
            parse_spec("Ctrl+Shift++"),
            Some((Key::Char('+'), Modifiers::parse("Ctrl|Shift")))
        );
        assert_eq!(parse_spec("Ctrl+++"), None);
        assert_eq!(parse_spec("Ctrl+Shift+++"), None);
        assert_eq!(
            parse_spec("Meta+Q"),
            Some((Key::Char('Q'), Modifiers::parse("Ctrl")))
        );
        assert_eq!(
            parse_spec("ctrl+space"),
            Some((Key::Char(' '), Modifiers::parse("Ctrl")))
        );
        assert_eq!(
            parse_spec("Super+Plus"),
            Some((Key::Char('+'), Modifiers::parse("Ctrl")))
        );
        assert_eq!(
            parse_spec("Mod4+Hyper+F5"),
            Some((Key::F5, Modifiers::parse("Ctrl")))
        );
    }
}
