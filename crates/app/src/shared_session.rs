//! Schede condivise tra tutte le finestre di Chrust.
//!
//! Ogni finestra e' un processo. Tutte leggono e scrivono `session.json`, ma nessuna lo
//! sostituisce con il proprio stato: scrive solo cio' che ha cambiato lei (`Delta`) sopra cio'
//! che c'e' in quel momento, tenendo un file di blocco. Cosi' due finestre che salvano insieme
//! non si cancellano le schede, e una finestra appena aperta (o rimasta indietro) non puo'
//! svuotare un workspace che non ha ancora letto.
//!
//! La chiave di una scheda e' il suo `uid`, uguale in tutte le finestre.

use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

/// La pagina aperta: queste voci viaggiano insieme quando cambia l'indirizzo.
pub const PAGE: [&str; 6] = ["url", "title", "nav", "nav_idx", "scroll_x", "scroll_y"];
/// Le scelte dell'utente sulla scheda.
const CHOICES: [&str; 4] = ["custom_title", "pinned", "group", "identity"];
/// Attesa massima del file di blocco: oltre, si riprova al giro dopo (l'interfaccia non si ferma).
const LOCK_WAIT: Duration = Duration::from_millis(400);

/// Cio' che una finestra ha cambiato tra due suoi stati.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Delta {
    pub removed: Vec<String>,
    pub added: Vec<Added>,
    pub changed: Vec<Changed>,
    /// Workspace riordinati (o con schede arrivate da un altro workspace): ordine completo.
    pub order: Vec<(String, Vec<String>)>,
    /// Voci delle mappe `MAPS`: `None` = tolta.
    pub maps: Vec<(&'static str, String, Option<Value>)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Added {
    pub ws: String,
    /// Scheda che la precede (None = in testa).
    pub after: Option<String>,
    pub tab: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Changed {
    pub uid: String,
    /// Indirizzo nella finestra che ha cambiato la scheda.
    pub url: String,
    /// L'indirizzo e' cambiato: la pagina nuova sostituisce quella di prima.
    pub moved: bool,
    pub set: Vec<(&'static str, Value)>,
}

/// Mappe condivise oltre alle schede.
const MAPS: [&str; 3] = ["group_colors", "groups", "workspaces"];

fn uid(tab: &Value) -> &str {
    tab["uid"].as_str().unwrap_or("")
}

fn tabs(entry: &Value) -> &[Value] {
    entry["tabs"].as_array().map_or(&[], Vec::as_slice)
}

fn workspaces(doc: &Value) -> impl Iterator<Item = (&String, &Value)> {
    doc["ws"].as_object().into_iter().flatten()
}

fn index(doc: &Value) -> HashMap<&str, (&str, &Value)> {
    workspaces(doc)
        .flat_map(|(ws, e)| tabs(e).iter().map(move |t| (uid(t), (ws.as_str(), t))))
        .filter(|(u, _)| !u.is_empty())
        .collect()
}

/// Uid di tutte le schede del documento.
pub fn uids(doc: &Value) -> HashSet<&str> {
    index(doc).into_keys().collect()
}

/// Pagina vuota o Impostazioni, senza gruppo ne' nome: resta della finestra che l'ha aperta.
pub fn is_local(tab: &Value) -> bool {
    matches!(
        tab["url"].as_str(),
        Some("chrust://newtab" | "chrust://settings")
    ) && tab["pinned"] != true
        && ["group", "custom_title"]
            .iter()
            .all(|k| tab[*k].as_str().unwrap_or("").is_empty())
}

/// Prepara un documento letto da disco: ogni scheda ha un uid, uguale in ogni finestra che
/// legge lo stesso file (le sessioni delle versioni vecchie non ne avevano), e nessuno e' doppio.
pub fn normalize(doc: &mut Value) {
    let mut seen = HashSet::new();
    let Some(map) = doc["ws"].as_object_mut() else {
        return;
    };
    for (ws, entry) in map {
        let Some(list) = entry["tabs"].as_array_mut() else {
            continue;
        };
        for (i, t) in list.iter_mut().enumerate() {
            if !t.is_object() {
                continue;
            }
            let valid = |u: &str| u.len() == 32 && u.bytes().all(|b| b.is_ascii_hexdigit());
            if !valid(uid(t)) || seen.contains(uid(t)) {
                let mut salt = 0u32;
                loop {
                    let u = stable_uid(&format!(
                        "{ws}\n{i}\n{}\n{salt}",
                        t["url"].as_str().unwrap_or("")
                    ));
                    if !seen.contains(&u) {
                        t["uid"] = json!(u);
                        break;
                    }
                    salt += 1;
                }
            }
            seen.insert(uid(t).to_string());
        }
    }
}

/// 128 bit FNV-1a in esadecimale: serve solo a dare lo stesso nome alla stessa scheda.
fn stable_uid(text: &str) -> String {
    let mut h: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for b in text.bytes() {
        h ^= u128::from(b);
        h = h.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    }
    format!("{h:032x}")
}

/// Differenze da `old` a `new`, due stati della stessa finestra (o dello stesso file).
pub fn delta(old: &Value, new: &Value) -> Delta {
    let (before, after) = (index(old), index(new));
    let mut d = Delta::default();
    for (_, e) in workspaces(old) {
        for t in tabs(e) {
            if !uid(t).is_empty() && !after.contains_key(uid(t)) {
                d.removed.push(uid(t).to_string());
            }
        }
    }
    for (ws, e) in workspaces(new) {
        let mut prev: Option<String> = None;
        for t in tabs(e) {
            let u = uid(t);
            if u.is_empty() {
                continue;
            }
            match before.get(u) {
                None => d.added.push(Added {
                    ws: ws.clone(),
                    after: prev.clone(),
                    tab: t.clone(),
                }),
                Some((_, o)) => {
                    let moved = o["url"] != t["url"];
                    let set: Vec<_> = PAGE
                        .iter()
                        .filter(|k| moved || o[**k] != t[**k])
                        .chain(CHOICES.iter().filter(|k| o[**k] != t[**k]))
                        .map(|k| (*k, t[*k].clone()))
                        .collect();
                    if !set.is_empty() {
                        d.changed.push(Changed {
                            uid: u.to_string(),
                            url: t["url"].as_str().unwrap_or("").to_string(),
                            moved,
                            set,
                        });
                    }
                }
            }
            prev = Some(u.to_string());
        }
        // ordine: contano solo le schede presenti prima e dopo
        let was: Vec<&str> = tabs(&old["ws"][ws.as_str()])
            .iter()
            .map(uid)
            .filter(|u| after.get(u).is_some_and(|(w, _)| w == ws))
            .collect();
        let is: Vec<&str> = tabs(e)
            .iter()
            .map(uid)
            .filter(|u| before.contains_key(u))
            .collect();
        if was != is {
            let all = tabs(e).iter().map(|t| uid(t).to_string()).collect();
            d.order.push((ws.clone(), all));
        }
    }
    for name in MAPS {
        let empty = Map::new();
        let o = old[name].as_object().unwrap_or(&empty);
        let n = new[name].as_object().unwrap_or(&empty);
        for (k, v) in n {
            if o.get(k) != Some(v) {
                d.maps.push((name, k.clone(), Some(v.clone())));
            }
        }
        for k in o.keys().filter(|k| !n.contains_key(*k)) {
            d.maps.push((name, k.clone(), None));
        }
    }
    d
}

/// Voci di `c` da applicare a una scheda che ora si trova all'indirizzo `url`: titolo e
/// scorrimento di una pagina che nel frattempo e' cambiata altrove non contano piu'.
pub fn applicable<'a>(
    c: &'a Changed,
    url: &str,
) -> impl Iterator<Item = &'a (&'static str, Value)> {
    let page = c.moved || c.url == url;
    c.set.iter().filter(move |(k, _)| page || !PAGE.contains(k))
}

