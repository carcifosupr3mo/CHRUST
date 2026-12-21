//! Interprete delle frasi del centro di comando: regole fisse, nessuna IA.
//!
//! "apri GitHub in vista divisa nel workspace Lavoro e poi iberna le schede inattive" diventa un
//! elenco di passi, mostrato prima di eseguirlo. Una frase che non si capisce per intero non
//! produce nulla: meglio una ricerca normale che un'azione indovinata.

/// Nomi noti in questo momento, per riconoscere oggetti e destinazioni.
#[derive(Debug, Default, Clone)]
pub struct Names {
    /// (id, nome)
    pub workspaces: Vec<(String, String)>,
    pub identities: Vec<(String, String)>,
    pub groups: Vec<String>,
    /// (parola, indirizzo): scorciatoie della barra e segnalibri.
    pub sites: Vec<(String, String)>,
    /// (nome, indirizzo chrust://)
    pub pages: Vec<(String, String)>,
    /// (id, etichetta) delle impostazioni che si accendono e spengono.
    pub switches: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Indirizzo o ricerca da aprire.
    Open {
        target: String,
        /// Come mostrarlo nell'anteprima.
        label: String,
        split: bool,
        window: bool,
        /// Id dell'identita', "new" = temporanea.
        identity: Option<String>,
        group: Option<String>,
        muted: bool,
        pinned: bool,
    },
    Workspace {
        id: String,
        name: String,
    },
    CreateWorkspace(String),
    CloseTab,
    CloseOthers,
    CloseGroup(String),
    Group(String),
    Pin(bool),
    Mute(bool),
    Duplicate,
    Reload,
    Reopen,
    Bookmark,
    Hibernate,
    HibernateInactive,
    Split(bool),
    Identity {
        id: String,
        name: String,
    },
    Zoom(u32),
    Switch {
        id: String,
        label: String,
        on: bool,
    },
}

impl Step {
    pub fn describe(&self) -> String {
        match self {
            Step::Open {
                label,
                split,
                window,
                identity,
                group,
                muted,
                pinned,
                ..
            } => {
                let mut s = format!("Apri {label}");
                if *window {
                    s.push_str(" in una nuova finestra");
                }
                if *split {
                    s.push_str(" in vista divisa");
                }
                match identity.as_deref() {
                    Some("new") => s.push_str(" in una scheda temporanea"),
                    Some(_) => s.push_str(" con l'identita' scelta"),
                    None => {}
                }
                if let Some(g) = group {
                    s.push_str(&format!(" nel gruppo {g}"));
                }
                if *muted {
                    s.push_str(", senza audio");
                }
                if *pinned {
                    s.push_str(", fissata");
                }
                s
            }
            Step::Workspace { name, .. } => format!("Passa al workspace {name}"),
            Step::CreateWorkspace(n) => format!("Crea il workspace {n}"),
            Step::CloseTab => "Chiudi questa scheda".into(),
            Step::CloseOthers => "Chiudi le altre schede".into(),
            Step::CloseGroup(g) => format!("Chiudi il gruppo {g}"),
            Step::Group(g) => format!("Sposta la scheda nel gruppo {g}"),
            Step::Pin(true) => "Fissa la scheda".into(),
            Step::Pin(false) => "Sblocca la scheda".into(),
            Step::Mute(true) => "Silenzia la scheda".into(),
            Step::Mute(false) => "Riattiva l'audio".into(),
            Step::Duplicate => "Duplica la scheda".into(),
            Step::Reload => "Ricarica la pagina".into(),
            Step::Reopen => "Riapri l'ultima scheda chiusa".into(),
            Step::Bookmark => "Aggiungi o togli dai segnalibri".into(),
            Step::Hibernate => "Iberna la scheda".into(),
            Step::HibernateInactive => "Iberna le schede inattive".into(),
            Step::Split(true) => "Attiva la vista divisa".into(),
            Step::Split(false) => "Chiudi la vista divisa".into(),
            Step::Identity { name, .. } => format!("Riapri la scheda come {name}"),
            Step::Zoom(p) => format!("Zoom al {p}%"),
            Step::Switch { label, on, .. } => {
                format!("{} «{label}»", if *on { "Attiva" } else { "Disattiva" })
            }
        }
    }

