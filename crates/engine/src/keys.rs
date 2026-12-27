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
    /// Altro tasto che deve essere gia' giu' (combinazioni con due tasti).
    pub with: Option<u32>,
}

/// La combinazione del browser (non della pagina) che scatta con questo tasto. Quelle con due
/// tasti (`held` dice se il secondo e' giu') vincono su quelle con uno solo. `alt_gr`: Alt destro, che sulle tastiere
/// europee scrive caratteri (AltGr = Ctrl+Alt) e non e' mai una scorciatoia.
pub fn reserved(
    list: &[Reserved],
    key: KeyPress,
    editing: bool,
    alt_gr: bool,
    held: impl Fn(u32) -> bool,
) -> Option<Reserved> {
    if alt_gr && key.mods.ctrl {
        return None;
    }
    list.iter()
        .filter(|r| r.key == key && !(editing && r.yields_to_editor))
        .filter(|r| r.with.is_none_or(&held))
        .max_by_key(|r| r.with.is_some())
        .copied()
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

    fn is_reserved(list: &[Reserved], key: KeyPress, editing: bool, alt_gr: bool) -> bool {
        reserved(list, key, editing, alt_gr, |_| false).is_some()
    }

    #[test]
    fn two_key_combinations_need_both_keys() {
        let one = Reserved {
            key: press('P', true, false),
            yields_to_editor: false,
            with: None,
        };
        let two = Reserved {
            with: Some(0x20),
            ..one
        };
        let find = |list: &[Reserved], space: bool| {
            reserved(list, one.key, false, false, |vk| space && vk == 0x20)
        };
        assert_eq!(find(&[two], false), None);
        assert_eq!(find(&[two], true), Some(two));
        // la stessa combinazione con un tasto solo resta usabile da sola
        assert_eq!(find(&[two, one], false), Some(one));
        assert_eq!(find(&[two, one], true), Some(two));
        assert_eq!(find(&[one, two], true), Some(two));
    }

    #[test]
    fn editors_and_alt_gr_keep_their_keys() {
        let list = [
            Reserved {
                key: press('B', true, false),
                yields_to_editor: true,
                with: None,
            },
            Reserved {
                key: press('T', true, false),
                yields_to_editor: false,
                with: None,
            },
            Reserved {
                key: press('5', true, true),
                yields_to_editor: false,
                with: None,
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
