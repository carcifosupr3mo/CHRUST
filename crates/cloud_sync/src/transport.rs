//! Dove sta il pacchetto cifrato, e come due PC se lo scambiano senza perdere nulla.
//!
//! Il pacchetto e' un file solo. Prima di sostituirlo se ne scrive una copia completa con un
//! nome nuovo (le "versioni precedenti"): se la scrittura si interrompe a meta' o il file si
//! rovina, i dati si riprendono da li'.

use crate::records::NEWCOMER;
use crate::{Bundle, SyncError, SyncKey, merge, open, seal};
use vault::container::{Header, KdfParams};

pub const MAIN: &str = "chrust-sync.bin";
const DAMAGED: &str = "chrust-sync-guasto.bin";
/// Un pacchetto piu' grande non e' nostro.
pub const MAX_SIZE: u64 = 64 * 1024 * 1024;
const DAY: i64 = 86_400_000;
const ATTEMPTS: u32 = 5;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum TransportError {
    #[error("un altro PC sta scrivendo, riprovo piu' tardi")]
    Conflict,
    /// Rifiutato da chi conserva il pacchetto: serve un intervento.
    #[error("{0}")]
    Refused(String),
    /// Non raggiungibile adesso: si riprova.
    #[error("{0}")]
    Unreachable(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, TransportError>;

#[derive(Debug, Clone, PartialEq)]
pub struct Blob {
    pub data: Vec<u8>,
    /// Identifica questa versione del file (ETag o impronta).
    pub tag: String,
}

/// Condizione per scrivere.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Expect<'a> {
    Any,
    Absent,
    Tag(&'a str),
}

/// Un posto dove tenere file, con scrittura condizionata.
pub trait Transport {
    fn read(&mut self, name: &str) -> Result<Option<Blob>>;
    /// `Conflict` se il file non e' piu' quello atteso.
    fn write(&mut self, name: &str, data: &[u8], expect: Expect<'_>) -> Result<()>;
    fn list(&mut self) -> Result<Vec<String>>;
    fn delete(&mut self, name: &str) -> Result<()>;
}

/// Impronta del contenuto, per i posti che non hanno un ETag affidabile.
pub fn content_tag(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let hex: String = Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("sha:{hex}")
}

/// Solo i nomi che Chrust usa: un server ostile non puo' farne leggere o cancellare altri.
pub fn known_name(name: &str) -> bool {
    name == MAIN || name == DAMAGED || version_ms(name).is_some()
}

pub fn version_name(ms: i64) -> String {
    format!("chrust-sync-{ms}.bin")
}

pub fn version_ms(name: &str) -> Option<i64> {
    let n = name.strip_prefix("chrust-sync-")?.strip_suffix(".bin")?;
    (n.len() <= 16 && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .then(|| n.parse().ok())
        .flatten()
}

/// Versioni presenti, dalla piu' recente.
pub fn versions(t: &mut dyn Transport) -> Result<Vec<i64>> {
    let mut v: Vec<i64> = t.list()?.iter().filter_map(|n| version_ms(n)).collect();
    v.sort_unstable_by(|a, b| b.cmp(a));
    v.dedup();
    Ok(v)
}

/// Versioni da eliminare: restano le ultime 8 e l'ultima di ogni giorno per 30 giorni.
pub fn expired(versions: &[i64], now: i64) -> Vec<i64> {
    let mut sorted = versions.to_vec();
    sorted.sort_unstable_by(|a, b| b.cmp(a));
    let mut days = std::collections::HashSet::new();
    sorted
        .iter()
        .enumerate()
        .filter(|(i, ms)| {
            let last_of_day = days.insert(**ms / DAY);
            *i >= 8 && !(last_of_day && now - **ms < 30 * DAY)
        })
        .map(|(_, ms)| *ms)
        .collect()
}

enum Found {
    Good(Box<Bundle>),
    /// Rovinato o troncato, ma scritto con la nostra chiave (o illeggibile del tutto).
    Damaged,
    /// Scritto con un'altra password.
    OtherKey,
}

fn look(data: &[u8], key: &SyncKey) -> Found {
    if let Ok(b) = open(data, key) {
        return Found::Good(Box::new(b));
    }
    match Header::decode(data) {
        Ok((h, _)) if h.salt != key.header.salt => Found::OtherKey,
        _ => Found::Damaged,
    }
}

/// La versione piu' recente che si apre con la nostra chiave.
fn newest_good(t: &mut dyn Transport, key: &SyncKey) -> Result<Option<Bundle>> {
    for ms in versions(t)?.into_iter().take(12) {
        if let Some(blob) = t.read(&version_name(ms))?
            && let Ok(b) = open(&blob.data, key)
        {
            return Ok(Some(b));
        }
    }
    Ok(None)
}

/// Prima attivazione su questo PC: la chiave del pacchetto esistente, o una nuova.
pub fn join(
    t: &mut dyn Transport,
    master: &str,
    params: KdfParams,
) -> std::result::Result<SyncKey, SyncError> {
    let mut candidates = Vec::new();
    if let Some(b) = t.read(MAIN)? {
        candidates.push(b.data);
    }
    let found = !candidates.is_empty();
    for ms in versions(t)?.into_iter().take(3) {
        if let Some(b) = t.read(&version_name(ms))? {
            candidates.push(b.data);
        }
    }
    let mut last = None;
    for data in &candidates {
        match SyncKey::from_remote(master, data) {
            Ok(k) if open(data, &k).is_ok() => return Ok(k),
            Ok(_) => last = Some(SyncError::Undecryptable),
            Err(e) => last = Some(last.unwrap_or(e)),
        }
    }
    match last {
        // esiste gia' un pacchetto e non si apre: mai ricominciare da capo di nascosto
        Some(e) if found => Err(e),
        _ => SyncKey::new(master, params),
    }
}

#[derive(Debug)]
pub struct Outcome {
    pub merged: Bundle,
    pub wrote: bool,
    /// Il pacchetto era rovinato ed e' stato ricostruito.
    pub repaired: bool,
}

/// Cio' che merita una versione: senza cronologia e schede aperte, che cambiano di continuo.
pub fn lasting(b: &Bundle) -> Bundle {
    Bundle {
        history: Vec::new(),
        devices: Default::default(),
        ..b.clone()
    }
}

/// Legge, unisce, riscrive. Se nel frattempo un altro PC ha scritto, ricomincia da cio' che ha
/// scritto lui: l'unione e' commutativa, quindi nessuno perde le proprie modifiche.
pub fn exchange(
    t: &mut dyn Transport,
    key: &SyncKey,
    local: &Bundle,
    device: &str,
    now: i64,
) -> std::result::Result<Outcome, SyncError> {
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(150 << attempt));
        }
        let main = t.read(MAIN)?;
        let (remote, damaged) = match &main {
            None => (newest_good(t, key)?, false),
            Some(b) => match look(&b.data, key) {
                Found::Good(b) => (Some(*b), false),
                Found::OtherKey => return Err(SyncError::OtherPassword),
                Found::Damaged => (newest_good(t, key)?, true),
            },
        };
        let base = remote.unwrap_or_default();
        let mut merged = merge(local, &base);
        merged.settle(now);
        // le stesse schede di prima non sono una novita'
        if let (Some(m), Some(r)) = (merged.devices.get_mut(device), base.devices.get(device))
            && m.name == r.name
            && m.tabs == r.tabs
            && now - r.updated_at < DAY
        {
            m.updated_at = r.updated_at;
        }
        if main.is_some() && !damaged && merged == base {
            return Ok(Outcome {
                merged,
                wrote: false,
                repaired: false,
            });
        }
        let data = seal(&merged, key)?;
        let stamp = now + i64::from(attempt);
        let keep_version = main.is_none() || damaged || lasting(&merged) != lasting(&base);
        if keep_version {
            t.write(&version_name(stamp), &data, Expect::Any)?;
        }
        if damaged && let Some(b) = &main {
            let _ = t.write(DAMAGED, &b.data, Expect::Any);
        }
        let expect = main
            .as_ref()
            .map_or(Expect::Absent, |b| Expect::Tag(b.tag.as_str()));
        let written = match t.write(MAIN, &data, expect) {
            // rilettura: scopre i server che troncano o ignorano le scritture condizionate
            Ok(()) => t.read(MAIN)?.is_none_or(|b| b.data == data),
            Err(TransportError::Conflict) => false,
            Err(e) => return Err(e.into()),
        };
        if written {
            if keep_version && let Ok(all) = versions(t) {
                for ms in expired(&all, now) {
                    let _ = t.delete(&version_name(ms));
                }
            }
            return Ok(Outcome {
                merged,
                wrote: true,
                repaired: damaged,
            });
        }
    }
    Err(TransportError::Conflict.into())
}

impl Bundle {
    /// Dopo un'unione: le voci dei nuovi arrivati prendono la data di adesso, e le
    /// cancellazioni di cronologia ormai inutili spariscono.
    fn settle(&mut self, now: i64) {
        for r in self.records.values_mut() {
            if r.updated_at == NEWCOMER {
                r.updated_at = now;
            }
        }
        self.wipes.retain(|w| now - w.to < 120 * DAY);
    }

    /// Riporta i contenuti di `old` in `self`: cio' che e' diverso o cancellato torna com'era,
    /// con la data di adesso perche' valga su tutti i PC. Le aggiunte successive restano.
    pub fn bring_back(&mut self, old: &Bundle, now: i64) {
        for b in &old.bookmarks {
            let mut b = b.clone();
            match self.bookmarks.iter_mut().find(|x| x.uuid == b.uuid) {
                Some(c) => {
                    b.updated_at = c.updated_at;
                    if *c != b && !b.deleted {
                        b.updated_at = now.max(c.updated_at + 1);
                        *c = b;
                    }
                }
                None => self.bookmarks.push(b),
            }
        }
        // archivio password bloccato: non si tocca
        if let (Some(entries), Some(mine)) = (&old.vault, &mut self.vault) {
            for e in entries {
                let mut e = e.clone();
                match mine.iter_mut().find(|x| x.id == e.id) {
                    Some(c) => {
                        e.updated_at = c.updated_at;
                        if *c != e && !e.deleted {
                            e.updated_at = now.max(c.updated_at + 1);
                            *c = e;
                        }
                    }
                    None => mine.push(e),
                }
            }
        }
        for (k, r) in &old.records {
            let cur = self.records.get(k);
            if r.value.is_some() && cur.is_none_or(|c| c.value != r.value) {
                let updated_at = now.max(cur.map_or(0, |c| c.updated_at + 1));
                self.records.insert(
                    k.clone(),
                    crate::Record {
                        updated_at,
                        value: r.value.clone(),
                    },
                );
            }
        }
        for p in &old.permissions {
            if !self
                .permissions
                .iter()
                .any(|c| c.origin == p.origin && c.kind == p.kind)
            {
                self.permissions.push(p.clone());
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{Bookmark, Record};
    use std::collections::HashMap;
    use std::sync::LazyLock;

    /// Una chiave vera costa mezzo secondo: una per tutti i test.
    pub(crate) static KEY: LazyLock<SyncKey> =
        LazyLock::new(|| SyncKey::new("frase", KdfParams::for_profile("eco")).unwrap());

    #[derive(Default)]
    struct Memory {
        files: HashMap<String, Vec<u8>>,
        /// Un altro PC scrive subito prima della nostra prossima scrittura.
        intruder: Option<Vec<u8>>,
        truncate_next: bool,
        main_writes: usize,
    }

    impl Transport for Memory {
        fn read(&mut self, name: &str) -> Result<Option<Blob>> {
            Ok(self.files.get(name).map(|d| Blob {
                data: d.clone(),
                tag: content_tag(d),
            }))
        }
        fn write(&mut self, name: &str, data: &[u8], expect: Expect<'_>) -> Result<()> {
            if name == MAIN {
                self.main_writes += 1;
                if let Some(d) = self.intruder.take() {
                    self.files.insert(MAIN.into(), d);
                }
            }
            let cur = self.files.get(name).map(|d| content_tag(d));
            let ok = match expect {
                Expect::Any => true,
                Expect::Absent => cur.is_none(),
                Expect::Tag(t) => cur.as_deref() == Some(t),
            };
            if !ok {
                return Err(TransportError::Conflict);
            }
            let mut data = data.to_vec();
            if name == MAIN && std::mem::take(&mut self.truncate_next) {
                data.truncate(data.len() / 2);
            }
            self.files.insert(name.into(), data);
            Ok(())
        }
        fn list(&mut self) -> Result<Vec<String>> {
            Ok(self.files.keys().cloned().collect())
        }
        fn delete(&mut self, name: &str) -> Result<()> {
            self.files.remove(name);
            Ok(())
        }
    }

    pub(crate) fn with(id: &str, at: i64) -> Bundle {
        Bundle {
            bookmarks: vec![Bookmark {
                uuid: id.into(),
                parent: None,
                title: id.into(),
                url: Some(format!("https://{id}.example/")),
                position: 0,
                updated_at: at,
                deleted: false,
            }],
            records: [(
                format!("script:{id}.js"),
                Record {
                    updated_at: at,
                    value: Some(id.into()),
                },
            )]
            .into(),
            ..Bundle::default()
        }
    }

    pub(crate) fn ids(b: &Bundle) -> Vec<&str> {
        b.bookmarks.iter().map(|b| b.uuid.as_str()).collect()
    }

    #[test]
    fn two_pcs_converge_and_quiet_rounds_write_nothing() {
        let mut t = Memory::default();
        exchange(&mut t, &KEY, &with("uno", 1), "pc1", 1000).unwrap();
        let b = exchange(&mut t, &KEY, &with("due", 2), "pc2", 2000).unwrap();
        assert_eq!(ids(&b.merged), ["due", "uno"]);
        let a = exchange(&mut t, &KEY, &with("uno", 1), "pc1", 3000).unwrap();
        assert_eq!(a.merged, b.merged);
        assert!(!a.wrote);
        assert_eq!(t.main_writes, 2);
    }

    #[test]
    fn a_write_in_between_is_merged_not_lost() {
        let mut t = Memory::default();
        exchange(&mut t, &KEY, &with("uno", 1), "pc1", 1000).unwrap();
        let other = merge(&with("uno", 1), &with("tre", 3));
        t.intruder = Some(seal(&other, &KEY).unwrap());
        let r = exchange(&mut t, &KEY, &with("due", 2), "pc2", 2000).unwrap();
        assert_eq!(ids(&r.merged), ["due", "tre", "uno"]);
        let main = open(&t.files[MAIN], &KEY).unwrap();
        assert_eq!(ids(&main), ["due", "tre", "uno"]);
    }

    #[test]
    fn damage_is_repaired_from_the_last_good_version() {
        let mut t = Memory::default();
        exchange(&mut t, &KEY, &with("uno", 1), "pc1", 1000).unwrap();
        exchange(&mut t, &KEY, &with("due", 2), "pc2", 2000).unwrap();
        let damages: [fn(&mut Vec<u8>); 4] = [
            |d| d.truncate(40),
            |d| {
                let n = d.len() - 3;
                d[n] ^= 0xFF;
            },
            |d| *d = b"<html>errore</html>".to_vec(),
            Vec::clear,
        ];
        for (i, damage) in damages.iter().enumerate() {
            damage(t.files.get_mut(MAIN).unwrap());
            // un PC che non ha nulla di suo ritrova tutto
            let now = 5000 + i as i64 * 100;
            let r = exchange(&mut t, &KEY, &Bundle::default(), "pc3", now).unwrap();
            assert!(r.repaired, "guasto {i}");
            assert_eq!(ids(&r.merged), ["due", "uno"]);
            assert!(open(&t.files[MAIN], &KEY).is_ok());
        }
        // file sparito del tutto
        t.files.remove(MAIN);
        let r = exchange(&mut t, &KEY, &Bundle::default(), "pc3", 6000).unwrap();
        assert_eq!(ids(&r.merged), ["due", "uno"]);
    }

    #[test]
    fn a_truncated_upload_is_noticed_and_redone() {
        let mut t = Memory {
            truncate_next: true,
            ..Memory::default()
        };
        let r = exchange(&mut t, &KEY, &with("uno", 1), "pc1", 1000).unwrap();
        assert!(r.wrote);
        assert_eq!(ids(&open(&t.files[MAIN], &KEY).unwrap()), ["uno"]);
    }

    #[test]
    fn another_password_stops_without_touching_anything() {
        let mut t = Memory::default();
        let eco = KdfParams::for_profile("eco");
        let other = SyncKey::new("altra", eco).unwrap();
        exchange(&mut t, &other, &with("uno", 1), "pc1", 1000).unwrap();
        let before = t.files.clone();
        assert!(matches!(
            exchange(&mut t, &KEY, &with("due", 2), "pc2", 2000),
            Err(SyncError::OtherPassword)
        ));
        assert!(join(&mut t, "sbagliata", eco).is_err());
        assert_eq!(t.files, before);
        let k = join(&mut t, "altra", eco).unwrap();
        assert_eq!(k.header, other.header);
    }

    #[test]
    fn joining_with_a_damaged_file_uses_a_version_or_stops() {
        let mut t = Memory::default();
        let eco = KdfParams::for_profile("eco");
        exchange(&mut t, &KEY, &with("uno", 1), "pc1", 1000).unwrap();
        t.files.insert(MAIN.into(), b"rotto".to_vec());
        let k = join(&mut t, "frase", eco).unwrap();
        assert_eq!(k.header, KEY.header);
        t.files.retain(|n, _| n == MAIN);
        assert!(join(&mut t, "frase", eco).is_err());
    }

    #[test]
    fn versions_are_thinned_out() {
        let now = 100 * DAY + DAY / 2;
        // 20 di oggi, una al giorno per 60 giorni
        let mut v: Vec<i64> = (0..20).map(|i| now - i * 1000).collect();
        v.extend((1..60).map(|d| now - d * DAY));
        let gone = expired(&v, now);
        let left: Vec<i64> = v.iter().copied().filter(|x| !gone.contains(x)).collect();
        assert!(left.contains(&now) && left.contains(&(now - 29 * DAY)));
        assert!(!left.contains(&(now - 31 * DAY)));
        assert!(left.len() <= 8 + 30, "{}", left.len());
        assert!(expired(&v[..8], now).is_empty());
    }

    #[test]
    fn names_are_a_closed_set() {
        assert_eq!(version_ms(&version_name(1234)), Some(1234));
        for bad in [
            "../chrust-sync-1.bin",
            "chrust-sync-.bin",
            "chrust-sync--1.bin",
            "chrust-sync-1.bin.exe",
            "altro.bin",
        ] {
            assert!(!known_name(bad), "{bad}");
        }
        assert!(known_name(MAIN));
    }

    #[test]
    fn restoring_a_version_revives_what_was_lost_and_keeps_later_work() {
        let old = with("uno", 1);
        let mut now = merge(&old, &with("due", 5));
        let gone = now.bookmarks.iter_mut().find(|b| b.uuid == "uno").unwrap();
        gone.deleted = true;
        gone.updated_at = 9;
        now.records.insert(
            "script:uno.js".into(),
            Record {
                updated_at: 9,
                value: None,
            },
        );
        let other_pc = now.clone();
        now.bring_back(&old, 100);
        let m = merge(&now, &other_pc);
        let uno = m.bookmarks.iter().find(|b| b.uuid == "uno").unwrap();
        assert!(!uno.deleted && uno.updated_at == 100);
        assert_eq!(m.records["script:uno.js"].value.as_deref(), Some("uno"));
        assert!(m.bookmarks.iter().any(|b| b.uuid == "due" && !b.deleted));
    }
}
