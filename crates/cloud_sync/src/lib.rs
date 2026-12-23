//! Bundle di sincronizzazione tra PC: struttura, merge per record e cifratura.
#![forbid(unsafe_code)]

pub mod copies;
pub mod records;
pub mod transport;

pub use records::{Record, Shadow};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use vault::Entry;
use vault::container::{self, Header, KdfParams};

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("bundle non decifrabile (password errata o dati alterati)")]
    Undecryptable,
    #[error("bundle non valido: {0}")]
    Invalid(String),
    #[error("crittografia: {0}")]
    Crypto(String),
    #[error(
        "la password di sincronizzazione e' stata cambiata su un altro PC: disattiva e riattiva con quella nuova"
    )]
    OtherPassword,
    #[error("{0}")]
    Transport(#[from] transport::TransportError),
}

pub type Result<T> = std::result::Result<T, SyncError>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub uuid: String,
    pub parent: Option<String>,
    pub title: String,
    pub url: Option<String>,
    pub position: i64,
    pub updated_at: i64,
    pub deleted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Visit {
    pub url: String,
    pub title: String,
    pub visits: i64,
    pub last_visit: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Permission {
    pub origin: String,
    pub kind: String,
    pub state: String,
    pub updated_at: i64,
}

/// Valore con marca temporale: vince il piu recente.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stamped {
    pub updated_at: i64,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceTabs {
    pub name: String,
    pub updated_at: i64,
    pub tabs: Vec<(String, String)>,
}

/// Cronologia cancellata dall'utente: non deve tornare dagli altri PC.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Wipe {
    pub from: i64,
    pub to: i64,
    /// Impronta di un solo indirizzo; `None` = tutto il periodo.
    #[serde(default)]
    pub url: Option<String>,
}

impl Wipe {
    pub fn covers(&self, v: &Visit) -> bool {
        (self.from..=self.to).contains(&v.last_visit)
            && self
                .url
                .as_ref()
                .is_none_or(|h| *h == records::fingerprint(&v.url))
    }
}

/// Mai qui dentro: cookie, immagini delle schede, memoria personale, schede temporanee.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Bundle {
    pub bookmarks: Vec<Bookmark>,
    pub history: Vec<Visit>,
    pub permissions: Vec<Permission>,
    pub devices: BTreeMap<String, DeviceTabs>,
    pub settings: Option<Stamped>,
    pub theme: Option<Stamped>,
    pub google_client: Option<Stamped>,
    pub userscripts: BTreeMap<String, Stamped>,
    /// `None`: archivio non disponibile (bloccato) su chi ha scritto il bundle.
    pub vault: Option<Vec<Entry>>,
    /// Voci singole: `set:`, `script:`, `css:`, `rule:`, `identity:`, `ws:`, `theme`.
    pub records: BTreeMap<String, Record>,
    pub wipes: Vec<Wipe>,
}

/// Tolleranza per gli orologi non allineati: oltre, una data e' "nel futuro".
const CLOCK_SLACK: i64 = 86_400_000;
/// Visite di una pagina credibili per una persona.
const MAX_VISITS: i64 = 100_000;
const MAX_URL: usize = 4096;

fn is_web(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://")) && url.len() <= MAX_URL
}

