//! L'unica tabella delle scorciatoie: vale quando la tastiera e' nella finestra (egui) e quando
//! e' dentro una pagina (WebView2, tasti virtuali di Windows), comprese quelle personalizzate.

use crate::actions::{Action, KeyOutcome, ZoomOp};
use crate::model::NativePage;
use common::settings::Settings;
use egui::{Key, Modifiers};

/// Scorciatoie che l'utente puo' cambiare: (id, etichetta, combinazione predefinita).
pub const SHORTCUTS: &[(&str, &str, &str)] = &[
    ("new_tab", "Nuova scheda", "Ctrl+T"),
    ("new_window", "Nuova finestra", "Ctrl+N"),
    ("close_tab", "Chiudi scheda", "Ctrl+W"),
    ("reopen_tab", "Riapri scheda chiusa", "Ctrl+Maiusc+T"),
    ("reload", "Ricarica", "Ctrl+R"),
    ("back", "Indietro", "Alt+ArrowLeft"),
    ("forward", "Avanti", "Alt+ArrowRight"),
    ("next_tab", "Scheda successiva", "Ctrl+Tab"),
    ("prev_tab", "Scheda precedente", "Ctrl+Maiusc+Tab"),
    ("focus_url", "Barra indirizzi", "Ctrl+L"),
    ("palette", "Centro di comando", "Ctrl+K"),
    ("find", "Trova nella pagina", "Ctrl+F"),
    ("history", "Cronologia", "Ctrl+H"),
    ("downloads", "Download", "Ctrl+J"),
    ("bookmarks", "Segnalibri", "Ctrl+Maiusc+O"),
    ("bookmark_add", "Aggiungi ai segnalibri", "Ctrl+D"),
    ("bookmarks_bar", "Barra dei segnalibri", "Ctrl+Maiusc+B"),
    ("reader", "Modalita' lettura", "F9"),
    (
        "archive_save",
        "Salva la pagina nell'archivio",
        "Ctrl+Maiusc+E",
    ),
    ("passwords", "Password", "Ctrl+Maiusc+L"),
    ("claude", "Claude", "Ctrl+Maiusc+A"),
    ("google_panel", "Pannello Google", "Ctrl+B"),
    ("split", "Vista divisa", "Ctrl+Maiusc+S"),
    (
        "tab_layout",
        "Schede in orizzontale o in verticale",
        "Ctrl+Maiusc+V",
    ),
    ("settings", "Impostazioni", "Ctrl+Comma"),
    ("monitor", "Monitor risorse", "Maiusc+Escape"),
    ("fullscreen", "Schermo intero", "F11"),
];

/// Combinazioni fisse, in piu' rispetto a quelle sopra.
const FIXED: &[(&str, &str)] = &[
    ("focus_url", "Alt+D"),
    ("focus_url", "F6"),
    ("reload", "F5"),
    ("hard_reload", "Ctrl+F5"),
    ("devtools", "F12"),
    ("zoom_in", "Ctrl+Plus"),
    ("zoom_in", "Ctrl+Equals"),
    ("zoom_out", "Ctrl+Minus"),
    ("zoom_reset", "Ctrl+0"),
];

/// Schermata di privacy: Ctrl+Maiusc con questi due tasti giu' insieme, in qualunque ordine. E'
/// l'unica combinazione con due tasti, quindi non sta nella tabella e non si puo' cambiare.
pub const PRIVACY_KEYS: [Key; 2] = [Key::Space, Key::P];

/// La combinazione della schermata di privacy e' stata appena completata nella finestra?
pub fn privacy_chord(i: &egui::InputState) -> bool {
    PRIVACY_KEYS.iter().all(|k| i.keys_down.contains(k))
        && i.events.iter().any(|e| {
            matches!(e, egui::Event::Key { key, pressed: true, repeat: false, modifiers: m, .. }
                if PRIVACY_KEYS.contains(key) && m.command && m.shift && !m.alt)
        })
}

/// Nei testi (editor web) queste combinazioni servono alla pagina: grassetto e collegamento.
const EDITOR_KEYS: [(Modifiers, Key); 2] =
    [(Modifiers::COMMAND, Key::B), (Modifiers::COMMAND, Key::K)];

#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    pub id: String,
    pub mods: Modifiers,
    pub key: Key,
}

impl Binding {
    /// E' questa combinazione?
    pub fn is(&self, keys: &str) -> bool {
        parse_binding(keys) == Some((self.mods, self.key))
    }