fn list_mut<'a>(doc: &'a mut Value, ws: &str) -> &'a mut Vec<Value> {
    if !doc["ws"].is_object() {
        doc["ws"] = json!({});
    }
    let entry = &mut doc["ws"][ws];
    if !entry["tabs"].is_array() {
        *entry = json!({"active": 0, "tabs": []});
    }
    entry["tabs"].as_array_mut().expect("appena creata")
}

/// Applica `d` a `doc`. Una scheda chiusa altrove resta chiusa; una gia' presente non si ripete.
pub fn apply(d: &Delta, doc: &mut Value) {
    let gone: HashSet<&str> = d.removed.iter().map(String::as_str).collect();
    if let Some(map) = doc["ws"].as_object_mut() {
        for e in map.values_mut() {
            if let Some(list) = e["tabs"].as_array_mut() {
                list.retain(|t| !gone.contains(uid(t)));
                for t in list {
                    let id = uid(t).to_string();
                    for c in d.changed.iter().filter(|c| c.uid == id) {
                        let url = t["url"].as_str().unwrap_or("").to_string();
                        for (k, v) in applicable(c, &url) {
                            t[*k] = v.clone();
                        }
                    }
                }
            }
        }
    }
    for a in &d.added {
        if index(doc).contains_key(uid(&a.tab)) {
            continue;
        }
        let list = list_mut(doc, &a.ws);
        let at = match &a.after {
            None => 0,
            Some(p) => list
                .iter()
                .position(|t| uid(t) == p)
                .map_or(list.len(), |i| i + 1),
        };
        list.insert(at, a.tab.clone());
    }
    for (ws, order) in &d.order {
        // una scheda arrivata da un altro workspace si sposta, non si copia
        let mut moved = Vec::new();
        if let Some(map) = doc["ws"].as_object_mut() {
            for (_, e) in map.iter_mut().filter(|(w, _)| *w != ws) {
                if let Some(list) = e["tabs"].as_array_mut() {
                    moved.extend(list.extract_if(.., |t| order.iter().any(|u| u == uid(t))));
                }
            }
        }
        let list = list_mut(doc, ws);
        list.extend(moved);
        reorder(list, order, uid);
    }
    for (name, key, value) in &d.maps {
        if !doc[*name].is_object() {
            doc[*name] = json!({});
        }
        let map = doc[*name].as_object_mut().expect("appena creata");
        match value {
            Some(v) => {
                map.insert(key.clone(), v.clone());
            }
            None => {
                map.remove(key);
            }
        }
    }
}

