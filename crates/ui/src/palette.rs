//! Command Palette (`Ctrl+K`): fuzzy search over tabs, commands and a web-search fallback.

use crate::actions::Action;
use crate::model::Model;
use crate::omnibox::fuzzy_score;

#[derive(Debug, Clone)]
pub struct Item {
    pub label: String,
    pub hint: String,
    pub action: Action,
}

#[derive(Debug, Default)]
pub struct Palette {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    pub just_opened: bool,
}

impl Palette {
    pub fn show(&mut self) {
        self.open = true;
        self.query.clear();
        self.selected = 0;
        self.just_opened = true;
    }
    pub fn close(&mut self) {
        self.open = false;
    }
}

fn commands() -> Vec<Item> {
    let c = |l: &str, h: &str, a: Action| Item {
        label: l.into(),
        hint: h.into(),
        action: a,
    };
    vec![
        c("Nuova scheda", "Ctrl+T", Action::NewTab),
        c("Chiudi scheda", "Ctrl+W", Action::CloseActive),
        c(
            "Cronologia",
            "Ctrl+H",
            Action::OpenPage(crate::model::NativePage::History),
        ),
        c(
            "Segnalibri",
            "Ctrl+Maiusc+O",
            Action::OpenPage(crate::model::NativePage::Bookmarks),
        ),
        c(
            "Download",
            "Ctrl+J",
            Action::OpenPage(crate::model::NativePage::Downloads),
        ),
        c(
            "Password",
            "Ctrl+Maiusc+L",
            Action::OpenPage(crate::model::NativePage::Passwords),
        ),
        c("Aggiungi ai segnalibri", "Ctrl+D", Action::BookmarkToggle),
        c("Pannello Google", "Ctrl+B", Action::GoogleToggleSidebar),
        c(
            "Impostazioni",
            "Ctrl+,",
            Action::OpenPage(crate::model::NativePage::Settings),
        ),
        c(
            "Account Google",
            "",
            Action::OpenPage(crate::model::NativePage::Google),
        ),
        c("Riapri scheda chiusa", "Ctrl+Maiusc+T", Action::ReopenTab),
        c("Indietro", "Alt+←", Action::Back),
        c("Avanti", "Alt+→", Action::Forward),
        c("Ricarica", "Ctrl+R", Action::Reload { hard: false }),
        c("Ricarica forzata", "Ctrl+F5", Action::Reload { hard: true }),
        c("Cambia tema", "", Action::ToggleTheme),
        c("Aspetto", "", Action::OpenThemeEditor),
        c("Blocco annunci sul sito", "", Action::ToggleShield),
        c(
            "Alterna schede orizzontali/verticali",
            "Ctrl+Maiusc+V",
            Action::ToggleLayout,
        ),
        c("Vista divisa", "Ctrl+Maiusc+S", Action::ToggleSplit),
        c("Scambia lati vista divisa", "", Action::SwapSplit),
        c("Strumenti per sviluppatori", "F12", Action::DevTools),
        c("Stampa", "", Action::Print),
        c("Visualizza sorgente", "", Action::ViewSource),
        c("Schermo intero", "F11", Action::ToggleFullscreen),
        c("Monitor risorse", "Maiusc+Esc", Action::OpenMonitor),
        c(
            "Iberna tutte le schede inattive",
            "",
            Action::HibernateInactive,
        ),
        c("Zoom +", "Ctrl++", Action::Zoom(crate::actions::ZoomOp::In)),
        c(
            "Zoom −",
            "Ctrl+-",
            Action::Zoom(crate::actions::ZoomOp::Out),
        ),
        c(
            "Zoom 100%",
            "Ctrl+0",
            Action::Zoom(crate::actions::ZoomOp::Reset),
        ),
    ]
}

/// Ranked results for `query`. Tabs first on ties, then commands, then web search.
pub fn results(model: &Model, query: &str) -> Vec<Item> {
    let mut scored: Vec<(i32, Item)> = Vec::new();
    for t in &model.tabs {
        let label = t.display_title();
        let hay = format!("{label} {}", t.url);
        if let Some(s) = fuzzy_score(query, &hay) {
            scored.push((
                s + 2,
                Item {
                    label: format!("Scheda: {label}"),
                    hint: t.url.clone(),
                    action: Action::Activate(t.id),
                },
            ));
        }
    }
    for c in commands() {
        if let Some(s) = fuzzy_score(query, &c.label) {
            scored.push((s, c));
        }
    }
    scored.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut out: Vec<Item> = scored.into_iter().map(|(_, i)| i).take(12).collect();
    let q = query.trim();
    if !q.is_empty() {
        out.push(Item {
            label: format!("Cerca su Google: “{q}”"),
            hint: String::new(),
            action: Action::Navigate {
                input: q.to_string(),
                new_tab: false,
                split: false,
            },
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_tab_command_and_search() {
        let mut m = Model::new();
        m.open("https://mail.example.test/", false);
        let r = results(&m, "mail");
        assert!(matches!(r[0].action, Action::Activate(_)));
        let r = results(&m, "tema");
        assert!(r.iter().any(|i| i.action == Action::ToggleTheme));
        assert!(matches!(r.last().unwrap().action, Action::Navigate { .. }));
    }

    #[test]
    fn empty_query_lists_commands_without_search() {
        let m = Model::new();
        let r = results(&m, "");
        assert!(!r.is_empty());
        assert!(
            r.iter()
                .all(|i| !matches!(i.action, Action::Navigate { .. }))
        );
    }

    #[test]
    fn fast_on_ten_thousand_items() {
        let mut m = Model::new();
        for i in 0..10_000 {
            m.open(&format!("https://site{i}.example.test/page"), true);
        }
        let t = std::time::Instant::now();
        let _ = results(&m, "site99");
        // Debug builds are slow: generous bound; the release target is < 16 ms.
        assert!(t.elapsed().as_millis() < 400, "took {:?}", t.elapsed());
    }
}
