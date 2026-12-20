//! Bundle di sincronizzazione tra PC: struttura, merge per record e cifratura.
#![forbid(unsafe_code)]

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

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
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
}

fn newer<T: Clone>(
    map: &mut BTreeMap<String, T>,
    key: &str,
    incoming: &T,
    stamp: impl Fn(&T) -> i64,
) {
    match map.get(key) {
        Some(cur) if stamp(cur) >= stamp(incoming) => {}
        _ => {
            map.insert(key.to_string(), incoming.clone());
        }
    }
}

fn merge_stamped(a: &Option<Stamped>, b: &Option<Stamped>) -> Option<Stamped> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if y.updated_at > x.updated_at { y } else { x }.clone()),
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

    Bundle {
        bookmarks: bookmarks.into_values().collect(),
        history: history.into_values().collect(),
        permissions: permissions.into_values().collect(),
        devices,
        settings: merge_stamped(&local.settings, &remote.settings),
        theme: merge_stamped(&local.theme, &remote.theme),
        google_client: merge_stamped(&local.google_client, &remote.google_client),
        userscripts,
        vault,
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
        // renderebbe economico il brute force dei bundle futuri: sotto il profilo Eco si rifiuta.
        if !strong_enough(header.params) {
            return Err(SyncError::Invalid(format!(
                "parametri di cifratura troppo deboli nel bundle remoto ({} KiB, t={})",
                header.params.m_kib, header.params.t
            )));
        }
        let key = container::derive_key(master.as_bytes(), &header.salt, header.params)
            .map_err(|e| SyncError::Crypto(e.to_string()))?;
        Ok(Self { header, key })
    }
}

/// Parametri almeno pari al profilo Eco (64 MiB, 3 iterazioni), il minimo usato dall'app.
pub fn strong_enough(p: KdfParams) -> bool {
    let eco = KdfParams::for_profile("eco");
    p.m_kib >= eco.m_kib && p.t >= eco.t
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
    fn bundle_roundtrip_and_failure_modes() {
        let b = bundle(vec![bm("x", "t", 1, false)]);
        // bundle remoto con parametri KDF deboli (manomesso): rifiutato prima di derivare
        let weak = SyncKey::new("master", KdfParams::for_tests()).unwrap();
        let weak_blob = seal(&b, &weak).unwrap();
        assert!(matches!(
            SyncKey::from_remote("master", &weak_blob),
            Err(SyncError::Invalid(_))
        ));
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
