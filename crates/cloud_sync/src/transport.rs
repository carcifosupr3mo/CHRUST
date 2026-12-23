//! Dove sta il pacchetto cifrato, e come due PC se lo scambiano senza perdere nulla.
//!
//! Il pacchetto e' un file solo. Prima di sostituirlo se ne scrive una copia completa con un
//! nome nuovo (le "versioni precedenti"): se la scrittura si interrompe a meta' o il file si
//! rovina, i dati si riprendono da li'.

use crate::records::{NEWCOMER, Shadow};
use crate::{Bundle, SyncError, SyncKey, merge, open, seal};
use vault::container::{Header, KdfParams};

pub const MAIN: &str = "chrust-sync.bin";
const DAMAGED: &str = "chrust-sync-guasto.bin";
const DAY: i64 = 86_400_000;
/// Giorni di cronologia che viaggiano.
pub const HISTORY_DAYS: i64 = 90;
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
    /// Impronta del contenuto: identifica questa versione del file.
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
    /// Altri file con lo stesso nome (Drive li permette, se due PC lo creano insieme):
    /// (id, contenuto).
    fn twins(&mut self, _name: &str) -> Result<Vec<(String, Vec<u8>)>> {
        Ok(Vec::new())
    }
    fn delete_twin(&mut self, _name: &str, _id: &str) -> Result<()> {
        Ok(())
    }
}

/// Impronta del contenuto: Drive non offre scritture condizionate, si confronta questa.
pub fn content_tag(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let hex: String = Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("sha:{hex}")
}