    /// Si puo' tornare indietro con "Annulla".
    pub fn reversible(&self) -> bool {
        !matches!(
            self,
            Step::Reload | Step::Bookmark | Step::Hibernate | Step::HibernateInactive
        )
    }
}

/// Minuscole, senza accenti e senza spazi doppi: "Città " -> "citta".
pub fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        out.push(match c {
            'à' | 'á' | 'â' | 'ä' => 'a',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ò' | 'ó' | 'ô' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            '’' => '\'',
            c => c,
        });
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Toglie dall'inizio una delle parole intere indicate.
fn strip_any<'a>(s: &'a str, words: &[&str]) -> Option<&'a str> {
    words.iter().find_map(|w| {
        let rest = s.strip_prefix(w)?;
        (rest.is_empty() || rest.starts_with(' ') || w.ends_with('\'')).then(|| rest.trim_start())
    })
}

/// Cerca `marker` (parole intere) e divide: (prima, dopo). Prende l'ultima occorrenza.
fn split_last<'a>(s: &'a str, marker: &str) -> Option<(&'a str, &'a str)> {
    let at = format!(" {marker}");
    let i = s.rmatch_indices(&at).find_map(|(i, _)| {
        let after = &s[i + at.len()..];
        (after.is_empty() || after.starts_with(' ') || marker.ends_with('\'')).then_some(i)
    })?;
    Some((s[..i].trim_end(), s[i + at.len()..].trim_start()))
}

fn find_name<'a>(list: &'a [(String, String)], name: &str) -> Option<&'a (String, String)> {
    let n = plain(name.trim_matches(['"', '\'', '«', '»']));
    list.iter().find(|(_, l)| plain(l) == n)
}

/// Il testo originale (maiuscole comprese) corrispondente a `plain_part`, se si ritrova.
fn original<'a>(source: &'a str, plain_part: &'a str) -> &'a str {
    let (s, p) = (source.to_lowercase(), plain_part);
    match s.find(p) {
        Some(i) if source.is_char_boundary(i) && source.is_char_boundary(i + p.len()) => {
            source.get(i..i + p.len()).unwrap_or(plain_part)
        }
        _ => plain_part,
    }
}

struct Place {
    split: bool,
    window: bool,
    muted: bool,
    pinned: bool,
    identity: Option<String>,
    group: Option<String>,
    workspace: Option<(String, String)>,
}

/// Toglie dalla coda i modi ("in vista divisa", "nel workspace X"...), finche' ce ne sono.
/// `None` se una destinazione e' nominata ma non esiste.
fn take_places<'a>(mut s: &'a str, source: &'a str, names: &Names) -> Option<(&'a str, Place)> {
    let mut p = Place {
        split: false,
        window: false,
        muted: false,
        pinned: false,
        identity: None,
        group: None,
        workspace: None,
    };
    loop {
        let before = s;
        let padded_end = |tail: &str| s == tail || s.ends_with(&format!(" {tail}"));
        let cut = |tail: &str| s[..s.len() - tail.len()].trim_end();
        let flag = [
            ("in vista divisa", 0),
            ("nella vista divisa", 0),
            ("affiancata", 0),
            ("affiancato", 0),
            ("accanto", 0),
            ("in una nuova finestra", 1),
            ("in un'altra finestra", 1),
            ("in nuova finestra", 1),
            ("in una scheda temporanea", 2),
            ("in una identita' temporanea", 2),
            ("in privato", 2),
            ("senza audio", 3),
            ("silenziata", 3),
            ("silenziato", 3),
            ("fissata", 4),
            ("fissato", 4),
            ("in una nuova scheda", 5),
        ]
        .into_iter()
        .find(|(t, _)| padded_end(t));
        if let Some((tail, kind)) = flag {
            match kind {
                0 => p.split = true,
                1 => p.window = true,
                2 => p.identity = Some("new".into()),
                3 => p.muted = true,
                4 => p.pinned = true,
                _ => {}
            }
            s = cut(tail);
            continue;
        }
        // destinazioni con un nome: solo in coda, e il nome deve esistere
        for marker in ["nel workspace", "in workspace", "sul workspace"] {
            if let Some((head, name)) = split_last(s, marker) {
                let w = find_name(&names.workspaces, name)?;
                p.workspace = Some(w.clone());
                s = head;
            }
        }
        for marker in [
            "con l'identita'",
            "con identita'",
            "con l'identita",
            "con identita",
            "come",
        ] {
            if let Some((head, name)) = split_last(s, marker) {
                match find_name(&names.identities, name) {
                    Some(i) => {
                        p.identity = Some(i.0.clone());
                        s = head;
                    }
                    // "come" e' anche una parola qualunque: "apri come fare il pane"
                    None if marker == "come" => {}
                    None => return None,
                }
            }
        }
        if let Some((head, name)) = split_last(s, "nel gruppo") {
            if name.is_empty() {
                return None;
            }
            p.group = Some(original(source, name).to_string());
            s = head;
        }
        // "in Lavoro": solo se e' proprio il nome di un workspace
        if let Some((head, name)) = split_last(s, "in")
            && let Some(w) = find_name(&names.workspaces, name)
        {
            p.workspace = Some(w.clone());
            s = head;
        }
        if s == before {
            return Some((s, p));
        }
    }
}

