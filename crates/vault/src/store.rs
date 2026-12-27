//! The vault: entries, persistence, auto-lock, duplicate/weak detection.

use crate::container::{self, Header, KdfParams, KeyBytes};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use zeroize::{Zeroize, Zeroizing};

pub use crate::VaultError;
type Result<T> = std::result::Result<T, VaultError>;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    /// Exact origin (scheme + host + non-default port) the credential is valid for.
    pub origin: String,
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub note: String,
    pub created_at: i64,
    pub updated_at: i64,
    /// Tombstone for sync.
    #[serde(default)]
    pub deleted: bool,
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entry")
            .field("origin", &self.origin)
            .field("username", &self.username)
            .finish()
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        self.password.zeroize();
        self.username.zeroize();
        self.note.zeroize();
    }
}

#[derive(Serialize, Deserialize, Default)]
struct VaultData {
    entries: Vec<Entry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Strength {
    Weak,
    Medium,
    Strong,
}

const COMMON: [&str; 8] = [
    "password", "123456", "12345678", "qwerty", "admin", "letmein", "welcome", "111111",
];

/// Regola per una password principale nuova: da lei dipende tutto cio' che c'e' nell'archivio, e
/// chi ne copia il file puo' provarne quante ne vuole. Una frase lunga va bene anche se e' tutta
/// minuscola.
pub fn master_acceptable(p: &str) -> bool {
    let n = p.chars().count();
    let lower = p.to_lowercase();
    // "password" e simili contano solo se sono quasi tutta la password
    let common = COMMON.iter().any(|c| lower.contains(c) && n < c.len() + 6);
    let mut seen: Vec<char> = p.chars().collect();
    seen.sort_unstable();
    seen.dedup();
    let kinds: [fn(char) -> bool; 4] = [
        char::is_lowercase,
        char::is_uppercase,
        |c| c.is_ascii_digit(),
        |c| !c.is_alphanumeric(),
    ];
    let kinds = kinds.iter().filter(|k| p.chars().any(**k)).count();
    n >= 8 && !common && seen.len() >= 5 && (kinds >= 2 || n >= 16)
}

pub fn password_strength(p: &str) -> Strength {
    let lower = p.to_lowercase();
    if p.chars().count() < 8 || COMMON.iter().any(|c| lower.contains(c)) {
        return Strength::Weak;
    }
    let classes = [
        p.chars().any(|c| c.is_lowercase()),
        p.chars().any(|c| c.is_uppercase()),
        p.chars().any(|c| c.is_ascii_digit()),
        p.chars().any(|c| !c.is_alphanumeric()),
    ]
    .iter()
    .filter(|b| **b)
    .count();
    if p.chars().count() >= 12 && classes >= 3 {
        Strength::Strong
    } else if classes >= 2 {
        Strength::Medium
    } else {
        Strength::Weak
    }
}

/// `https://Example.com:443/a?b` -> `https://example.com`; only http(s) origins are accepted.
pub fn normalize_origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.contains(['@', '\\']) {
        return None;
    }
    let authority = authority.to_ascii_lowercase();
    if authority.is_empty() {
        return None;
    }
    let default = if scheme == "https" { ":443" } else { ":80" };
    let authority = authority.strip_suffix(default).unwrap_or(&authority);
    Some(format!("{scheme}://{authority}"))
}

/// An unlocked vault. Dropping it wipes the key and the entries.
pub struct Vault {
    path: PathBuf,
    header: Header,
    key: KeyBytes,
    entries: Vec<Entry>,
    last_activity: Instant,
    /// Opened from the backup copy because the main file was damaged.
    restored: bool,
}

