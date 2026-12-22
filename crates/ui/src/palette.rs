//! Centro di comando (`Ctrl+K`): una sola ricerca su schede, segnalibri, cronologia, memoria
//! personale, download, impostazioni e azioni; le frasi che contengono comandi diventano un
//! piano mostrato prima di eseguirlo (`crate::command`).

use crate::actions::{Action, KeyOutcome};
use crate::command::{self, Names, Step};
use crate::model::{Model, NEWTAB_URL, NativePage, TOOLS};
use crate::omnibox::{self, fuzzy_score};
use crate::pages::{BookmarkItem, DownloadItem};
use crate::settings_page::SWITCHES;
use crate::shortcuts::{SHORTCUTS, effective_binding, outcome};
use common::settings::Settings;

/// Da dove viene un risultato (mostrato a sinistra).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plan,
    Tab,
    Command,
    Setting,
    Workspace,
    Project,
    Bookmark,
    History,
    Memory,
    Archive,
    Download,
    Search,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Plan => "Esegui",
            Kind::Tab => "Scheda",
            Kind::Command => "Azione",
            Kind::Setting => "Impostazione",
            Kind::Workspace => "Workspace",
            Kind::Project => "Progetto",
            Kind::Bookmark => "Segnalibro",
            Kind::History => "Cronologia",
            Kind::Memory => "Memoria",
            Kind::Archive => "Archivio",
            Kind::Download => "Download",
            Kind::Search => "Cerca",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Item {
    pub kind: Kind,
    pub label: String,
    pub hint: String,
    pub action: Action,
}

/// Risposte dell'app per `query`: cronologia e memoria stanno nei database.
#[derive(Debug, Default, Clone)]
pub struct Feed {
    pub query: String,
    /// (titolo, indirizzo)
    pub history: Vec<(String, String)>,
    /// (titolo, indirizzo, estratto)
    pub memory: Vec<(String, String, String)>,
    /// Pagine salvate: (identificativo, titolo, estratto, data)
    pub archive: Vec<(String, String, String, String)>,
}

pub struct Sources<'a> {
    pub model: &'a Model,
    pub st: &'a Settings,
    pub bookmarks: &'a [BookmarkItem],
    pub downloads: &'a [DownloadItem],
    pub feed: &'a Feed,
    pub projects: &'a [(String, String, bool)],
}

#[derive(Debug, Default)]
pub struct Palette {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    pub just_opened: bool,
    /// Ultima ricerca chiesta all'app.
    pub(crate) asked: String,
    pub feed: Feed,
    /// Progetti: (identificativo, nome, aperto).
    pub projects: Vec<(String, String, bool)>,
}

impl Palette {
    pub fn show(&mut self) {
        self.open = true;
        self.query.clear();
        self.asked.clear();
        self.feed = Feed::default();
        self.selected = 0;
        self.just_opened = true;
    }
    pub fn close(&mut self) {
        self.open = false;
    }
}

fn nice_keys(keys: &str) -> String {
    keys.replace("ArrowLeft", "←")
        .replace("ArrowRight", "→")
        .replace("Comma", ",")
        .replace("Escape", "Esc")
}