/// Mette gli elementi elencati in `order` in quell'ordine; gli altri restano dopo quello che
/// li precedeva.
pub fn reorder<T>(list: &mut Vec<T>, order: &[String], key: impl Fn(&T) -> &str) {
    let rank: HashMap<&str, usize> = order
        .iter()
        .enumerate()
        .map(|(i, u)| (u.as_str(), i))
        .collect();
    // blocchi: un elemento elencato seguito da quelli non elencati che gli stanno dietro
    let mut head = Vec::new();
    let mut blocks: Vec<(usize, Vec<T>)> = Vec::new();
    for t in list.drain(..) {
        match (rank.get(key(&t)).copied(), blocks.last_mut()) {
            (Some(r), _) => blocks.push((r, vec![t])),
            (None, Some((_, b))) => b.push(t),
            (None, None) => head.push(t),
        }
    }
    blocks.sort_by_key(|(r, _)| *r);
    list.extend(head);
    list.extend(blocks.into_iter().flat_map(|(_, b)| b));
}

/// Legge il documento condiviso; None se manca o non e' leggibile.
pub fn read(path: &Path) -> Option<Value> {
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    if !v["ws"].is_object() {
        return None;
    }
    normalize(&mut v);
    Some(v)
}

/// Blocco tra processi: si libera da solo se la finestra che lo tiene si chiude o si blocca.
fn lock(path: &Path) -> std::io::Result<std::fs::File> {
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    let t0 = Instant::now();
    loop {
        match f.try_lock() {
            Ok(()) => return Ok(f),
            Err(std::fs::TryLockError::WouldBlock) if t0.elapsed() < LOCK_WAIT => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(e),
        }
    }
}