fn open_steps(rest: &str, source: &str, names: &Names) -> Option<Vec<Step>> {
    let (target, place) = take_places(rest, source, names)?;
    let target = target.trim();
    let mut out = Vec::new();
    if let Some((id, name)) = place.workspace {
        out.push(Step::Workspace { id, name });
    }
    if target.is_empty() {
        // "apri nel workspace Lavoro"
        return (!out.is_empty()).then_some(out);
    }
    let by_name = |list: &[(String, String)]| {
        list.iter()
            .find(|(n, _)| plain(n) == target)
            .map(|(n, u)| (n.clone(), u.clone()))
    };
    let article = strip_any(target, &["il", "la", "le", "i", "gli", "lo", "l'"]).unwrap_or(target);
    let page = names
        .pages
        .iter()
        .find(|(n, _)| plain(n) == target || plain(n) == article)
        .map(|(n, u)| (n.clone(), u.clone()));
    let (label, url) = page.or_else(|| by_name(&names.sites)).unwrap_or_else(|| {
        let text = original(source, target).to_string();
        let label = if crate::omnibox::is_address(&text) {
            text.clone()
        } else {
            format!("la ricerca «{text}»")
        };
        (label, text)
    });
    out.push(Step::Open {
        target: url,
        label,
        split: place.split,
        window: place.window,
        identity: place.identity,
        group: place.group,
        muted: place.muted,
        pinned: place.pinned,
    });
    Some(out)
}

const THIS: [&str; 7] = [
    "",
    "questa scheda",
    "la scheda",
    "scheda",
    "la pagina",
    "questa pagina",
    "pagina",
];