impl Bundle {
    /// Da chiamare su ogni pacchetto prima di unirlo. Vince la data piu' recente: una data nel
    /// futuro vincerebbe per sempre su modifiche ed eliminazioni di tutti i PC, e una visita
    /// datata oltre "adesso" non sarebbe coperta da nessuna cancellazione. Percio' le date si
    /// fermano a `now` piu' un giorno; restano solo indirizzi web e contatori credibili.
    pub fn sanitize(&mut self, now: i64) {
        let cap = now.saturating_add(CLOCK_SLACK);
        let clamp = |t: &mut i64| *t = (*t).min(cap);
        self.bookmarks
            .retain(|b| b.url.as_deref().is_none_or(is_web));
        self.bookmarks
            .iter_mut()
            .for_each(|b| clamp(&mut b.updated_at));
        self.history
            .retain(|v| is_web(&v.url) && (0..=cap).contains(&v.last_visit));
        for v in &mut self.history {
            v.visits = v.visits.clamp(1, MAX_VISITS);
        }
        self.permissions
            .iter_mut()
            .for_each(|p| clamp(&mut p.updated_at));
        for d in self.devices.values_mut() {
            clamp(&mut d.updated_at);
            // si aprono con un clic: un `file://server/...` farebbe collegare a quel server
            d.tabs.retain(|(_, url)| is_web(url));
        }
        self.userscripts
            .values_mut()
            .for_each(|s| clamp(&mut s.updated_at));
        for s in [&mut self.settings, &mut self.theme, &mut self.google_client]
            .into_iter()
            .flatten()
        {
            clamp(&mut s.updated_at);
        }
        for e in self.vault.iter_mut().flatten() {
            clamp(&mut e.updated_at);
        }
        self.records
            .values_mut()
            .for_each(|r| clamp(&mut r.updated_at));
        self.wipes.retain(|w| (0..=cap).contains(&w.from));
        self.wipes.iter_mut().for_each(|w| clamp(&mut w.to));
    }
}

/// A parita' di data decide il contenuto, cosi' tutti i PC scelgono lo stesso.
fn wins<T: Serialize + PartialEq>(new: &T, cur: &T, stamp: impl Fn(&T) -> i64) -> bool {
    match stamp(new).cmp(&stamp(cur)) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => {
            new != cur && serde_json::to_string(new).ok() > serde_json::to_string(cur).ok()
        }
    }
}

fn newer<T: Clone + Serialize + PartialEq>(
    map: &mut BTreeMap<String, T>,
    key: &str,
    incoming: &T,
    stamp: impl Fn(&T) -> i64,
) {
    match map.get(key) {
        Some(cur) if !wins(incoming, cur, &stamp) => {}
        _ => {
            map.insert(key.to_string(), incoming.clone());
        }
    }
}

fn merge_stamped(a: &Option<Stamped>, b: &Option<Stamped>) -> Option<Stamped> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if wins(y, x, |s| s.updated_at) { y } else { x }.clone()),
        (Some(x), None) | (None, Some(x)) => Some(x.clone()),
        (None, None) => None,
    }
}

/// Unione per record: ultimo scrittore vince, le eliminazioni sono tombstone.
pub fn merge(local: &Bundle, remote: &Bundle) -> Bundle {
    let mut bookmarks: BTreeMap<String, Bookmark> = BTreeMap::new();
    for b in local.bookmarks.iter().chain(&remote.bookmarks) {
        newer(&mut bookmarks, &b.uuid, b, |x| x.updated_at);
    }

    let mut history: BTreeMap<String, Visit> = BTreeMap::new();
    for v in local.history.iter().chain(&remote.history) {
        history
            .entry(v.url.clone())
            .and_modify(|cur| {
                if v.last_visit > cur.last_visit {
                    cur.title.clone_from(&v.title);
                }
                cur.visits = cur.visits.max(v.visits);
                cur.last_visit = cur.last_visit.max(v.last_visit);
            })
            .or_insert_with(|| v.clone());
    }

    let mut permissions: BTreeMap<String, Permission> = BTreeMap::new();
    for p in local.permissions.iter().chain(&remote.permissions) {
        newer(
            &mut permissions,
            &format!("{}|{}", p.origin, p.kind),
            p,
            |x| x.updated_at,
        );
    }

    let mut devices = local.devices.clone();
    for (id, d) in &remote.devices {
        newer(&mut devices, id, d, |x| x.updated_at);
    }

    let mut userscripts = local.userscripts.clone();
    for (name, s) in &remote.userscripts {
        newer(&mut userscripts, name, s, |x| x.updated_at);
    }

    let vault = match (&local.vault, &remote.vault) {
        (None, None) => None,
        (Some(v), None) | (None, Some(v)) => Some(v.clone()),
        (Some(l), Some(r)) => {
            let mut m: BTreeMap<String, Entry> = BTreeMap::new();
            for e in l.iter().chain(r) {
                newer(&mut m, &e.id, e, |x| x.updated_at);
            }
            Some(m.into_values().collect())
        }
    };

    let mut records = local.records.clone();
    for (k, r) in &remote.records {
        newer(&mut records, k, r, |x| x.updated_at);
    }
    let mut wipes: Vec<Wipe> = local.wipes.iter().chain(&remote.wipes).cloned().collect();
    wipes.sort();
    wipes.dedup();

    Bundle {
        bookmarks: bookmarks.into_values().collect(),
        history: history
            .into_values()
            .filter(|v| !wipes.iter().any(|w| w.covers(v)))
            .collect(),
        permissions: permissions.into_values().collect(),
        devices,
        settings: merge_stamped(&local.settings, &remote.settings),
        theme: merge_stamped(&local.theme, &remote.theme),
        google_client: merge_stamped(&local.google_client, &remote.google_client),
        userscripts,
        vault,
        records,
        wipes,
    }
}