    /// Mentre si scrive in un editor della pagina la combinazione resta alla pagina.
    pub fn yields_to_editor(&self) -> bool {
        EDITOR_KEYS.contains(&(self.mods, self.key))
    }
}

pub fn parse_binding(text: &str) -> Option<(Modifiers, Key)> {
    let mut m = Modifiers::NONE;
    let mut key = None;
    for part in text.split('+').map(str::trim) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "cmd" => m |= Modifiers::COMMAND,
            "alt" => m |= Modifiers::ALT,
            "maiusc" | "shift" => m |= Modifiers::SHIFT,
            _ => key = Key::from_name(part),
        }
    }
    key.map(|k| (m, k))
}

/// Testo da salvare nelle impostazioni.
pub fn format_binding(m: Modifiers, key: Key) -> String {
    let mut s = String::new();
    if m.command {
        s.push_str("Ctrl+");
    }
    if m.alt {
        s.push_str("Alt+");
    }
    if m.shift {
        s.push_str("Maiusc+");
    }
    s.push_str(key.name());
    s
}

/// Nomi da mostrare, un tasto alla volta. Vuoto se non c'e' una combinazione.
pub fn key_names(keys: &str) -> Vec<String> {
    let Some((m, key)) = parse_binding(keys) else {
        return Vec::new();
    };
    let mut out = modifier_names(m);
    out.push(
        match key {
            Key::ArrowLeft => "Sinistra",
            Key::ArrowRight => "Destra",
            Key::ArrowUp => "Su",
            Key::ArrowDown => "Giù",
            Key::Comma => ",",
            Key::Period => ".",
            Key::Plus => "+",
            Key::Minus => "-",
            Key::Equals => "=",
            Key::Escape => "Esc",
            Key::Space => "Spazio",
            Key::Enter => "Invio",
            Key::Delete => "Canc",
            Key::Insert => "Ins",
            Key::Home => "Inizio",
            Key::End => "Fine",
            Key::PageUp => "Pag su",
            Key::PageDown => "Pag giù",
            _ => key.name(),
        }
        .into(),
    );
    out
}

pub fn modifier_names(m: Modifiers) -> Vec<String> {
    [(m.command, "Ctrl"), (m.alt, "Alt"), (m.shift, "Maiusc")]
        .into_iter()
        .filter(|x| x.0)
        .map(|x| x.1.into())
        .collect()
}

/// Ctrl, Maiusc, Alt e simili: da soli non finiscono una combinazione.
pub fn is_modifier(key: Key) -> bool {
    use Key::{
        AltLeft, AltRight, ControlLeft, ControlRight, ShiftLeft, ShiftRight, SuperLeft, SuperRight,
    };
    matches!(
        key,
        ShiftLeft
            | ShiftRight
            | ControlLeft
            | ControlRight
            | AltLeft
            | AltRight
            | SuperLeft
            | SuperRight
    )
}

/// Perche' una combinazione non si puo' scegliere. `None`: va bene.
pub fn refused(m: Modifiers, key: Key) -> Option<&'static str> {
    let Some(vk) = virtual_keys(key).first().copied() else {
        return Some("Questo tasto non si può usare: provane un altro.");
    };
    let windows = match key {
        Key::F4 | Key::Space => m.alt && !m.command,
        Key::Tab => m.alt,
        Key::Escape => m.alt || m.command,
        Key::Delete => m.alt && m.command,
        _ => false,
    };
    if windows {
        return Some("Questa combinazione la usa Windows.");
    }
    let function = (0x70..=0x87).contains(&vk);
    if !m.command && !m.alt && !function && !(m.shift && key == Key::Escape) {
        return Some("Tieni premuto anche Ctrl o Alt: da solo questo tasto serve per scrivere.");
    }
    if m.command && m.shift && !m.alt && PRIVACY_KEYS.contains(&key) {
        return Some("Fa parte della combinazione della schermata di privacy.");
    }
    if m.command && !m.shift && !m.alt && matches!(key, Key::A | Key::C | Key::V | Key::X | Key::Z)
    {
        return Some("Serve per copiare, incollare e correggere mentre scrivi.");
    }
    None
}

/// Si puo' salvare? Vuoto vuol dire "nessuna combinazione".
pub fn usable(keys: &str) -> bool {
    keys.is_empty() || parse_binding(keys).is_some_and(|(m, k)| refused(m, k).is_none())
}

/// A chi appartiene gia' una combinazione.
#[derive(Debug, Clone, PartialEq)]
pub struct Taken {
    pub id: String,
    pub label: String,
}