/// Tutte le azioni principali: le scorciatoie, le pagine degli strumenti e il resto dei menu.
pub fn commands(st: &Settings) -> Vec<Item> {
    let item = |label: &str, hint: String, action: Action| Item {
        kind: Kind::Command,
        label: label.into(),
        hint,
        action,
    };
    let mut out: Vec<Item> = Vec::new();
    for (id, label, _) in SHORTCUTS {
        let action = match outcome(id) {
            Some(KeyOutcome::Do(a)) => a,
            Some(KeyOutcome::OpenFind) => Action::cmd("open_find", ""),
            _ => continue,
        };
        out.push(item(label, nice_keys(&effective_binding(st, id)), action));
    }
    for (tool, _, title, summary) in TOOLS {
        out.push(item(title, summary.into(), Action::OpenPage(tool.page())));
    }
    for (id, label, keys) in [
        ("hard_reload", "Ricarica forzata", "Ctrl+F5"),
        ("devtools", "Strumenti per sviluppatori", "F12"),
        ("zoom_in", "Ingrandisci", "Ctrl++"),
        ("zoom_out", "Riduci", "Ctrl+-"),
        ("zoom_reset", "Zoom 100%", "Ctrl+0"),
    ] {
        if let Some(KeyOutcome::Do(a)) = outcome(id) {
            out.push(item(label, keys.into(), a));
        }
    }
    let more = [
        ("Home", Action::Home),
        ("Account Google", Action::OpenPage(NativePage::Google)),
        ("Cambia tema", Action::ToggleTheme),
        ("Aspetto e colori", Action::OpenThemeEditor),
        ("Blocco annunci sul sito", Action::ToggleShield),
        ("Modalita' scura dei siti", Action::CycleDarkMode),
        ("Scambia lati vista divisa", Action::SwapSplit),
        ("Aggiungi un riquadro", Action::AddSplitPane),
        ("Stampa", Action::Print),
        ("Sorgente della pagina", Action::ViewSource),
        ("Iberna le schede inattive", Action::HibernateInactive),
        ("Nuovo workspace", Action::NewWorkspace),
        ("Cerca aggiornamenti", Action::UpdateCheckNow),
        ("Sincronizza adesso", Action::SyncNow),
        ("Blocca l'archivio password", Action::VaultLock),
        ("Ricarica gli userscript", Action::ReloadUserScripts),
        (
            "Apri la cartella dei log",
            Action::OpenFolder("logs".into()),
        ),
        ("Annulla l'ultimo comando", Action::cmd("center_undo", "")),
        ("Esci da Chrust", Action::Quit),
    ];
    out.extend(more.map(|(l, a)| item(l, String::new(), a)));
    out
}

fn is_on(st: &toml::Table, key: &str) -> Option<bool> {
    st.get(key)?.as_bool()
}

fn settings_items(st: &Settings) -> Vec<Item> {
    let Ok(toml::Value::Table(t)) = toml::Value::try_from(st) else {
        return Vec::new();
    };
    let mut out: Vec<Item> = SWITCHES
        .iter()
        .filter_map(|(key, label)| {
            let on = is_on(&t, key)?;
            Some(Item {
                kind: Kind::Setting,
                label: format!("{} «{label}»", if on { "Disattiva" } else { "Attiva" }),
                hint: if on { "attiva" } else { "spenta" }.into(),
                action: Action::SettingsSet {
                    key: (*key).into(),
                    value: (!on).to_string(),
                },
            })
        })
        .collect();
    out.extend(crate::settings_page::sections().map(|(title, words)| Item {
        kind: Kind::Setting,
        label: format!("Impostazioni: {title}"),
        hint: words.chars().take(40).collect(),
        action: Action::cmd("settings_section", title),
    }));
    out
}

/// Nomi riconosciuti dalle frasi di comando in questo momento.
pub fn names(s: &Sources<'_>) -> Names {
    let mut sites: Vec<(String, String)> = omnibox::user_shortcuts();
    for (key, name, home, _) in omnibox::SHORTCUTS.iter().filter(|x| x.0 != "g") {
        sites.push(((*key).into(), (*home).into()));
        sites.push(((*name).into(), (*home).into()));
    }
    sites.extend(
        s.bookmarks
            .iter()
            .filter_map(|b| Some((b.title.clone(), b.url.clone()?)))
            .filter(|(t, _)| !t.trim().is_empty()),
    );
    let mut pages: Vec<(String, String)> = [
        NativePage::History,
        NativePage::Bookmarks,
        NativePage::Downloads,
        NativePage::Passwords,
        NativePage::Google,
        NativePage::Settings,
    ]
    .iter()
    .map(|p| (p.title().to_string(), p.url().to_string()))
    .collect();
    pages.push(("una nuova scheda".into(), NEWTAB_URL.into()));
    pages.push(("nuova scheda".into(), NEWTAB_URL.into()));
    pages.extend(TOOLS.iter().map(|t| (t.2.to_string(), t.1.to_string())));
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    Names {
        workspaces: s
            .model
            .workspaces
            .iter()
            .map(|w| pair(&w.id, &w.name))
            .collect(),
        identities: s
            .model
            .identities
            .iter()
            .map(|i| pair(&i.id, &i.name))
            .collect(),
        groups: s
            .model
            .group_names()
            .into_iter()
            .filter(|g| !g.is_empty())
            .collect(),
        sites,
        pages,
        switches: SWITCHES.iter().map(|(k, l)| pair(k, l)).collect(),
    }
}