/// Chiave derivata dalla password principale e intestazione condivisa tra i PC.
pub struct SyncKey {
    pub header: Header,
    pub key: container::KeyBytes,
}

impl SyncKey {
    pub fn new(master: &str, params: KdfParams) -> Result<Self> {
        let header = Header::new(params).map_err(|e| SyncError::Crypto(e.to_string()))?;
        let key = container::derive_key(master.as_bytes(), &header.salt, params)
            .map_err(|e| SyncError::Crypto(e.to_string()))?;
        Ok(Self { header, key })
    }

    /// Ricava la chiave dall'intestazione di un bundle esistente (stesso sale degli altri PC).
    pub fn from_remote(master: &str, blob: &[u8]) -> Result<Self> {
        let (header, _) = Header::decode(blob).map_err(|e| SyncError::Invalid(e.to_string()))?;
        // Un bundle remoto con parametri KDF deboli (manomesso da chi scrive sul Drive)
        // renderebbe economico il brute force dei bundle futuri; con parametri enormi bloccherebbe il PC.
        if !acceptable(header.params) {
            return Err(SyncError::Invalid(format!(
                "parametri di cifratura non ammessi nel pacchetto condiviso ({} KiB, t={})",
                header.params.m_kib, header.params.t
            )));
        }
        let key = container::derive_key(master.as_bytes(), &header.salt, header.params)
            .map_err(|e| SyncError::Crypto(e.to_string()))?;
        Ok(Self { header, key })
    }
}

/// Parametri tra il profilo Eco (64 MiB, 3 iterazioni), il minimo usato dall'app, e il doppio del
/// piu' alto: un pacchetto manomesso non deve ne' indebolire la chiave ne' bloccare il PC.
pub fn acceptable(p: KdfParams) -> bool {
    let eco = KdfParams::for_profile("eco");
    let top = KdfParams::for_profile("workstation");
    (eco.m_kib..=top.m_kib * 2).contains(&p.m_kib)
        && (eco.t..=top.t * 2).contains(&p.t)
        && (1..=top.p * 2).contains(&p.p)
}

pub fn seal(bundle: &Bundle, key: &SyncKey) -> Result<Vec<u8>> {
    let json = serde_json::to_vec(bundle).map_err(|e| SyncError::Invalid(e.to_string()))?;
    container::seal_with_key(&key.key, &key.header, &json)
        .map_err(|e| SyncError::Crypto(e.to_string()))
}