/// L'azione, diversa da `except`, che oggi usa questa combinazione.
pub fn taken(st: &Settings, keys: &str, except: &str) -> Option<Taken> {
    let b = bindings(st)
        .into_iter()
        .find(|b| b.is(keys) && b.id != except)?;
    let known = SHORTCUTS.iter().find(|s| s.0 == b.id).map(|s| s.1);
    let label = match (known, b.id.split_once('_')) {
        (Some(label), _) => label.into(),
        (_, Some(("tab", n))) => format!("Vai alla scheda {n}"),
        (_, Some(("ws", n))) => format!("Vai al workspace {n}"),
        _ => match b.id.as_str() {
            "hard_reload" => "Ricarica completa",
            "devtools" => "Strumenti per sviluppatori",
            "zoom_in" => "Ingrandisci",
            "zoom_out" => "Riduci",
            "zoom_reset" => "Zoom normale",
            other => other,
        }
        .into(),
    };
    Some(Taken { id: b.id, label })
}

/// Combinazione effettiva (personalizzata oppure predefinita). Una salvata che non puo' funzionare,
/// come "Ctrl+ControlLeft" delle versioni precedenti, non conta.
pub fn effective_binding(st: &Settings, id: &str) -> String {
    st.shortcuts
        .iter()
        .find(|s| s.action == id && usable(&s.keys))
        .map(|s| s.keys.clone())
        .or_else(|| {
            SHORTCUTS
                .iter()
                .find(|s| s.0 == id)
                .map(|s| s.2.to_string())
        })
        .unwrap_or_default()
}

/// Tutte le combinazioni attive: personalizzabili, fisse, schede 1-9 e workspace 1-9. A parita'
/// di combinazione vince la prima, cioe' quella scelta dall'utente.
pub fn bindings(st: &Settings) -> Vec<Binding> {
    let mut out: Vec<Binding> = Vec::new();
    let mut add = |id: &str, keys: &str| {
        if let Some((mods, key)) = parse_binding(keys)
            && !out.iter().any(|b| b.mods == mods && b.key == key)
        {
            out.push(Binding {
                id: id.to_string(),
                mods,
                key,
            });
        }
    };
    let chosen = |id: &str| st.shortcuts.iter().any(|s| s.action == id);
    for mine in [true, false] {
        for (id, _, _) in SHORTCUTS.iter().filter(|s| chosen(s.0) == mine) {
            add(id, &effective_binding(st, id));
        }
    }
    for (id, keys) in FIXED {
        add(id, keys);
    }
    for n in 1..=9 {
        add(&format!("tab_{n}"), &format!("Ctrl+{n}"));
        add(&format!("ws_{n}"), &format!("Ctrl+Alt+{n}"));
    }
    out
}

/// Cosa fa una scorciatoia.
pub fn outcome(id: &str) -> Option<KeyOutcome> {
    use KeyOutcome::Do;
    if let Some(n) = id.strip_prefix("tab_").and_then(|n| n.parse().ok()) {
        return Some(Do(Action::NthTab(n)));
    }
    if let Some(n) = id.strip_prefix("ws_").and_then(|n| n.parse().ok()) {
        return Some(Do(Action::WorkspaceNth(n)));
    }
    Some(match id {
        "new_tab" => Do(Action::NewTab),
        "new_window" => Do(Action::NewWindow),
        "close_tab" => Do(Action::CloseActive),
        "reopen_tab" => Do(Action::ReopenTab),
        "reload" => Do(Action::Reload { hard: false }),
        "hard_reload" => Do(Action::Reload { hard: true }),
        "back" => Do(Action::Back),
        "forward" => Do(Action::Forward),
        "next_tab" => Do(Action::NextTab),
        "prev_tab" => Do(Action::PrevTab),
        "focus_url" => Do(Action::FocusUrlBar),
        "history" => Do(Action::OpenPage(NativePage::History)),
        "downloads" => Do(Action::OpenPage(NativePage::Downloads)),
        "bookmarks" => Do(Action::OpenPage(NativePage::Bookmarks)),
        "bookmark_add" => Do(Action::BookmarkToggle),
        "bookmarks_bar" => Do(Action::ToggleBookmarksBar),
        "passwords" => Do(Action::OpenPage(NativePage::Passwords)),
        "claude" => Do(Action::cmd("claude_toggle", "")),
        "google_panel" => Do(Action::GoogleToggleSidebar),
        "split" => Do(Action::ToggleSplit),
        "tab_layout" => Do(Action::ToggleLayout),
        "settings" => Do(Action::OpenPage(NativePage::Settings)),
        "monitor" => Do(Action::OpenMonitor),
        "fullscreen" => Do(Action::ToggleFullscreen),
        "reader" => Do(Action::cmd("archive_live", "")),
        "archive_save" => Do(Action::cmd("archive_save", "")),
        "devtools" => Do(Action::DevTools),
        "zoom_in" => Do(Action::Zoom(ZoomOp::In)),
        "zoom_out" => Do(Action::Zoom(ZoomOp::Out)),
        "zoom_reset" => Do(Action::Zoom(ZoomOp::Reset)),
        "palette" => KeyOutcome::OpenPalette,
        "find" => KeyOutcome::OpenFind,
        _ => return None,
    })
}

