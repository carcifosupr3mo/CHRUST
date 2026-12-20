//! Browser shortcuts that must work even when the page has the focus (§5.1.3).

/// Modifier state of a key press.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// A key press captured from a WebView (`AcceleratorKeyPressed`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPress {
    pub vk: u32,
    pub mods: Mods,
}

pub const VK_TAB: u32 = 0x09;
pub const VK_ESCAPE: u32 = 0x1B;
pub const VK_LEFT: u32 = 0x25;
pub const VK_RIGHT: u32 = 0x27;
pub const VK_F5: u32 = 0x74;
pub const VK_F6: u32 = 0x75;
pub const VK_F11: u32 = 0x7A;
pub const VK_F12: u32 = 0x7B;
pub const VK_OEM_PLUS: u32 = 0xBB;
pub const VK_OEM_COMMA: u32 = 0xBC;
pub const VK_OEM_MINUS: u32 = 0xBD;

/// True when the browser (not the page) owns this key combination.
pub fn is_browser_shortcut(k: KeyPress) -> bool {
    let m = k.mods;
    let letter = |c: char| k.vk == c.to_ascii_uppercase() as u32;
    let digit = (0x31..=0x39).contains(&k.vk);
    match (m.ctrl, m.shift, m.alt) {
        (true, false, false) => {
            ['t', 'w', 'l', 'k', 'f', 'r', 'd', 'h', 'j', 'b']
                .iter()
                .any(|c| letter(*c))
                || k.vk == VK_TAB
                || digit
                || k.vk == VK_F5
                || k.vk == VK_OEM_PLUS
                || k.vk == VK_OEM_MINUS
                || k.vk == 0x30
                || k.vk == VK_OEM_COMMA
        }
        (true, true, false) => ['t', 'b', 's'].iter().any(|c| letter(*c)) || k.vk == VK_TAB,
        (true, false, true) => digit,
        (false, false, true) => k.vk == VK_LEFT || k.vk == VK_RIGHT || letter('d'),
        (false, false, false) => matches!(k.vk, VK_F5 | VK_F6 | VK_F11 | VK_F12),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kp(vk: u32, ctrl: bool, shift: bool, alt: bool) -> KeyPress {
        KeyPress {
            vk,
            mods: Mods { ctrl, shift, alt },
        }
    }

    #[test]
    fn browser_owns_these() {
        assert!(is_browser_shortcut(kp('T' as u32, true, false, false)));
        assert!(is_browser_shortcut(kp('T' as u32, true, true, false)));
        assert!(is_browser_shortcut(kp(VK_F5, false, false, false)));
        assert!(is_browser_shortcut(kp(VK_LEFT, false, false, true)));
        assert!(is_browser_shortcut(kp(0x31, true, false, true)));
    }

    #[test]
    fn page_keeps_these() {
        assert!(!is_browser_shortcut(kp('C' as u32, true, false, false)));
        assert!(!is_browser_shortcut(kp('V' as u32, true, false, false)));
        assert!(!is_browser_shortcut(kp('A' as u32, false, false, false)));
        assert!(!is_browser_shortcut(kp('P' as u32, true, false, false)));
    }
}
