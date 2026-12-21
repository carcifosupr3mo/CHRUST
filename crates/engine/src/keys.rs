//! Tasti premuti dentro una pagina che spettano al browser. L'elenco arriva dall'app, che lo
//! ricava dalla stessa tabella usata per la finestra (`ui::shortcuts`).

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

/// Combinazione riservata al browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reserved {
    pub key: KeyPress,
    /// Resta alla pagina mentre si scrive in un editor (grassetto, collegamento).
    pub yields_to_editor: bool,
}

/// Il browser (non la pagina) gestisce questo tasto? `alt_gr`: Alt destro, che sulle tastiere
/// europee scrive caratteri (AltGr = Ctrl+Alt) e non e' mai una scorciatoia.
pub fn is_reserved(list: &[Reserved], key: KeyPress, editing: bool, alt_gr: bool) -> bool {
    !(alt_gr && key.mods.ctrl)
        && list
            .iter()
            .any(|r| r.key == key && !(editing && r.yields_to_editor))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(vk: char, ctrl: bool, alt: bool) -> KeyPress {
        KeyPress {
            vk: vk as u32,
            mods: Mods {
                ctrl,
                shift: false,
                alt,
            },
        }
    }

    #[test]
    fn editors_and_alt_gr_keep_their_keys() {
        let list = [
            Reserved {
                key: press('B', true, false),
                yields_to_editor: true,
            },
            Reserved {
                key: press('T', true, false),
                yields_to_editor: false,
            },
            Reserved {
                key: press('5', true, true),
                yields_to_editor: false,
            },
        ];
        assert!(is_reserved(&list, press('B', true, false), false, false));
        assert!(!is_reserved(&list, press('B', true, false), true, false));
        assert!(is_reserved(&list, press('T', true, false), true, false));
        assert!(!is_reserved(&list, press('C', true, false), false, false));
        // AltGr+5 sulla tastiera italiana e' un carattere, Ctrl+Alt+5 il quinto workspace
        assert!(is_reserved(&list, press('5', true, true), false, false));
        assert!(!is_reserved(&list, press('5', true, true), false, true));
    }
}