fn step(s: &str, source: &str, names: &Names) -> Option<Vec<Step>> {
    let one = |st: Step| Some(vec![st]);
    let this = |rest: &str| THIS.contains(&rest);
    if let Some(rest) = strip_any(s, &["passa al workspace", "vai al workspace", "workspace"]) {
        let (id, name) = find_name(&names.workspaces, rest)?.clone();
        return one(Step::Workspace { id, name });
    }
    if let Some(rest) = strip_any(
        s,
        &["crea il workspace", "crea workspace", "nuovo workspace"],
    ) {
        let name = original(source, rest).trim();
        return (!name.is_empty() && name.len() <= 40)
            .then(|| vec![Step::CreateWorkspace(name.to_string())]);
    }
    if let Some(rest) = strip_any(s, &["riapri come", "riapri la scheda come"]) {
        if rest == "temporanea" {
            return one(Step::Identity {
                id: "new".into(),
                name: "identita' temporanea".into(),
            });
        }
        let (id, name) = find_name(&names.identities, rest)?.clone();
        return one(Step::Identity { id, name });
    }
    if let Some(rest) = strip_any(s, &["riapri"]) {
        return ["", "la scheda chiusa", "l'ultima scheda", "scheda chiusa"]
            .contains(&rest)
            .then(|| vec![Step::Reopen]);
    }
    if let Some(rest) = strip_any(s, &["apri", "vai a", "vai su", "mostra", "cerca"]) {
        return open_steps(rest, source, names);
    }
    if let Some(rest) = strip_any(s, &["chiudi"]) {
        return match rest {
            "le altre schede" | "le altre" | "tutte le altre" => one(Step::CloseOthers),
            "la vista divisa" | "vista divisa" => one(Step::Split(false)),
            r if this(r) => one(Step::CloseTab),
            r => {
                let g = strip_any(r, &["il gruppo", "gruppo"])?;
                let name = names.groups.iter().find(|n| plain(n) == g)?;
                one(Step::CloseGroup(name.clone()))
            }
        };
    }
    if let Some(rest) = strip_any(s, &["iberna"]) {
        return match rest {
            "le schede inattive" | "le altre schede" | "tutto" | "le inattive" => {
                one(Step::HibernateInactive)
            }
            r if this(r) => one(Step::Hibernate),
            _ => None,
        };
    }
    if let Some(rest) = strip_any(s, &["silenzia", "togli l'audio", "muto"]) {
        return this(rest).then(|| vec![Step::Mute(true)]);
    }
    if strip_any(s, &["riattiva l'audio", "riattiva audio"]) == Some("") {
        return one(Step::Mute(false));
    }
    if let Some(rest) = strip_any(s, &["fissa"]) {
        return this(rest).then(|| vec![Step::Pin(true)]);
    }
    if let Some(rest) = strip_any(s, &["sblocca"]) {
        return this(rest).then(|| vec![Step::Pin(false)]);
    }
    if let Some(rest) = strip_any(s, &["duplica"]) {
        return this(rest).then(|| vec![Step::Duplicate]);
    }
    if let Some(rest) = strip_any(s, &["ricarica"]) {
        return this(rest).then(|| vec![Step::Reload]);
    }
    if let Some(rest) = strip_any(s, &["aggiungi ai segnalibri", "salva nei segnalibri"]) {
        return this(rest).then(|| vec![Step::Bookmark]);
    }
    if let Some(rest) = strip_any(s, &["sposta nel gruppo", "sposta la scheda nel gruppo"]) {
        let name = original(source, rest).trim();
        return (!name.is_empty()).then(|| vec![Step::Group(name.to_string())]);
    }
    if let Some(rest) = strip_any(s, &["zoom al", "zoom"]) {
        let p: u32 = rest.trim_end_matches('%').trim().parse().ok()?;
        return (25..=500).contains(&p).then(|| vec![Step::Zoom(p)]);
    }
    for (verb, on) in [
        ("attiva", true),
        ("accendi", true),
        ("disattiva", false),
        ("spegni", false),
    ] {
        if let Some(rest) = strip_any(s, &[verb]) {
            if ["la vista divisa", "vista divisa"].contains(&rest) {
                return one(Step::Split(on));
            }
            let bare = strip_any(rest, &["il", "la", "le", "i", "gli", "lo", "l'"]).unwrap_or(rest);
            let (id, label) = names
                .switches
                .iter()
                .find(|(_, l)| plain(l) == rest || plain(l) == bare)?
                .clone();
            return one(Step::Switch { id, label, on });
        }
    }
    None
}