/// Tasto virtuale di Windows corrispondente al tasto egui (tastiera e tastierino).
pub fn virtual_keys(key: Key) -> Vec<u32> {
    let name = key.name();
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next())
        && c.is_ascii_alphanumeric()
    {
        return vec![c.to_ascii_uppercase() as u32];
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u32>().ok())
        && (1..=24).contains(&n)
    {
        return vec![0x6F + n];
    }
    match key {
        Key::Tab => vec![0x09],
        Key::Enter => vec![0x0D],
        Key::Escape => vec![0x1B],
        Key::Space => vec![0x20],
        Key::PageUp => vec![0x21],
        Key::PageDown => vec![0x22],
        Key::End => vec![0x23],
        Key::Home => vec![0x24],
        Key::ArrowLeft => vec![0x25],
        Key::ArrowUp => vec![0x26],
        Key::ArrowRight => vec![0x27],
        Key::ArrowDown => vec![0x28],
        Key::Insert => vec![0x2D],
        Key::Delete => vec![0x2E],
        Key::Backspace => vec![0x08],
        Key::Plus | Key::Equals => vec![0xBB, 0x6B],
        Key::Comma => vec![0xBC],
        Key::Minus => vec![0xBD, 0x6D],
        Key::Period => vec![0xBE],
        _ => Vec::new(),
    }
}