pub fn open(blob: &[u8], key: &SyncKey) -> Result<Bundle> {
    let (_, pt) = container::open_with_key(&key.key, blob).map_err(|_| SyncError::Undecryptable)?;
    serde_json::from_slice(&pt).map_err(|e| SyncError::Invalid(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bm(id: &str, title: &str, at: i64, deleted: bool) -> Bookmark {
        Bookmark {
            uuid: id.into(),
            parent: None,
            title: title.into(),
            url: Some(format!("https://{id}.example")),
            position: 0,
            updated_at: at,
            deleted,
        }
    }

    fn bundle(bookmarks: Vec<Bookmark>) -> Bundle {
        Bundle {
            bookmarks,
            ..Bundle::default()
        }
    }

    #[test]
    fn last_writer_wins_per_record() {
        let a = bundle(vec![
            bm("x", "A-vecchio", 1, false),
            bm("y", "solo-a", 5, false),
        ]);
        let b = bundle(vec![
            bm("x", "B-nuovo", 2, false),
            bm("z", "solo-b", 3, false),
        ]);
        let m = merge(&a, &b);
        let get = |id: &str| {
            m.bookmarks
                .iter()
                .find(|x| x.uuid == id)
                .map(|x| x.title.clone())
        };
        assert_eq!(get("x").as_deref(), Some("B-nuovo"));
        assert_eq!(get("y").as_deref(), Some("solo-a"));
        assert_eq!(get("z").as_deref(), Some("solo-b"));
        assert_eq!(merge(&b, &a), m, "il merge e commutativo");
    }

    #[test]
    fn tombstone_beats_older_edit_but_not_newer_one() {
        let a = bundle(vec![bm("x", "t", 5, true)]);
        let old_edit = bundle(vec![bm("x", "modificato", 3, false)]);
        assert!(merge(&a, &old_edit).bookmarks[0].deleted);
        let new_edit = bundle(vec![bm("x", "ricreato", 9, false)]);
        assert!(!merge(&a, &new_edit).bookmarks[0].deleted);
    }

    #[test]
    fn two_simulated_devices_converge() {
        let mut pc1 = bundle(vec![bm("a", "1", 1, false)]);
        let mut pc2 = bundle(vec![bm("a", "1", 1, false)]);
        pc1.bookmarks.push(bm("b", "dal-pc1", 2, false));
        pc2.bookmarks[0] = bm("a", "1", 3, true);
        pc2.devices.insert(
            "pc2".into(),
            DeviceTabs {
                name: "PC2".into(),
                updated_at: 4,
                tabs: vec![("t".into(), "https://t".into())],
            },
        );
        let s1 = merge(&pc1, &pc2);
        let s2 = merge(&pc2, &pc1);
        assert_eq!(s1, s2);
        assert!(s1.bookmarks.iter().find(|b| b.uuid == "a").unwrap().deleted);
        assert!(s1.devices.contains_key("pc2"));
    }

    #[test]
    fn history_keeps_max_counts_and_latest_title() {
        let v = |t: &str, n, at| Visit {
            url: "https://u".into(),
            title: t.into(),
            visits: n,
            last_visit: at,
        };
        let a = Bundle {
            history: vec![v("vecchio", 5, 10)],
            ..Bundle::default()
        };
        let b = Bundle {
            history: vec![v("nuovo", 3, 20)],
            ..Bundle::default()
        };
        let m = merge(&a, &b);
        assert_eq!(m.history.len(), 1);
        assert_eq!(m.history[0].title, "nuovo");
        assert_eq!(m.history[0].visits, 5);
        assert_eq!(m.history[0].last_visit, 20);
    }

    #[test]
    fn settings_newest_wins_and_locked_vault_keeps_remote() {
        let st = |t, v: &str| {
            Some(Stamped {
                updated_at: t,
                value: v.into(),
            })
        };
        let a = Bundle {
            settings: st(1, "a"),
            vault: None,
            ..Bundle::default()
        };
        let b = Bundle {
            settings: st(2, "b"),
            vault: Some(vec![]),
            ..Bundle::default()
        };
        let m = merge(&a, &b);
        assert_eq!(m.settings.unwrap().value, "b");
        assert_eq!(m.vault, Some(vec![]));
    }

    #[test]
    fn deleted_history_does_not_come_back() {
        let v = |url: &str, at| Visit {
            url: url.into(),
            title: String::new(),
            visits: 1,
            last_visit: at,
        };
        let remote = Bundle {
            history: vec![v("https://a", 10), v("https://b", 20), v("https://c", 40)],
            ..Bundle::default()
        };
        let one = Bundle {
            wipes: vec![Wipe {
                from: 0,
                to: 30,
                url: Some(records::fingerprint("https://a")),
            }],
            ..Bundle::default()
        };
        let urls = |b: &Bundle| b.history.iter().map(|h| h.url.clone()).collect::<Vec<_>>();
        assert_eq!(urls(&merge(&one, &remote)), ["https://b", "https://c"]);
        let all = Bundle {
            wipes: vec![Wipe {
                from: 0,
                to: 30,
                url: None,
            }],
            ..Bundle::default()
        };
        // le visite successive alla cancellazione restano
        let m = merge(&all, &remote);
        assert_eq!(urls(&m), ["https://c"]);
        assert_eq!(merge(&m, &remote), m);
        assert_eq!(merge(&remote, &all), m);
    }

    #[test]
    fn equal_dates_give_the_same_winner_everywhere() {
        let r = |v: &str| Bundle {
            records: [(
                "set:x".to_string(),
                Record {
                    updated_at: 5,
                    value: Some(v.into()),
                },
            )]
            .into(),
            bookmarks: vec![bm("x", v, 5, false)],
            ..Bundle::default()
        };
        assert_eq!(merge(&r("a"), &r("b")), merge(&r("b"), &r("a")));
    }

    #[test]
    fn bundles_of_the_previous_version_still_open() {
        let old = r#"{"bookmarks":[],"history":[],"permissions":[],"devices":{},"settings":null,
            "theme":null,"google_client":null,"userscripts":{},"vault":null}"#;
        let b: Bundle = serde_json::from_str(old).unwrap();
        assert_eq!(b, Bundle::default());
    }

    #[test]
    fn the_bundle_holds_only_the_declared_kinds_of_data() {
        let v = serde_json::to_value(Bundle::default()).unwrap();
        let mut keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "bookmarks",
                "devices",
                "google_client",
                "history",
                "permissions",
                "records",
                "settings",
                "theme",
                "userscripts",
                "vault",
                "wipes"
            ]
        );
    }

    #[test]
    fn bundle_roundtrip_and_failure_modes() {
        let b = bundle(vec![bm("x", "t", 1, false)]);
        // bundle remoto con parametri KDF deboli (manomesso): rifiutato prima di derivare
        let weak = SyncKey::new("master", KdfParams::for_tests()).unwrap();
        let weak_blob = seal(&b, &weak).unwrap();
        assert!(matches!(
            SyncKey::from_remote("master", &weak_blob),
            Err(SyncError::Invalid(_))
        ));
        assert!(acceptable(KdfParams::for_profile("workstation")));
        for (m_kib, t, p) in [
            (2 * 1024 * 1024, 3, 1),
            (64 * 1024, 64, 1),
            (64 * 1024, 3, 16),
        ] {
            assert!(!acceptable(KdfParams { m_kib, t, p }));
        }
        let key = SyncKey::new("master", KdfParams::for_profile("eco")).unwrap();
        let blob = seal(&b, &key).unwrap();
        assert_eq!(open(&blob, &key).unwrap(), b);
        let k2 = SyncKey::from_remote("master", &blob).unwrap();
        assert_eq!(open(&blob, &k2).unwrap(), b);
        let wrong = SyncKey::from_remote("altra", &blob).unwrap();
        assert!(matches!(open(&blob, &wrong), Err(SyncError::Undecryptable)));
        let mut bad = blob.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        assert!(matches!(open(&bad, &key), Err(SyncError::Undecryptable)));
        assert!(SyncKey::from_remote("master", b"spazzatura").is_err());
    }
}