/// Writes `data` to `path` atomically and durably: temporary file + `sync_all` + rename.
fn write_replace(path: &Path, tmp_ext: &str, data: &[u8]) -> Result<()> {
    use std::io::Write;
    let tmp = path.with_extension(tmp_ext);
    let io = |what: &str, e: std::io::Error| VaultError::Corrupt(format!("{what}: {e}"));
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| io("write", e))?;
        f.write_all(data).map_err(|e| io("write", e))?;
        f.sync_all().map_err(|e| io("flush", e))?;
    }
    std::fs::rename(&tmp, path).map_err(|e| io("rename", e))
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn new_id() -> Result<String> {
    Ok(container::random_bytes::<16>()?
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

impl Vault {
    /// True if a vault (or its backup copy alone) is on disk.
    pub fn exists(path: &Path) -> bool {
        path.is_file() || Self::backup_path(path).is_file()
    }

    /// Creates a new empty vault protected by `master`. Never replaces an existing vault.
    pub fn create(path: &Path, master: &str, params: KdfParams) -> Result<Self> {
        if Self::exists(path) {
            return Err(VaultError::Corrupt(
                "esiste gia' un archivio password: sbloccalo invece di crearne uno nuovo".into(),
            ));
        }
        let header = Header::new(params)?;
        let key = container::derive_key(master.as_bytes(), &header.salt, params)?;
        let mut v = Self {
            path: path.to_path_buf(),
            header,
            key,
            entries: Vec::new(),
            last_activity: Instant::now(),
            restored: false,
        };
        v.save()?;
        Ok(v)
    }

    /// Second synced copy of the vault, used when the main file is damaged.
    pub fn backup_path(path: &Path) -> PathBuf {
        path.with_extension("bin.bak")
    }

    pub fn unlock(path: &Path, master: &str) -> Result<Self> {
        // The key is derived once per distinct header: a wrong password costs one KDF even
        // when the backup is tried too (same salt and parameters).
        let mut cached: Option<(Header, KeyBytes)> = None;
        let mut open = |blob: &[u8]| -> Result<(Header, KeyBytes, Zeroizing<Vec<u8>>)> {
            let (h, _) = Header::decode(blob)?;
            let key = match &cached {
                Some((ch, k)) if ch.salt == h.salt && ch.params == h.params => k.clone(),
                _ => {
                    let k = container::derive_key(master.as_bytes(), &h.salt, h.params)?;
                    cached = Some((h, k.clone()));
                    k
                }
            };
            let (header, pt) = container::open_with_key(&key, blob)?;
            Ok((header, key, pt))
        };
        let main = std::fs::read(path).map_err(|e| VaultError::Corrupt(format!("read: {e}")));
        match main.and_then(|b| open(&b)) {
            Ok((header, key, pt)) => Self::from_plain(path, header, key, &pt, false),
            Err(e) => Self::recover(path, e, open),
        }
    }

    /// Unlock with a raw key (released by Windows Hello after DPAPI).
    pub fn unlock_with_key(path: &Path, key: KeyBytes) -> Result<Self> {
        let open = |blob: &[u8]| -> Result<(Header, KeyBytes, Zeroizing<Vec<u8>>)> {
            let (header, pt) = container::open_with_key(&key, blob)?;
            Ok((header, key.clone(), pt))
        };
        let main = std::fs::read(path).map_err(|e| VaultError::Corrupt(format!("read: {e}")));
        match main.and_then(|b| open(&b)) {
            Ok((header, key, pt)) => Self::from_plain(path, header, key, &pt, false),
            Err(e) => Self::recover(path, e, open),
        }
    }

    /// Main file unreadable or damaged: opens the backup copy with the same credentials and
    /// rewrites both files. If the backup does not open either, the original error is kept
    /// (a wrong password stays a wrong password).
    fn recover(
        path: &Path,
        err: VaultError,
        mut open: impl FnMut(&[u8]) -> Result<(Header, KeyBytes, Zeroizing<Vec<u8>>)>,
    ) -> Result<Self> {
        let Ok(bak) = std::fs::read(Self::backup_path(path)) else {
            return Err(err);
        };
        match open(&bak) {
            Ok((header, key, pt)) => {
                let mut v = Self::from_plain(path, header, key, &pt, true)?;
                v.save()?;
                Ok(v)
            }
            Err(_) => Err(err),
        }
    }

    /// True if this unlock had to use the backup copy (the main file was damaged).
    pub fn restored_from_backup(&self) -> bool {
        self.restored
    }

    fn from_plain(
        path: &Path,
        header: Header,
        key: KeyBytes,
        pt: &[u8],
        restored: bool,
    ) -> Result<Self> {
        let data: VaultData =
            serde_json::from_slice(pt).map_err(|e| VaultError::Corrupt(format!("data: {e}")))?;
        let mut v = Self {
            path: path.to_path_buf(),
            header,
            key,
            entries: data.entries,
            last_activity: Instant::now(),
            restored,
        };
        if v.header.version < container::VERSION {
            // Header migration: rewrite with the current container version.
            v.header.version = container::VERSION;
            v.save()?;
        }
        Ok(v)
    }

    /// The key protected with DPAPI, to be stored on disk for Windows Hello unlock.
    pub fn protected_key(&self) -> Result<Vec<u8>> {
        crate::dpapi::protect(&self.key[..])
    }

    pub fn key_from_protected(blob: &[u8]) -> Result<KeyBytes> {
        let raw = crate::dpapi::unprotect(blob)?;
        let mut k = Zeroizing::new([0u8; 32]);
        if raw.len() != 32 {
            return Err(VaultError::Corrupt("bad protected key".into()));
        }
        k.copy_from_slice(&raw);
        Ok(k)
    }

    /// Unisce quello che un'altra finestra di Chrust ha salvato nel frattempo (stessa regola
    /// della sincronizzazione: vince la modifica piu' recente, cancellazioni comprese).
    /// Se l'archivio su disco ha un'altra password principale non lo sovrascrive.
    fn merge_from_disk(&mut self) -> Result<()> {
        let Ok(blob) = std::fs::read(&self.path) else {
            return Ok(());
        };
        match container::open_with_key(&self.key, &blob) {
            Ok((_, pt)) => {
                if let Ok(data) = serde_json::from_slice::<VaultData>(&pt) {
                    for r in data.entries {
                        match self.entries.iter_mut().find(|e| e.id == r.id) {
                            Some(l) if l.updated_at >= r.updated_at => {}
                            Some(l) => *l = r,
                            None => self.entries.push(r),
                        }
                    }
                }
                Ok(())
            }
            Err(_) => match Header::decode(&blob) {
                Ok((h, _)) if h.salt != self.header.salt => Err(VaultError::Corrupt(
                    "la password principale e' stata cambiata in un'altra finestra: blocca e sblocca di nuovo l'archivio".into(),
                )),
                // file danneggiato: la copia corrente lo sostituisce
                _ => Ok(()),
            },
        }
    }

    fn save(&mut self) -> Result<()> {
        self.merge_from_disk()?;
        self.write()
    }

    /// Scrive l'archivio cosi' com'e' in memoria (senza unire il file su disco).
    fn write(&mut self) -> Result<()> {
        let data = VaultData {
            entries: self.entries.clone(),
        };
        let json = Zeroizing::new(
            serde_json::to_vec(&data).map_err(|e| VaultError::Corrupt(e.to_string()))?,
        );
        let blob = container::seal_with_key(&self.key, &self.header, &json)?;
        // Two durable copies, each written to a temporary file, flushed to disk and then
        // renamed over the old one: a crash or power loss leaves at least one complete copy
        // (main and backup always share the current password).
        write_replace(&self.path, "bin.tmp", &blob)?;
        write_replace(&Self::backup_path(&self.path), "bak.tmp", &blob)?;
        Ok(())
    }

    /// Changes the master password (new salt, same KDF parameters).
    pub fn change_master(&mut self, new_master: &str) -> Result<()> {
        self.merge_from_disk()?;
        let header = Header::new(self.header.params)?;
        self.key = container::derive_key(new_master.as_bytes(), &header.salt, header.params)?;
        self.header = header;
        self.write()
    }

    pub fn kdf_params(&self) -> KdfParams {
        self.header.params
    }

    // ---- activity / auto-lock ------------------------------------------------------

    pub fn touch(&mut self) {
        self.last_activity = Instant::now();
    }

    pub fn idle_exceeded(&self, timeout: Duration) -> bool {
        self.last_activity.elapsed() >= timeout
    }

    // ---- entries --------------------------------------------------------------------

    /// Live (not deleted) entries, sorted by name.
    pub fn entries(&self) -> Vec<&Entry> {
        let mut v: Vec<&Entry> = self.entries.iter().filter(|e| !e.deleted).collect();
        v.sort_by_key(|e| (e.name.to_lowercase(), e.username.to_lowercase()));
        v
    }

    /// All records including tombstones (sync).
    pub fn all_records(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id && !e.deleted)
    }

    pub fn add(
        &mut self,
        name: &str,
        origin_or_url: &str,
        username: &str,
        password: &str,
        note: &str,
    ) -> Result<String> {
        let id = self.put(name, origin_or_url, username, password, note)?;
        self.touch();
        self.save()?;
        Ok(id)
    }

    /// Come `add`, senza salvare.
    fn put(
        &mut self,
        name: &str,
        origin_or_url: &str,
        username: &str,
        password: &str,
        note: &str,
    ) -> Result<String> {
        let origin =
            normalize_origin(origin_or_url).unwrap_or_else(|| origin_or_url.trim().to_string());
        // Same origin + username: update instead of duplicating.
        if let Some(e) = self
            .entries
            .iter_mut()
            .find(|e| !e.deleted && e.origin == origin && e.username == username)
        {
            zeroize::Zeroize::zeroize(&mut e.password);
            e.password = password.to_string();
            e.updated_at = now_ms();
            let id = e.id.clone();
            return Ok(id);
        }
        let now = now_ms();
        let id = new_id()?;
        let name = if name.is_empty() {
            origin
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .to_string()
        } else {
            name.to_string()
        };
        self.entries.push(Entry {
            id: id.clone(),
            name,
            origin,
            username: username.to_string(),
            password: password.to_string(),
            note: note.to_string(),
            created_at: now,
            updated_at: now,
            deleted: false,
        });
        Ok(id)
    }

    pub fn update(
        &mut self,
        id: &str,
        name: &str,
        origin: &str,
        username: &str,
        password: &str,
        note: &str,
    ) -> Result<bool> {
        let Some(e) = self.entries.iter_mut().find(|e| e.id == id && !e.deleted) else {
            return Ok(false);
        };
        e.name = name.to_string();
        e.origin = normalize_origin(origin).unwrap_or_else(|| origin.trim().to_string());
        e.username = username.to_string();
        e.password = password.to_string();
        e.note = note.to_string();
        e.updated_at = now_ms();
        self.touch();
        self.save()?;
        Ok(true)
    }

    pub fn remove(&mut self, id: &str) -> Result<bool> {
        let Some(e) = self.entries.iter_mut().find(|e| e.id == id && !e.deleted) else {
            return Ok(false);
        };
        e.deleted = true;
        e.password.zeroize();
        e.username.zeroize();
        e.note.zeroize();
        e.updated_at = now_ms();
        self.touch();
        self.save()?;
        Ok(true)
    }

    /// Credentials for the exact origin of `page_url` (scheme + host + port).
    pub fn find_for_origin(&self, page_url: &str) -> Vec<&Entry> {
        let Some(o) = normalize_origin(page_url) else {
            return Vec::new();
        };
        self.entries
            .iter()
            .filter(|e| !e.deleted && e.origin == o)
            .collect()
    }

    /// Merges records from another device: newer `updated_at` wins, tombstones included.
    pub fn merge_records(&mut self, remote: Vec<Entry>) -> Result<usize> {
        let mut changed = 0;
        for r in remote {
            match self.entries.iter_mut().find(|e| e.id == r.id) {
                Some(l) if l.updated_at >= r.updated_at => {}
                Some(l) => {
                    *l = r;
                    changed += 1;
                }
                None => {
                    self.entries.push(r);
                    changed += 1;
                }
            }
        }
        if changed > 0 {
            self.save()?;
        }
        Ok(changed)
    }

    /// Entries sharing the same password (ids grouped).
    pub fn duplicate_groups(&self) -> Vec<Vec<String>> {
        let mut map: std::collections::HashMap<&str, Vec<String>> =
            std::collections::HashMap::new();
        for e in self
            .entries
            .iter()
            .filter(|e| !e.deleted && !e.password.is_empty())
        {
            map.entry(e.password.as_str())
                .or_default()
                .push(e.id.clone());
        }
        map.into_values().filter(|g| g.len() > 1).collect()
    }

    pub fn weak_ids(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|e| !e.deleted && password_strength(&e.password) == Strength::Weak)
            .map(|e| e.id.clone())
            .collect()
    }

    /// Imports credentials (CSV from Chrome); returns how many were added or updated.
    pub fn import(&mut self, items: &[(String, String, String, String, String)]) -> Result<usize> {
        let mut n = 0;
        for (name, url, user, pass, note) in items {
            if normalize_origin(url).is_none() || pass.is_empty() {
                continue;
            }
            self.put(name, url, user, pass, note)?;
            n += 1;
        }
        if n > 0 {
            self.touch();
            self.save()?;
        }
        Ok(n)
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        self.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("chrust-vault-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("vault.bin")
    }

    #[test]
    fn a_new_master_password_is_not_trivial() {
        for bad in [
            "aaaaaaaa",
            "password",
            "Password1",
            "12345678",
            "\u{e8}\u{e8}\u{e8}\u{e8}",
            "abcdefgh",
            "abababab1",
        ] {
            assert!(!master_acceptable(bad), "{bad}");
        }
        for ok in [
            "Master-Test-2026!",
            "cavallo batteria graffetta",
            "tre gatti neri sul tetto",
            "Zx9!kfPq",
        ] {
            assert!(master_acceptable(ok), "{ok}");
        }
    }

    #[test]
    fn two_windows_keep_each_others_passwords() {
        let p = tmp("two");
        let mut a = Vault::create(&p, "m", KdfParams::for_tests()).unwrap();
        let mut b = Vault::unlock(&p, "m").unwrap();
        let ida = a.add("A", "https://a.test/", "ua", "pa", "").unwrap();
        let idb = b.add("B", "https://b.test/", "ub", "pb", "").unwrap();
        // la finestra A cancella la sua voce: la cancellazione non viene annullata da B
        a.remove(&ida).unwrap();
        b.add("C", "https://c.test/", "uc", "pc", "").unwrap();
        let v = Vault::unlock(&p, "m").unwrap();
        let names: Vec<&str> = v.entries().iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"B") && names.contains(&"C"), "{names:?}");
        assert!(!names.contains(&"A"), "{names:?}");
        assert!(v.entries().iter().any(|e| e.id == idb));
        // password principale cambiata in A: B non sovrascrive l'archivio
        a.change_master("nuova").unwrap();
        assert!(b.add("D", "https://d.test/", "ud", "pd", "").is_err());
        assert!(Vault::unlock(&p, "nuova").is_ok());
    }

    #[test]
    fn create_add_reopen() {
        let p = tmp("a");
        let mut v = Vault::create(&p, "master", KdfParams::for_tests()).unwrap();
        let id = v
            .add(
                "Esempio",
                "https://Example.com:443/login",
                "mario",
                "S3cret!pass9",
                "",
            )
            .unwrap();
        drop(v);
        let v = Vault::unlock(&p, "master").unwrap();
        assert_eq!(v.get(&id).unwrap().origin, "https://example.com");
        assert_eq!(v.entries().len(), 1);
        assert!(matches!(
            Vault::unlock(&p, "sbagliata"),
            Err(VaultError::WrongPasswordOrTampered)
        ));
        // The password never appears in clear text on disk.
        let raw = std::fs::read(&p).unwrap();
        assert!(!raw.windows(12).any(|w| w == b"S3cret!pass9"));
    }

    #[test]
    fn tampered_file_is_rejected() {
        let p = tmp("b");
        let mut v = Vault::create(&p, "m", KdfParams::for_tests()).unwrap();
        v.add("x", "https://x.test", "u", "pw-pw-pw-1A", "")
            .unwrap();
        drop(v);
        let flip = |f: &Path| {
            let mut raw = std::fs::read(f).unwrap();
            let n = raw.len() - 5;
            raw[n] ^= 0x80;
            std::fs::write(f, raw).unwrap();
        };
        flip(&p);
        flip(&Vault::backup_path(&p));
        assert!(matches!(
            Vault::unlock(&p, "m"),
            Err(VaultError::WrongPasswordOrTampered)
        ));
    }

    #[test]
    fn damaged_main_file_is_restored_from_backup() {
        let p = tmp("bak");
        let mut v = Vault::create(&p, "m", KdfParams::for_tests()).unwrap();
        let id = v
            .add("x", "https://x.test", "u", "pw-pw-pw-1A", "")
            .unwrap();
        drop(v);
        // interruzione di corrente simulata: file principale troncato
        std::fs::write(&p, b"").unwrap();
        // password errata: resta un errore, nessun ripristino
        assert!(Vault::unlock(&p, "sbagliata").is_err());
        let v = Vault::unlock(&p, "m").unwrap();
        assert!(v.restored_from_backup());
        assert_eq!(v.get(&id).unwrap().username, "u");
        drop(v);
        // il file principale e' stato riscritto: si apre senza backup
        let v = Vault::unlock(&p, "m").unwrap();
        assert!(!v.restored_from_backup());
        // anche se manca il principale l'archivio esiste e non si puo' ricreare
        std::fs::remove_file(&p).unwrap();
        assert!(Vault::exists(&p));
        assert!(Vault::create(&p, "altra", KdfParams::for_tests()).is_err());
        let v = Vault::unlock_with_key(&p, v_key(&p, "m")).unwrap();
        assert!(v.restored_from_backup());
    }

    fn v_key(p: &Path, master: &str) -> KeyBytes {
        let blob = std::fs::read(Vault::backup_path(p)).unwrap();
        let (h, _) = Header::decode(&blob).unwrap();
        container::derive_key(master.as_bytes(), &h.salt, h.params).unwrap()
    }

    #[test]
    fn v1_header_is_migrated() {
        let p = tmp("c");
        // Build a v1 container by hand (no KDF id byte).
        let params = KdfParams::for_tests();
        let mut h = Header::new(params).unwrap();
        h.version = 1;
        let key = container::derive_key(b"old", &h.salt, params).unwrap();
        let data = serde_json::to_vec(&VaultData::default()).unwrap();
        std::fs::write(&p, container::seal_with_key(&key, &h, &data).unwrap()).unwrap();
        let v = Vault::unlock(&p, "old").unwrap();
        drop(v);
        let raw = std::fs::read(&p).unwrap();
        assert_eq!(raw[4], container::VERSION);
        Vault::unlock(&p, "old").unwrap();
    }

    #[test]
    fn origin_matching_is_exact() {
        let p = tmp("d");
        let mut v = Vault::create(&p, "m", KdfParams::for_tests()).unwrap();
        v.add("", "https://example.com/login", "u", "Pw-pw-pw-12", "")
            .unwrap();
        assert_eq!(
            v.find_for_origin("https://example.com/other/page?x=1")
                .len(),
            1
        );
        assert!(v.find_for_origin("http://example.com/").is_empty());
        assert!(v.find_for_origin("https://example.com:8443/").is_empty());
        assert!(v.find_for_origin("https://evil-example.com/").is_empty());
        assert!(
            v.find_for_origin("https://example.com.evil.test/")
                .is_empty()
        );
        assert!(normalize_origin("javascript:alert(1)").is_none());
        assert_eq!(
            normalize_origin("http://localhost:3000/x").as_deref(),
            Some("http://localhost:3000")
        );
    }

    #[test]
    fn update_delete_duplicates_weak() {
        let p = tmp("e");
        let mut v = Vault::create(&p, "m", KdfParams::for_tests()).unwrap();
        let a = v
            .add("A", "https://a.test", "u", "Zx9!kLm2#qWe", "")
            .unwrap();
        let b = v
            .add("B", "https://b.test", "u", "Zx9!kLm2#qWe", "")
            .unwrap();
        let c = v.add("C", "https://c.test", "u", "123456", "").unwrap();
        assert_eq!(v.duplicate_groups().len(), 1);
        assert_eq!(v.weak_ids(), vec![c.clone()]);
        assert!(
            v.update(&b, "B2", "https://b.test", "u2", "Qv7$nTb4&rYu", "n")
                .unwrap()
        );
        assert!(v.duplicate_groups().is_empty());
        assert!(v.remove(&a).unwrap());
        assert!(!v.remove(&a).unwrap());
        assert_eq!(v.entries().len(), 2);
        // Same origin + user updates in place.
        v.add("B", "https://b.test", "u2", "nuova-Password-3!", "")
            .unwrap();
        assert_eq!(v.entries().len(), 2);
    }

    #[test]
    fn change_master_and_merge() {
        let p = tmp("f");
        let mut v = Vault::create(&p, "uno", KdfParams::for_tests()).unwrap();
        let id = v
            .add("A", "https://a.test", "u", "Password-uno-1!", "")
            .unwrap();
        v.change_master("due").unwrap();
        drop(v);
        assert!(Vault::unlock(&p, "uno").is_err());
        let mut v = Vault::unlock(&p, "due").unwrap();
        let mut remote = v.get(&id).unwrap().clone();
        remote.password = "Password-remota-2!".into();
        remote.updated_at += 10;
        assert_eq!(v.merge_records(vec![remote.clone()]).unwrap(), 1);
        assert_eq!(v.get(&id).unwrap().password, "Password-remota-2!");
        remote.updated_at -= 100;
        assert_eq!(v.merge_records(vec![remote]).unwrap(), 0);
    }

    #[test]
    fn hello_key_flow_with_dpapi() {
        let p = tmp("g");
        let v = Vault::create(&p, "m", KdfParams::for_tests()).unwrap();
        let blob = v.protected_key().unwrap();
        drop(v);
        let key = Vault::key_from_protected(&blob).unwrap();
        assert!(Vault::unlock_with_key(&p, key).is_ok());
    }

    #[test]
    fn strength_levels() {
        assert_eq!(password_strength("abc"), Strength::Weak);
        assert_eq!(password_strength("password123"), Strength::Weak);
        assert_eq!(password_strength("abcdefgh1"), Strength::Medium);
        assert_eq!(password_strength("Tr0ub4dor&3xyz!"), Strength::Strong);
    }

    #[test]
    fn auto_lock_timer() {
        let p = tmp("h");
        let v = Vault::create(&p, "m", KdfParams::for_tests()).unwrap();
        assert!(!v.idle_exceeded(Duration::from_secs(60)));
        assert!(v.idle_exceeded(Duration::ZERO));
    }

    #[test]
    fn origin_rejects_ambiguous_authority() {
        assert_eq!(normalize_origin("https://evil.com\\@banca.it/"), None);
        assert_eq!(normalize_origin("https://user@banca.it/"), None);
        assert_eq!(
            normalize_origin("https://Banca.it:443/x").as_deref(),
            Some("https://banca.it")
        );
    }
}