/// Scorciatoia corrispondente a un tasto premuto dentro una pagina.
pub fn from_page(
    list: &[Binding],
    vk: u32,
    ctrl: bool,
    shift: bool,
    alt: bool,
) -> Option<&Binding> {
    list.iter().find(|b| {
        b.mods.command == ctrl
            && b.mods.shift == shift
            && b.mods.alt == alt
            && virtual_keys(b.key).contains(&vk)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use common::settings::ShortcutDef;

    /// Confronto completo: ogni combinazione fa la stessa cosa dalla finestra e dalla pagina.
    #[test]
    fn every_shortcut_works_the_same_in_window_and_page() {
        let list = bindings(&Settings::default());
        assert!(list.len() >= SHORTCUTS.len() + 9 + 9 + 8);
        for b in &list {
            let vks = virtual_keys(b.key);
            assert!(!vks.is_empty(), "{b:?}: nessun tasto di Windows");
            for vk in vks {
                let p = from_page(&list, vk, b.mods.command, b.mods.shift, b.mods.alt);
                let p = p.unwrap_or_else(|| panic!("{b:?} non funziona dalla pagina"));
                assert_eq!(outcome(&p.id), outcome(&b.id), "{b:?} / {p:?}");
            }
            assert!(outcome(&b.id).is_some(), "{b:?} senza azione");
            // un tasto semplice non puo' togliere lettere a chi scrive
            assert!(
                b.mods.command
                    || b.mods.alt
                    || b.key.name().starts_with('F')
                    || b.key == Key::Escape,
                "{b:?}"
            );
        }
        for (id, label, keys) in SHORTCUTS {
            assert!(parse_binding(keys).is_some(), "{id}: {keys}");
            assert!(!label.is_empty());
            assert!(
                list.iter()
                    .any(|b| b.id == *id && Some((b.mods, b.key)) == parse_binding(keys)),
                "{id}: combinazione gia' occupata"
            );
        }
    }

    /// Quelle che prima funzionavano solo dalla finestra.
    #[test]
    fn shortcuts_that_were_lost_inside_pages() {
        let list = bindings(&Settings::default());
        let page = |vk: u32, c, s, a| from_page(&list, vk, c, s, a).and_then(|b| outcome(&b.id));
        use KeyOutcome::Do;
        let open = |p| Some(Do(Action::OpenPage(p)));
        assert_eq!(
            page('N' as u32, true, false, false),
            Some(Do(Action::NewWindow))
        );
        assert_eq!(page(0xBC, true, false, false), open(NativePage::Settings));
        assert_eq!(
            page('O' as u32, true, true, false),
            open(NativePage::Bookmarks)
        );
        assert_eq!(
            page('L' as u32, true, true, false),
            open(NativePage::Passwords)
        );
        assert_eq!(
            page('V' as u32, true, true, false),
            Some(Do(Action::ToggleLayout))
        );
        assert_eq!(
            page(0x1B, false, true, false),
            Some(Do(Action::OpenMonitor))
        );
        // alla pagina restano copia, incolla, stampa ed Esc
        for vk in ['C', 'V', 'X', 'A', 'Z', 'P', 'S'] {
            assert_eq!(page(vk as u32, true, false, false), None, "{vk}");
        }
        assert_eq!(page(0x1B, false, false, false), None);
    }

    #[test]
    fn custom_shortcuts_also_work_inside_pages() {
        let st = Settings {
            shortcuts: vec![
                ShortcutDef {
                    action: "history".into(),
                    keys: "Ctrl+Maiusc+Y".into(),
                },
                // chi sceglie una combinazione gia' usata altrove la prende
                ShortcutDef {
                    action: "new_window".into(),
                    keys: "Ctrl+Minus".into(),
                },
            ],
            ..Default::default()
        };
        let list = bindings(&st);
        let id = |vk, c, s, a| from_page(&list, vk, c, s, a).map(|b| b.id.as_str());
        assert_eq!(id('Y' as u32, true, true, false), Some("history"));
        assert_eq!(id('H' as u32, true, false, false), None);
        assert_eq!(id(0xBD, true, false, false), Some("new_window"));
    }

    #[test]
    fn saved_combinations_that_cannot_work_are_ignored() {
        let with = |keys: &str| Settings {
            shortcuts: vec![ShortcutDef {
                action: "settings".into(),
                keys: keys.into(),
            }],
            ..Default::default()
        };
        // lasciata dalle versioni che si fermavano al tasto Ctrl
        for bad in ["Ctrl+ControlLeft", "G", "Ctrl+C", "Alt+F4", "Ctrl+Maiusc+P"] {
            assert_eq!(effective_binding(&with(bad), "settings"), "Ctrl+Comma");
            assert!(!usable(bad), "{bad}");
        }
        // tolta apposta: nessuna combinazione, e quella di prima e' libera
        let st = with("");
        assert_eq!(effective_binding(&st, "settings"), "");
        assert!(!bindings(&st).iter().any(|b| b.id == "settings"));
        assert_eq!(taken(&st, "Ctrl+Comma", ""), None);
        for (id, keys) in SHORTCUTS.iter().map(|s| (s.0, s.2)).chain(FIXED.to_vec()) {
            assert!(usable(keys), "{id}: {keys}");
        }
    }

    /// Anche contro un'azione che nella tabella viene prima.
    #[test]
    fn the_chosen_combination_wins() {
        let st = Settings {
            shortcuts: vec![ShortcutDef {
                action: "settings".into(),
                keys: "Ctrl+T".into(),
            }],
            ..Default::default()
        };
        assert_eq!(taken(&st, "Ctrl+T", "new_tab").unwrap().id, "settings");
        assert_eq!(taken(&st, "Ctrl+3", "").unwrap().label, "Vai alla scheda 3");
        assert_eq!(key_names("Ctrl+Maiusc+Comma"), ["Ctrl", "Maiusc", ","]);
    }

    #[test]
    fn editors_keep_bold_and_link() {
        let list = bindings(&Settings::default());
        let yields: Vec<&str> = list
            .iter()
            .filter(|b| b.yields_to_editor())
            .map(|b| b.id.as_str())
            .collect();
        assert_eq!(yields, ["palette", "google_panel"]);
    }

    /// La tabella della guida elenca le stesse combinazioni del programma.
    #[test]
    fn the_guide_lists_every_configurable_shortcut() {
        let guide = include_str!("../../../CHRUST_GUIDA_COMPLETA.md");
        for (id, label, keys) in SHORTCUTS {
            let shown = keys
                .replace("ArrowLeft", "←")
                .replace("ArrowRight", "→")
                .replace("Comma", "virgola")
                .replace("Escape", "Esc");
            assert!(
                guide.contains(&shown),
                "{id} ({label}): {shown} manca nella guida"
            );
        }
    }
}
