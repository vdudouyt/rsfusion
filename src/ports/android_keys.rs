//! Portable Android key-code to shortcut-token mapping. Kept platform-neutral
//! so the mapping can be unit-tested on the host.

fn is_iso_control(code: i32) -> bool {
    (0..=0x1f).contains(&code) || (0x7f..=0x9f).contains(&code)
}

fn named_key_token(key_code: i32) -> Option<&'static str> {
    // Android KeyEvent key codes.
    Some(match key_code {
        111 | 4 => "Escape",
        66 | 160 => "Enter",
        61 => "Tab",
        67 => "Backspace",
        112 => "Delete",
        124 => "Insert",
        122 => "Home",
        123 => "End",
        92 => "PageUp",
        93 => "PageDown",
        21 => "Left",
        22 => "Right",
        19 => "Up",
        20 => "Down",
        131 => "F1",
        132 => "F2",
        133 => "F3",
        134 => "F4",
        135 => "F5",
        136 => "F6",
        137 => "F7",
        138 => "F8",
        139 => "F9",
        140 => "F10",
        141 => "F11",
        142 => "F12",
        _ => return None,
    })
}

fn fallback_character_token(code: i32) -> Option<String> {
    let ch = match code {
        62 => " ",
        55 | 159 => ",",
        56 | 158 => ".",
        76 | 154 => "/",
        74 => ";",
        75 => "'",
        71 => "[",
        72 => "]",
        73 => "\\",
        69 | 156 => "-",
        70 | 161 => "=",
        68 => "`",
        77 => "@",
        18 => "#",
        81 | 157 => "+",
        17 | 155 => "*",
        c if (29..=54).contains(&c) => {
            return Some(((b'A' + (c - 29) as u8) as char).to_string());
        }
        c if (7..=16).contains(&c) => {
            return Some(((b'0' + (c - 7) as u8) as char).to_string());
        }
        c if (144..=153).contains(&c) => {
            return Some(((b'0' + (c - 144) as u8) as char).to_string());
        }
        _ => return None,
    };
    Some(ch.to_string())
}

pub(crate) fn key_token(key_code: i32, unicode: i32) -> Option<String> {
    if let Some(named) = named_key_token(key_code) {
        return Some(named.to_string());
    }
    if unicode > 0 && !is_iso_control(unicode) {
        if let Some(ch) = char::from_u32(unicode as u32) {
            return Some(ch.to_string());
        }
    }
    fallback_character_token(key_code)
}

#[cfg(test)]
mod tests {
    use super::key_token;

    #[test]
    fn shifted_unicode_takes_precedence_over_keycode_fallback() {
        // KEYCODE_2, KEYCODE_EQUALS, KEYCODE_PLUS with shifted unicode.
        assert_eq!(key_token(9, '@' as i32).as_deref(), Some("@"));
        assert_eq!(key_token(70, '+' as i32).as_deref(), Some("+"));
        assert_eq!(key_token(81, '+' as i32).as_deref(), Some("+"));
    }

    #[test]
    fn fallback_character_tokens_when_unicode_is_unavailable() {
        assert_eq!(key_token(9, 0).as_deref(), Some("2"));
        assert_eq!(key_token(70, 0).as_deref(), Some("="));
        assert_eq!(key_token(81, 0).as_deref(), Some("+"));
        assert_eq!(key_token(29, 0).as_deref(), Some("A"));
        assert_eq!(key_token(54, 0).as_deref(), Some("Z"));
        assert_eq!(key_token(144, 0).as_deref(), Some("0"));
        assert_eq!(key_token(153, 0).as_deref(), Some("9"));
    }

    #[test]
    fn named_keys_and_iso_controls() {
        assert_eq!(key_token(4, 0).as_deref(), Some("Escape"));
        assert_eq!(key_token(66, 0).as_deref(), Some("Enter"));
        assert_eq!(key_token(61, 0).as_deref(), Some("Tab"));
        assert_eq!(key_token(142, 0).as_deref(), Some("F12"));
        // ISO control characters are ignored in favor of keycode fallback.
        assert_eq!(key_token(66, 10).as_deref(), Some("Enter"));
    }
}