/// Passi della frase, o `None` se anche una sola parte non e' chiara.
pub fn parse(input: &str, names: &Names) -> Option<Vec<Step>> {
    let text = plain(input);
    if text.len() > 400 {
        return None;
    }
    // si divide solo dove la parte dopo comincia con un comando: "apri rock e blues" resta intero
    let mut parts: Vec<String> = Vec::new();
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let mut cut = None;
        for sep in [" e poi ", " poi ", "; ", ", ", " e "] {
            for (i, _) in rest.match_indices(sep) {
                let after = rest[i + sep.len()..].trim_start();
                let first = &rest[..i];
                if cut.is_none_or(|(c, _)| i < c)
                    && step(first, input, names).is_some()
                    && parse(after, names).is_some()
                {
                    cut = Some((i, sep.len()));
                    break;
                }
            }
        }
        match cut {
            Some((i, n)) => {
                parts.push(rest[..i].trim().to_string());
                rest = rest[i + n..].trim_start();
            }
            None => {
                parts.push(rest.trim().to_string());
                rest = "";
            }
        }
    }
    let mut out = Vec::new();
    for p in &parts {
        out.extend(step(p, input, names)?);
    }
    (!out.is_empty() && out.len() <= 12).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Names {
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        Names {
            workspaces: vec![pair("lavoro", "Lavoro"), pair("personale", "Personale")],
            identities: vec![pair("id-1", "Cliente Rossi")],
            groups: vec!["Ricerca".into()],
            sites: vec![
                pair("GitHub", "https://github.com"),
                pair("Gmail", "https://mail.google.com"),
            ],
            pages: vec![
                pair("Cronologia", "chrust://history"),
                pair("Macchina del tempo", "chrust://timeline"),
            ],
            switches: vec![pair("https_only", "Solo HTTPS")],
        }
    }

    fn told(s: &str) -> Option<Vec<String>> {
        Some(parse(s, &names())?.iter().map(Step::describe).collect())
    }

    #[test]
    fn the_example_of_the_request() {
        let steps = parse("apri GitHub in vista divisa nel workspace Lavoro", &names()).unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!(
            steps[0],
            Step::Workspace {
                id: "lavoro".into(),
                name: "Lavoro".into()
            }
        );
        let Step::Open { target, split, .. } = &steps[1] else {
            panic!("{steps:?}");
        };
        assert_eq!((target.as_str(), *split), ("https://github.com", true));
        // l'ordine dei modi non conta
        assert_eq!(
            told("Apri github nel workspace lavoro in vista divisa"),
            told("apri GitHub in vista divisa nel workspace Lavoro")
        );
    }

    #[test]
    fn steps_can_be_chained() {
        assert_eq!(
            told("passa al workspace Lavoro, apri gmail e poi iberna le schede inattive").unwrap(),
            [
                "Passa al workspace Lavoro",
                "Apri Gmail",
                "Iberna le schede inattive"
            ]
        );
        assert_eq!(
            told("silenzia la scheda e fissa e sposta nel gruppo Musica Nuova").unwrap(),
            [
                "Silenzia la scheda",
                "Fissa la scheda",
                "Sposta la scheda nel gruppo Musica Nuova"
            ]
        );
    }

    #[test]
    fn a_conjunction_inside_a_search_is_not_a_command() {
        let r = told("cerca rock e blues").unwrap();
        assert_eq!(r, ["Apri la ricerca «rock e blues»"]);
        let r = told("apri come fare il pane").unwrap();
        assert_eq!(r, ["Apri la ricerca «come fare il pane»"]);
    }

    #[test]
    fn places_and_names() {
        assert_eq!(
            told("apri gmail come cliente rossi").unwrap(),
            ["Apri Gmail con l'identita' scelta"]
        );
        assert_eq!(
            told("apri example.com in una nuova finestra").unwrap(),
            ["Apri example.com in una nuova finestra"]
        );
        assert_eq!(
            told("apri github in una scheda temporanea senza audio nel gruppo Codice").unwrap(),
            ["Apri GitHub in una scheda temporanea nel gruppo Codice, senza audio"]
        );
        assert_eq!(told("mostra la cronologia").unwrap(), ["Apri Cronologia"]);
        assert_eq!(
            told("disattiva solo https").unwrap(),
            ["Disattiva «Solo HTTPS»"]
        );
        assert_eq!(told("zoom 125%").unwrap(), ["Zoom al 125%"]);
        assert_eq!(
            told("chiudi il gruppo ricerca").unwrap(),
            ["Chiudi il gruppo Ricerca"]
        );
    }

    #[test]
    fn unclear_sentences_do_nothing() {
        for s in [
            "",
            "ricetta del pane",
            "apri",
            "apri gmail nel workspace Inesistente",
            "chiudi il gruppo Inesistente",
            "attiva la magia",
            "zoom 9000",
            "passa al workspace",
            "silenzia tutto il mondo",
            "apri gmail e poi fai il caffe'",
        ] {
            let r = told(s);
            // "e poi fai il caffe'" non e' un comando: resta parte della ricerca, mai un'azione
            let only_search = r
                .as_ref()
                .is_some_and(|l| l.len() == 1 && l[0].starts_with("Apri la ricerca"));
            assert!(r.is_none() || only_search, "{s}: {r:?}");
        }
        assert!(told(&format!("apri {}", "x ".repeat(400))).is_none());
    }
}