/// Solo i nomi che Chrust usa: un elenco manomesso non puo' farne leggere o cancellare altri.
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
    // quelle illeggibili non contano: non devono nasconderne una buona piu' vecchia
    for ms in versions(t)? {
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

/// Cio' che merita una versione: senza cronologia e schede aperte, che cambiano di continuo e
/// che, una volta cancellate, non devono restare nelle copie.
pub fn lasting(b: &Bundle) -> Bundle {
    Bundle {
        history: Vec::new(),
        devices: Default::default(),
        ..b.clone()
    }
}

/// Applicare `merged` cambierebbe qualcosa di duraturo su questo PC? Conta il contenuto: non
/// l'ordine, le date, ne' i campi che solo la 1.5.0 riempiva.
///
/// `shadow`: le voci ferme dall'ultimo allineamento non sono una novita', anche se qui sono
/// scritte in modo diverso o non si possono applicare.
pub fn worth_a_copy(before: &Bundle, merged: &Bundle, shadow: &Shadow) -> bool {
    let content = |b: &Bundle| Bundle {
        settings: None,
        theme: None,
        google_client: None,
        userscripts: Default::default(),
        wipes: Vec::new(),
        ..lasting(&merge(b, &Bundle::default()))
    };
    let (mut now, mut after) = (content(before), content(merged));
    if now.vault.is_none() {
        // archivio bloccato: qui non si tocca
        after.vault = None;
    }
    after.records.retain(|k, r| {
        let here = now.records.get(k).and_then(|h| h.value.as_deref());
        here != r.value.as_deref() && !shadow.settled(k, r, here)
    });
    if !after.records.is_empty() {
        return true;
    }
    now.records.clear();
    now != after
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
    // cresce a ogni tentativo: cio' che si e' gia' letto non va perso se il file si rovina
    let mut local = local.clone();
    local.sanitize(now);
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
        // `stored` e' cio' che c'e' nel file, `base` cio' a cui ci si unisce
        let stored = remote.unwrap_or_default();
        let mut base = stored.clone();
        let mut joined = Vec::new();
        if main.is_some() {
            for (id, data) in t.twins(MAIN)? {
                if let Found::Good(b) = look(&data, key) {
                    base = merge(&base, &b);
                    joined.push(id);
                }
            }
        }
        if main.is_some() && !damaged && stored.records.is_empty() {
            // riscritto da un PC con la 1.5.0, che non conosce le voci e le perde: si riprendono
            // dall'ultima versione, altrimenti varrebbero quelle di un nuovo arrivato
            if let Some(v) = newest_good(t, key)? {
                let kept = Bundle {
                    records: v.records,
                    wipes: v.wipes,
                    ..Bundle::default()
                };
                base = merge(&base, &kept);
            }
        }
        // nulla di cio' che arriva da fuori entra nell'unione senza controllo
        base.sanitize(now);
        local = merge(&local, &base);
        let mut merged = local.clone();
        merged.settle(now);
        // le stesse schede di prima non sono una novita'
        if let (Some(m), Some(r)) = (merged.devices.get_mut(device), base.devices.get(device))
            && m.name == r.name
            && m.tabs == r.tabs
            && now - r.updated_at < DAY
        {
            m.updated_at = r.updated_at;
        }
        if main.is_some() && !damaged && joined.is_empty() && merged == stored {
            return Ok(Outcome {
                merged,
                wrote: false,
                repaired: false,
            });
        }
        let data = seal(&merged, key)?;
        let stamp = now + i64::from(attempt);
        let keep_version = main.is_none() || damaged || lasting(&merged) != lasting(&stored);
        if keep_version {
            let version = seal(&lasting(&merged), key)?;
            t.write(&version_name(stamp), &version, Expect::Any)?;
        }
        if damaged && let Some(b) = &main {
            let _ = t.write(DAMAGED, &b.data, Expect::Any);
        }
        let expect = main
            .as_ref()
            .map_or(Expect::Absent, |b| Expect::Tag(b.tag.as_str()));
        let written = match t.write(MAIN, &data, expect) {
            // rilettura: scopre una scrittura troncata o un altro PC passato nel frattempo
            Ok(()) => t.read(MAIN)?.is_none_or(|b| b.data == data),
            Err(TransportError::Conflict) => false,
            Err(e) => return Err(e.into()),
        };
        if written {
            for id in &joined {
                let _ = t.delete_twin(MAIN, id);
            }
            if let Ok(all) = versions(t) {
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
        // meno della vita di una cancellazione: un file vecchio rimesso al suo posto non
        // riporta visite che una cancellazione ormai scaduta copriva
        self.history
            .retain(|v| now.saturating_sub(v.last_visit) < HISTORY_DAYS * DAY);
    }

    /// Riporta i contenuti di `old` in `self`: cio' che e' diverso o cancellato torna com'era,
    /// con la data di adesso perche' valga su tutti i PC. Le aggiunte successive restano.
    pub fn bring_back(&mut self, old: &Bundle, now: i64) {
        let mut old = old.clone();
        old.sanitize(now);
        let old = &old;
        for b in &old.bookmarks {
            let mut b = b.clone();
            match self.bookmarks.iter_mut().find(|x| x.uuid == b.uuid) {
                Some(c) => {
                    b.updated_at = c.updated_at;
                    if *c != b && !b.deleted {
                        b.updated_at = now.max(c.updated_at.saturating_add(1));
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
                            e.updated_at = now.max(c.updated_at.saturating_add(1));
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
                let updated_at = now.max(cur.map_or(0, |c| c.updated_at.saturating_add(1)));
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
    use std::collections::{BTreeMap, HashMap};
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
        twins: Vec<(String, Vec<u8>)>,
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
        fn twins(&mut self, name: &str) -> Result<Vec<(String, Vec<u8>)>> {
            assert_eq!(name, MAIN);
            Ok(self.twins.clone())
        }
        fn delete_twin(&mut self, _name: &str, id: &str) -> Result<()> {
            self.twins.retain(|x| x.0 != id);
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
    fn what_was_read_before_a_truncated_upload_is_kept() {
        let mut t = Memory::default();
        let mut theirs = with("uno", 1);
        theirs.history.push(crate::Visit {
            url: "https://visto.example/".into(),
            title: String::new(),
            visits: 1,
            last_visit: 5,
        });
        exchange(&mut t, &KEY, &theirs, "pc1", 1000).unwrap();
        t.truncate_next = true;
        // le versioni non hanno la cronologia: era solo nel file che si e' troncato
        let r = exchange(&mut t, &KEY, &with("due", 2), "pc2", 2000).unwrap();
        assert_eq!(r.merged.history.len(), 1);
        assert_eq!(open(&t.files[MAIN], &KEY).unwrap().history.len(), 1);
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

    /// Chi scrive nel pacchetto date nel futuro non blocca per sempre gli altri PC.
    #[test]
    fn dates_in_the_future_do_not_win_forever() {
        let now = 400 * DAY;
        let mut t = Memory::default();
        let mut evil = setting("ostile", i64::MAX);
        evil.bookmarks = with("b", i64::MAX).bookmarks;
        evil.bookmarks.push(Bookmark {
            uuid: "js".into(),
            url: Some("javascript:alert(1)//https://".into()),
            ..evil.bookmarks[0].clone()
        });
        evil.history = vec![
            visit("https://futuro.test/", i64::MAX, 1),
            visit("https://gonfiata.test/", now, i64::MAX),
            visit("file://server/condivisa/x.html", now, 1),
            visit("https://vecchia.test/", now - 200 * DAY, 1),
        ];
        t.files.insert(MAIN.into(), seal(&evil, &KEY).unwrap());

        let mine = Bundle {
            history: vec![visit("https://mia.test/", now, 3)],
            ..Bundle::default()
        };
        let got = exchange(&mut t, &KEY, &mine, "a", now).unwrap().merged;
        let cap = now + DAY;
        assert_eq!(got.records["set:x"].updated_at, cap);
        assert!(got.bookmarks.iter().all(|b| b.updated_at <= cap));
        assert!(got.bookmarks.iter().all(|b| b.uuid != "js"));
        let urls: Vec<&str> = got.history.iter().map(|v| v.url.as_str()).collect();
        assert_eq!(urls, ["https://gonfiata.test/", "https://mia.test/"]);
        assert!(got.history.iter().all(|v| v.visits <= 100_000));

        // la modifica fatta qui dopo vince
        let shadow = Shadow::aligned(
            &got.records,
            &BTreeMap::from([("set:x".into(), "ostile".into())]),
        );
        let later = now + 2 * DAY;
        let edited = shadow.stamp(&BTreeMap::from([("set:x".into(), "mia".into())]), later);
        assert_eq!(edited["set:x"].updated_at, later);
        let mine = Bundle {
            records: edited,
            ..Bundle::default()
        };
        let got = exchange(&mut t, &KEY, &mine, "a", later).unwrap().merged;
        assert_eq!(got.records["set:x"].value.as_deref(), Some("mia"));
    }

    /// Una cancellazione "fino alla fine dei tempi" vale fino a oggi e poi scade come le altre.
    #[test]
    fn a_wipe_without_end_expires() {
        let now = 400 * DAY;
        let mut t = Memory::default();
        let evil = Bundle {
            wipes: vec![crate::Wipe {
                from: 0,
                to: i64::MAX,
                url: None,
            }],
            ..Bundle::default()
        };
        t.files.insert(MAIN.into(), seal(&evil, &KEY).unwrap());
        let got = exchange(&mut t, &KEY, &Bundle::default(), "a", now).unwrap();
        assert_eq!(got.merged.wipes[0].to, now + DAY);
        // le visite dei giorni dopo non sono coperte
        let next = now + 3 * DAY;
        let mine = Bundle {
            history: vec![visit("https://dopo.test/", next, 1)],
            ..Bundle::default()
        };
        let got = exchange(&mut t, &KEY, &mine, "a", next).unwrap().merged;
        assert_eq!(got.history.len(), 1);
        let got = exchange(&mut t, &KEY, &mine, "a", now + 130 * DAY).unwrap();
        assert!(got.merged.wipes.is_empty() && got.merged.history.is_empty());
    }

    fn visit(url: &str, last_visit: i64, visits: i64) -> crate::Visit {
        crate::Visit {
            url: url.into(),
            title: String::new(),
            visits,
            last_visit,
        }
    }

    fn setting(value: &str, at: i64) -> Bundle {
        Bundle {
            records: [(
                "set:x".to_string(),
                Record {
                    updated_at: at,
                    value: Some(value.into()),
                },
            )]
            .into(),
            ..Bundle::default()
        }
    }

    #[test]
    fn a_pc_upgraded_later_does_not_undo_the_others_settings() {
        let mut t = Memory::default();
        // A ha gia' la versione nuova
        exchange(&mut t, &KEY, &setting("di A", 100), "a", 1000).unwrap();
        // B, ancora con la 1.5.0, riscrive il pacchetto senza le voci che non conosce
        let mut old = open(&t.files[MAIN], &KEY).unwrap();
        old.records.clear();
        old.wipes.clear();
        t.files.insert(MAIN.into(), seal(&old, &KEY).unwrap());
        // B si aggiorna: e' un nuovo arrivato, con i suoi valori predefiniti
        let b = exchange(&mut t, &KEY, &setting("predefinito", NEWCOMER), "b", 2000).unwrap();
        assert_eq!(b.merged.records["set:x"].value.as_deref(), Some("di A"));
        let a = exchange(&mut t, &KEY, &setting("di A", 100), "a", 3000).unwrap();
        assert_eq!(a.merged.records["set:x"].value.as_deref(), Some("di A"));
    }

    #[test]
    fn two_files_with_the_same_name_become_one_again() {
        let mut t = Memory::default();
        exchange(&mut t, &KEY, &with("uno", 1), "pc1", 1000).unwrap();
        t.twins = vec![
            ("b".into(), seal(&with("due", 2), &KEY).unwrap()),
            ("rotto".into(), b"???".to_vec()),
        ];
        let r = exchange(&mut t, &KEY, &with("uno", 1), "pc1", 2000).unwrap();
        assert_eq!(ids(&r.merged), ["due", "uno"]);
        assert_eq!(ids(&open(&t.files[MAIN], &KEY).unwrap()), ["due", "uno"]);
        // quello illeggibile resta: non e' stato unito, quindi non si elimina
        assert_eq!(t.twins.len(), 1);
        let r = exchange(&mut t, &KEY, &with("uno", 1), "pc1", 3000).unwrap();
        assert!(!r.wrote);
    }

    #[test]
    fn a_local_copy_is_made_only_when_something_lasting_changes() {
        // ordine casuale come nel database, campi vecchi della 1.5.0 nel pacchetto
        let mut here = merge(&with("a", 1), &with("b", 2));
        here.bookmarks.reverse();
        let mut shared = merge(&here, &Bundle::default());
        shared.settings = Some(crate::Stamped {
            updated_at: 1,
            value: "tema".into(),
        });
        shared.records.get_mut("script:a.js").unwrap().updated_at = 99;
        shared.vault = Some(Vec::new());
        let none = Shadow::default();
        assert!(!worth_a_copy(&here, &shared, &none));
        assert!(worth_a_copy(&here, &merge(&shared, &with("c", 3)), &none));
        // una voce che qui non si puo' applicare conta solo quando cambia
        let mut odd = shared.clone();
        let future = |v: &str| Record {
            updated_at: 7,
            value: Some(v.into()),
        };
        odd.records.insert("futura:1".into(), future("?"));
        assert!(worth_a_copy(&here, &odd, &none));
        let local = |b: &Bundle| -> BTreeMap<String, String> {
            let live = |(k, r): (&String, &Record)| Some((k.clone(), r.value.clone()?));
            b.records.iter().filter_map(live).collect()
        };
        let seen = Shadow::aligned(&odd.records, &local(&here));
        assert!(!worth_a_copy(&here, &odd, &seen));
        odd.records.insert("futura:1".into(), future("!"));
        assert!(worth_a_copy(&here, &odd, &seen));
        // scritta in modo diverso qui e altrove, ma gia' allineata: non e' una novita'
        shared.records.get_mut("script:a.js").unwrap().value = Some("altro".into());
        assert!(worth_a_copy(&here, &shared, &none));
        let seen = Shadow::aligned(&shared.records, &local(&here));
        assert!(!worth_a_copy(&here, &shared, &seen));
        // qui e' cambiata dopo: la versione condivisa la sostituirebbe
        here.records.get_mut("script:a.js").unwrap().value = Some("mia".into());
        assert!(worth_a_copy(&here, &shared, &seen));
    }

    #[test]
    fn unreadable_versions_do_not_hide_a_good_one() {
        let mut t = Memory::default();
        exchange(&mut t, &KEY, &with("uno", 1), "pc1", 1000).unwrap();
        for i in 0..30 {
            t.files.insert(version_name(5000 + i), Vec::new());
        }
        t.files.insert(MAIN.into(), b"rotto".to_vec());
        let r = exchange(&mut t, &KEY, &Bundle::default(), "pc2", 9000).unwrap();
        assert_eq!(ids(&r.merged), ["uno"]);
    }

    #[test]
    fn versions_hold_no_history_and_no_open_tabs() {
        let mut t = Memory::default();
        let mut b = with("uno", 1);
        b.history.push(crate::Visit {
            url: "https://privato.example/".into(),
            title: String::new(),
            visits: 1,
            last_visit: 5,
        });
        exchange(&mut t, &KEY, &b, "pc1", 1000).unwrap();
        let version = open(&t.files[&version_name(1000)], &KEY).unwrap();
        assert!(version.history.is_empty() && version.devices.is_empty());
        assert_eq!(ids(&version), ["uno"]);
        assert_eq!(open(&t.files[MAIN], &KEY).unwrap().history.len(), 1);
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