/// Esito di uno scambio.
pub struct Committed {
    pub doc: Value,
    /// Sul disco e' tornato un file piu' vecchio (aggiornamento annullato, riparazione, una
    /// versione precedente di Chrust): le schede che vi mancano non sono state chiuse da nessuno.
    pub replaced: bool,
}

fn rev(doc: &Value) -> u64 {
    doc["rev"].as_u64().unwrap_or(0)
}

/// Scrive sopra il documento attuale cio' che questa finestra ha cambiato da `before` a `mine`.
/// `seen` e' l'ultimo documento letto: vale se il file e' sparito o rovinato. `own` completa il
/// risultato (scheda attiva, vista divisa, gruppi salvati...).
pub fn commit(
    path: &Path,
    before: &Value,
    mine: &Value,
    seen: &Value,
    own: impl FnOnce(&mut Value),
) -> std::io::Result<Committed> {
    let _lock = lock(&path.with_extension("lock"))?;
    let disk = read(path);
    let replaced = !seen["lineage"].is_null()
        && disk
            .as_ref()
            .is_some_and(|d| d["lineage"] != seen["lineage"] || rev(d) < rev(seen));
    let mut doc = disk.clone().unwrap_or_else(|| seen.clone());
    if replaced {
        tracing::warn!(
            "sessione: sul disco c'e' una versione precedente, la unisco alle schede aperte"
        );
        // tutto cio' che e' aperto qui e' da rimettere, niente da togliere
        apply(&delta(&json!({"ws": {}}), mine), &mut doc);
        doc["lineage"] = seen["lineage"].clone();
    } else {
        apply(&delta(before, mine), &mut doc);
    }
    if doc["lineage"].is_null() {
        doc["lineage"] = json!(common::new_uid());
    }
    own(&mut doc);
    if disk.as_ref() != Some(&doc) {
        doc["rev"] = json!(rev(&doc).max(rev(seen)) + 1);
        common::fsutil::write_atomic(path, doc.to_string().as_bytes())?;
    }
    Ok(Committed { doc, replaced })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(u: &str, url: &str, group: &str) -> Value {
        json!({"uid": u, "url": url, "title": url, "custom_title": "", "pinned": false,
               "group": group, "identity": "", "nav": [url], "nav_idx": 0,
               "scroll_x": 0.0, "scroll_y": 0.0})
    }

    fn doc(list: &[(&str, &[Value])]) -> Value {
        let ws: Map<String, Value> = list
            .iter()
            .map(|(w, t)| ((*w).to_string(), json!({"active": 0, "tabs": t})))
            .collect();
        json!({"version": 3, "ws": ws, "group_colors": {}, "groups": {}})
    }

    fn list(d: &Value, ws: &str) -> Vec<String> {
        tabs(&d["ws"][ws])
            .iter()
            .map(|t| uid(t).to_string())
            .collect()
    }

    fn work() -> Value {
        doc(&[
            ("casa", &[tab("w", "https://w/", "")]),
            (
                "lavoro",
                &[
                    tab("a", "https://a/", "Ufficio"),
                    tab("b", "https://b/", "Ufficio"),
                    tab("c", "https://c/", "Corsi"),
                    tab("d", "https://d/", "Corsi"),
                ],
            ),
        ])
    }

    #[test]
    fn a_window_that_never_read_the_tabs_cannot_erase_them() {
        // il difetto del 22 dicembre: finestra aggiuntiva vuota
        let empty = doc(&[("casa", &[])]);
        let mine = doc(&[("casa", &[tab("n", "https://n/", "")])]);
        let mut disk = work();
        apply(&delta(&empty, &mine), &mut disk);
        assert_eq!(list(&disk, "lavoro"), ["a", "b", "c", "d"]);
        assert_eq!(list(&disk, "casa").len(), 2);
    }

    #[test]
    fn two_windows_saving_keep_each_others_changes() {
        let base = work();
        let (mut one, mut two) = (base.clone(), base.clone());
        list_mut(&mut one, "lavoro").insert(1, tab("x", "https://x/", "Ufficio"));
        list_mut(&mut two, "lavoro").remove(3);
        two["ws"]["lavoro"]["tabs"][2]["custom_title"] = json!("Calendario");
        let mut disk = base.clone();
        apply(&delta(&base, &one), &mut disk);
        apply(&delta(&base, &two), &mut disk);
        assert_eq!(list(&disk, "lavoro"), ["a", "x", "b", "c"]);
        assert_eq!(
            disk["ws"]["lavoro"]["tabs"][3]["custom_title"],
            "Calendario"
        );
        // stesso risultato nell'altro ordine
        let mut other = base.clone();
        apply(&delta(&base, &two), &mut other);
        apply(&delta(&base, &one), &mut other);
        assert_eq!(disk, other);
    }

    #[test]
    fn applying_twice_does_not_duplicate() {
        let base = work();
        let mut mine = base.clone();
        list_mut(&mut mine, "casa").push(tab("x", "https://x/", ""));
        let d = delta(&base, &mine);
        let mut disk = base.clone();
        apply(&d, &mut disk);
        apply(&d, &mut disk);
        assert_eq!(list(&disk, "casa"), ["w", "x"]);
        assert_eq!(delta(&disk, &disk), Delta::default());
    }

    #[test]
    fn a_closed_tab_does_not_come_back_from_a_late_change() {
        let base = work();
        let mut closing = base.clone();
        list_mut(&mut closing, "lavoro").remove(0);
        let mut late = base.clone();
        late["ws"]["lavoro"]["tabs"][0]["title"] = json!("(1) A");
        let mut disk = base.clone();
        apply(&delta(&base, &closing), &mut disk);
        apply(&delta(&base, &late), &mut disk);
        assert_eq!(list(&disk, "lavoro"), ["b", "c", "d"]);
    }

    #[test]
    fn a_stale_title_does_not_undo_a_navigation_elsewhere() {
        let base = work();
        let mut nav = base.clone();
        let t = &mut nav["ws"]["lavoro"]["tabs"][0];
        t["url"] = json!("https://a/nuova");
        t["title"] = json!("Nuova");
        let mut old = base.clone();
        old["ws"]["lavoro"]["tabs"][0]["title"] = json!("(1) A");
        old["ws"]["lavoro"]["tabs"][0]["group"] = json!("Altro");
        let mut disk = base.clone();
        apply(&delta(&base, &nav), &mut disk);
        apply(&delta(&base, &old), &mut disk);
        let t = &disk["ws"]["lavoro"]["tabs"][0];
        assert_eq!(t["url"], "https://a/nuova");
        assert_eq!(t["title"], "Nuova");
        assert_eq!(t["group"], "Altro");
    }

    #[test]
    fn reordering_keeps_tabs_the_other_window_does_not_know() {
        let base = work();
        let mut mine = base.clone();
        list_mut(&mut mine, "lavoro").swap(0, 1);
        let mut disk = base.clone();
        list_mut(&mut disk, "lavoro").insert(1, tab("x", "https://x/", "Ufficio"));
        apply(&delta(&base, &mine), &mut disk);
        assert_eq!(list(&disk, "lavoro"), ["b", "a", "x", "c", "d"]);
    }

    #[test]
    fn a_tab_moved_to_another_workspace_is_moved_not_copied() {
        let base = work();
        let mut mine = base.clone();
        let t = list_mut(&mut mine, "lavoro").remove(0);
        list_mut(&mut mine, "casa").push(t);
        let mut disk = base.clone();
        apply(&delta(&base, &mine), &mut disk);
        assert_eq!(list(&disk, "casa"), ["w", "a"]);
        assert_eq!(list(&disk, "lavoro"), ["b", "c", "d"]);
    }

    #[test]
    fn colors_and_saved_groups_merge_by_name() {
        let base = work();
        let (mut one, mut two) = (base.clone(), base.clone());
        one["groups"]["lavoro/Ufficio"] = json!({"tabs": [1]});
        two["group_colors"]["Corsi"] = json!(3);
        let mut disk = base.clone();
        apply(&delta(&base, &one), &mut disk);
        apply(&delta(&base, &two), &mut disk);
        assert_eq!(disk["groups"]["lavoro/Ufficio"]["tabs"][0], 1);
        assert_eq!(disk["group_colors"]["Corsi"], 3);
        let mut without = one.clone();
        without["groups"] = json!({});
        apply(&delta(&one, &without), &mut disk);
        assert!(disk["groups"]["lavoro/Ufficio"].is_null());
    }

    #[test]
    fn old_sessions_get_the_same_uid_in_every_window() {
        let mut a = json!({"ws": {"lavoro": {"active": 0, "tabs": [
            {"url": "https://a/"}, {"url": "https://a/"}, {"url": "https://b/", "uid": "corto"}]}}});
        let mut b = a.clone();
        normalize(&mut a);
        normalize(&mut b);
        assert_eq!(a, b);
        let u = list(&a, "lavoro");
        assert!(u.iter().all(|x| x.len() == 32));
        assert_eq!(u.iter().collect::<HashSet<_>>().len(), 3);
    }

    #[test]
    fn blank_and_settings_tabs_stay_in_their_window() {
        assert!(is_local(&tab("n", "chrust://newtab", "")));
        assert!(is_local(&tab("s", "chrust://settings", "")));
        assert!(!is_local(&tab("n", "chrust://newtab", "Ufficio")));
        assert!(!is_local(&tab("a", "https://a/", "")));
    }

    #[test]
    fn commit_survives_a_damaged_file_and_concurrent_writers() {
        let dir = std::env::temp_dir().join(format!("chrust-shared-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("session.json");
        let mut base = work();
        normalize(&mut base);
        let save = |mine: &Value, seen: &Value| commit(&path, &base, mine, seen, |_| {});
        let first = save(&base, &base).unwrap().doc;
        assert_eq!(rev(&first), 1);
        // niente di nuovo: il file non si riscrive
        assert_eq!(save(&base, &first).unwrap().doc, first);
        // file rovinato: vale l'ultimo stato letto
        std::fs::write(&path, "{ rotto").unwrap();
        let doc = save(&base, &first).unwrap().doc;
        assert_eq!(list(&doc, "lavoro").len(), 4);
        // dieci finestre aprono una scheda nello stesso momento: si trovano tutte
        std::thread::scope(|s| {
            for i in 0..10 {
                let (path, base) = (&path, &base);
                s.spawn(move || {
                    let mut mine = base.clone();
                    let t = tab(&format!("{i:032x}"), &format!("https://n{i}/"), "");
                    list_mut(&mut mine, "casa").push(t);
                    while commit(path, base, &mine, base, |_| {}).is_err() {}
                });
            }
        });
        let end = read(&path).unwrap();
        assert_eq!(list(&end, "casa").len(), 11);
        assert_eq!(list(&end, "lavoro").len(), 4);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_older_file_put_back_does_not_close_the_open_tabs() {
        let dir = std::env::temp_dir().join(format!("chrust-shared-old-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("session.json");
        let mut old = work();
        normalize(&mut old);
        let first = commit(&path, &old, &old, &old, |_| {}).unwrap().doc;
        let backup = std::fs::read(&path).unwrap();
        let mut mine = old.clone();
        let new = "0123456789abcdef0123456789abcdef";
        list_mut(&mut mine, "casa").push(tab(new, "https://nuova/", ""));
        let seen = commit(&path, &old, &mine, &first, |_| {}).unwrap().doc;
        // aggiornamento annullato: torna il file di prima, o quello di una versione vecchia
        for text in [backup, old.to_string().into_bytes()] {
            std::fs::write(&path, text).unwrap();
            let c = commit(&path, &mine, &mine, &seen, |_| {}).unwrap();
            assert!(c.replaced);
            assert!(list(&c.doc, "casa").contains(&new.to_string()));
            assert_eq!(list(&c.doc, "lavoro").len(), 4);
            assert!(rev(&c.doc) > rev(&seen));
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