/// Testo dell'anteprima di un piano.
pub fn describe(steps: &[Step]) -> String {
    match steps {
        [one] => one.describe(),
        many => many
            .iter()
            .enumerate()
            .map(|(i, s)| format!("{}. {}", i + 1, s.describe()))
            .collect::<Vec<_>>()
            .join("   "),
    }
}

/// Risultati ordinati: prima il piano, se la frase e' un comando, poi per pertinenza.
pub fn results(s: &Sources<'_>, query: &str) -> Vec<Item> {
    let q = query.trim();
    let mut scored: Vec<(i32, Item)> = Vec::new();
    let mut add = |bonus: i32, hay: &str, item: Item| {
        if let Some(n) = fuzzy_score(q, hay) {
            scored.push((n + bonus, item));
        }
    };
    let here = s.model.tabs.iter().map(|t| (t, None));
    let away = s
        .model
        .parked
        .iter()
        .flat_map(|(ws, p)| p.tabs.iter().map(move |t| (t, Some(ws))));
    for (t, ws) in here.chain(away) {
        let label = t.display_title();
        let hay = format!("{label} {}", t.url);
        if q.is_empty() && t.id == s.model.active {
            continue;
        }
        let name = ws.and_then(|w| s.model.workspaces.iter().find(|x| x.id == *w));
        add(
            2,
            &hay,
            Item {
                kind: Kind::Tab,
                label,
                hint: name.map_or_else(|| t.url.clone(), |w| format!("in {}", w.name)),
                action: match ws {
                    None => Action::Activate(t.id),
                    Some(w) => Action::cmd("go_tab", format!("{w}\t{}", t.id)),
                },
            },
        );
    }
    for c in commands(s.st) {
        let hay = c.label.clone();
        add(1, &hay, c);
    }
    for (id, name, open) in s.projects {
        let item = |label: String, cmd: &str| Item {
            kind: Kind::Project,
            label,
            hint: if *open { "aperto" } else { "chiuso" }.into(),
            action: Action::cmd(cmd, id),
        };
        add(
            0,
            &format!("{name} progetto"),
            item(format!("Apri il progetto {name}"), "project_open"),
        );
        if *open {
            add(
                1,
                &format!("chiudi progetto {name}"),
                item(format!("Chiudi il progetto {name}"), "project_close"),
            );
        }
    }
    for w in &s.model.workspaces {
        if w.id != s.model.active_ws {
            add(
                1,
                &format!("workspace {}", w.name),
                Item {
                    kind: Kind::Workspace,
                    label: format!("Passa a {}", w.name),
                    hint: String::new(),
                    action: Action::SwitchWorkspace(w.id.clone()),
                },
            );
        }
    }
    if !q.is_empty() {
        for i in settings_items(s.st) {
            let hay = format!("{} {}", i.label, i.hint);
            add(0, &hay, i);
        }
        let open = |url: &str| Action::Navigate {
            input: url.into(),
            new_tab: true,
            split: false,
        };
        for b in s.bookmarks {
            if let Some(url) = &b.url {
                add(
                    1,
                    &format!("{} {url}", b.title),
                    Item {
                        kind: Kind::Bookmark,
                        label: if b.title.is_empty() {
                            url.clone()
                        } else {
                            b.title.clone()
                        },
                        hint: omnibox::host_label(url),
                        action: open(url),
                    },
                );
            }
        }
        for d in s.downloads.iter().filter(|d| d.state == "done") {
            let name = d.path.rsplit(['\\', '/']).next().unwrap_or(&d.path);
            add(
                0,
                name,
                Item {
                    kind: Kind::Download,
                    label: name.into(),
                    hint: "mostra nella cartella".into(),
                    action: Action::DownloadReveal(d.path.clone()),
                },
            );
        }
    }
    scored.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut out: Vec<Item> = Vec::new();
    // una frase di comando completa va per prima, con cio' che fara'
    if let Some(steps) = command::parse(q, &names(s)) {
        out.push(Item {
            kind: Kind::Plan,
            label: describe(&steps),
            hint: "Invio per eseguire".into(),
            action: Action::RunPlan(steps),
        });
    }
    let room = if q.is_empty() { 14 } else { 9 };
    out.extend(scored.into_iter().map(|(_, i)| i).take(room));
    if q.is_empty() {
        return out;
    }
    // le risposte dei database valgono solo per la ricerca attuale
    if s.feed.query == q {
        let open = |url: &str| Action::Navigate {
            input: url.into(),
            new_tab: true,
            split: false,
        };
        let known: Vec<String> = out.iter().map(|i| i.hint.clone()).collect();
        for (title, url) in s
            .feed
            .history
            .iter()
            .filter(|h| !known.contains(&h.1))
            .take(4)
        {
            out.push(Item {
                kind: Kind::History,
                label: if title.is_empty() { url } else { title }.clone(),
                hint: omnibox::host_label(url),
                action: open(url),
            });
        }
        for (uid, title, excerpt, when) in s.feed.archive.iter().take(4) {
            out.push(Item {
                kind: Kind::Archive,
                label: format!("{title} — {}", excerpt.replace(['[', ']', '\n'], " ")),
                hint: when.clone(),
                action: Action::cmd("archive_read", format!("{uid}\t{q}")),
            });
        }
        for (title, url, excerpt) in s.feed.memory.iter().take(4) {
            out.push(Item {
                kind: Kind::Memory,
                label: format!("{title} — {}", excerpt.replace(['[', ']', '\n'], " ")),
                hint: omnibox::host_label(url),
                action: open(url),
            });
        }
    }
    let engine = omnibox::engine_name(&s.st.search_engine);
    out.push(Item {
        kind: Kind::Search,
        label: if omnibox::is_address(q) && !q.contains(' ') {
            format!("Vai a {q}")
        } else {
            format!("Cerca con {engine}: «{q}»")
        },
        hint: String::new(),
        action: Action::Navigate {
            input: q.to_string(),
            new_tab: false,
            split: false,
        },
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::ZoomOp;

    fn find(m: &Model, q: &str) -> Vec<Item> {
        let st = Settings::default();
        let feed = Feed::default();
        results(
            &Sources {
                model: m,
                st: &st,
                bookmarks: &[],
                downloads: &[],
                feed: &feed,
                projects: &[],
            },
            q,
        )
    }

    #[test]
    fn finds_tab_command_and_search() {
        let mut m = Model::new();
        m.open("https://mail.example.test/", false);
        let r = find(&m, "mail");
        assert!(matches!(r[0].action, Action::Activate(_)));
        let r = find(&m, "tema");
        assert!(r.iter().any(|i| i.action == Action::ToggleTheme));
        assert!(matches!(r.last().unwrap().action, Action::Navigate { .. }));
    }

    #[test]
    fn empty_query_lists_commands_without_search() {
        let m = Model::new();
        let r = find(&m, "");
        assert!(!r.is_empty());
        assert!(
            r.iter()
                .all(|i| !matches!(i.action, Action::Navigate { .. }))
        );
    }

    /// Ogni azione principale si raggiunge scrivendone il nome.
    #[test]
    fn every_main_action_is_reachable() {
        let m = Model::new();
        let mut wanted: Vec<(String, Action)> = Vec::new();
        for (id, label, _) in SHORTCUTS {
            match outcome(id) {
                Some(KeyOutcome::Do(a)) => wanted.push(((*label).into(), a)),
                Some(KeyOutcome::OpenFind) => {
                    wanted.push(((*label).into(), Action::cmd("open_find", "")));
                }
                _ => {}
            }
        }
        wanted.extend(
            TOOLS
                .iter()
                .map(|t| (t.2.to_string(), Action::OpenPage(t.0.page()))),
        );
        wanted.push(("Zoom 100%".into(), Action::Zoom(ZoomOp::Reset)));
        wanted.push(("Esci".into(), Action::Quit));
        for (label, action) in wanted {
            let r = find(&m, &label);
            assert!(
                r.iter().take(6).any(|i| i.action == action),
                "{label}: {:?}",
                r.iter().map(|i| &i.label).collect::<Vec<_>>()
            );
        }
        for (key, label) in SWITCHES {
            let r = find(&m, label);
            assert!(
                r.iter()
                    .any(|i| matches!(&i.action, Action::SettingsSet { key: k, .. } if k == key)),
                "{label} ({key})"
            );
        }
    }

    #[test]
    fn all_sources_answer_one_search() {
        let mut m = Model::new();
        m.workspaces = vec![
            common::settings::WorkspaceDef::personal(),
            common::settings::WorkspaceDef {
                id: "lavoro".into(),
                name: "Lavoro".into(),
                ..common::settings::WorkspaceDef::personal()
            },
        ];
        m.active_ws = "personale".into();
        m.open(NEWTAB_URL, false);
        m.open_parked("lavoro", "https://rust.example/altrove");
        let st = Settings::default();
        let feed = Feed {
            query: "rust".into(),
            history: vec![("Rust storia".into(), "https://storia.example/".into())],
            memory: vec![(
                "Appunti".into(),
                "https://appunti.example/".into(),
                "il linguaggio [rust]".into(),
            )],
            archive: vec![(
                "u1".into(),
                "Salvata".into(),
                "guida a [rust]".into(),
                "ieri".into(),
            )],
        };
        let bookmarks = [BookmarkItem {
            id: "1".into(),
            parent: None,
            title: "Rust libro".into(),
            url: Some("https://libro.example/".into()),
        }];
        let downloads = [DownloadItem {
            url: "https://x.example/rust.zip".into(),
            path: "C:\\Download\\rust.zip".into(),
            state: "done".into(),
            started_ms: 0,
        }];
        let s = Sources {
            model: &m,
            st: &st,
            bookmarks: &bookmarks,
            downloads: &downloads,
            feed: &feed,
            projects: &[("p".into(), "Rust in casa".into(), true)],
        };
        let r = results(&s, "rust");
        for k in [
            Kind::Tab,
            Kind::Bookmark,
            Kind::Download,
            Kind::History,
            Kind::Memory,
            Kind::Archive,
            Kind::Project,
            Kind::Search,
        ] {
            assert!(r.iter().any(|i| i.kind == k), "{k:?} manca");
        }
        // risposte vecchie: non compaiono in un'altra ricerca
        assert!(!results(&s, "rus").iter().any(|i| i.kind == Kind::History));
        // frase di comando: per prima, con l'anteprima dei passi
        let r = results(&s, "apri rust libro in vista divisa nel workspace lavoro");
        assert_eq!(r[0].kind, Kind::Plan);
        assert_eq!(
            r[0].label,
            "1. Passa al workspace Lavoro   2. Apri Rust libro in vista divisa"
        );
    }

    #[test]
    fn fast_on_ten_thousand_items() {
        let mut m = Model::new();
        for i in 0..10_000 {
            m.open(&format!("https://site{i}.example.test/page"), true);
        }
        let t = std::time::Instant::now();
        let _ = find(&m, "site99");
        // Debug builds are slow: generous bound; the release target is < 16 ms.
        assert!(t.elapsed().as_millis() < 400, "took {:?}", t.elapsed());
    }
}
