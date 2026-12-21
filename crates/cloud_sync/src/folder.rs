//! Pacchetto in una cartella: disco locale, chiavetta, cartella di rete, cartella tenuta
//! allineata da un altro programma.

use crate::transport::{
    Blob, Expect, MAX_SIZE, Result, Transport, TransportError, content_tag, known_name,
};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const LOCK: &str = "chrust-sync.lock";
/// Un blocco piu' vecchio e' di un PC che si e' spento a meta'.
const STALE: Duration = Duration::from_secs(120);

pub struct Folder(PathBuf);

fn failed(e: &std::io::Error) -> TransportError {
    use std::io::ErrorKind;
    match e.kind() {
        ErrorKind::PermissionDenied => {
            TransportError::Refused("la cartella non permette di scrivere".into())
        }
        ErrorKind::StorageFull => TransportError::Refused("spazio esaurito nella cartella".into()),
        _ => TransportError::Unreachable(format!("cartella non raggiungibile ({e})")),
    }
}

struct Lock(PathBuf);

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Folder {
    pub fn new(path: &str) -> Result<Self> {
        let p = PathBuf::from(path.trim());
        if !p.is_absolute() {
            return Err(TransportError::Refused(
                "scrivi il percorso completo, per esempio D:\\Chrust o \\\\nas\\chrust".into(),
            ));
        }
        Ok(Self(p))
    }

    /// Solo all'attivazione: dopo, una cartella che manca e' un disco scollegato, non da creare.
    pub fn create(&self) -> Result<()> {
        std::fs::create_dir_all(&self.0).map_err(|e| failed(&e))
    }

    fn path(&self, name: &str) -> Result<PathBuf> {
        if known_name(name) {
            Ok(self.0.join(name))
        } else {
            Err(TransportError::Other("nome non ammesso".into()))
        }
    }

    fn lock(&self) -> Result<Lock> {
        let path = self.0.join(LOCK);
        for _ in 0..20 {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(_) => return Ok(Lock(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let old = std::fs::metadata(&path)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|m| SystemTime::now().duration_since(m).ok())
                        .is_some_and(|age| age > STALE);
                    if old {
                        let _ = std::fs::remove_file(&path);
                    } else {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
                Err(e) => return Err(failed(&e)),
            }
        }
        Err(TransportError::Conflict)
    }
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::metadata(path) {
        Ok(m) if m.len() > MAX_SIZE => {
            return Err(TransportError::Other("file troppo grande".into()));
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(failed(&e)),
    }
    std::fs::read(path).map(Some).map_err(|e| failed(&e))
}

impl Transport for Folder {
    fn read(&mut self, name: &str) -> Result<Option<Blob>> {
        let path = self.path(name)?;
        // cartella assente e file assente sono due cose diverse
        if !self.0.is_dir() {
            return Err(TransportError::Unreachable(
                "cartella non raggiungibile".into(),
            ));
        }
        Ok(read(&path)?.map(|data| Blob {
            tag: content_tag(&data),
            data,
        }))
    }

    fn write(&mut self, name: &str, data: &[u8], expect: Expect<'_>) -> Result<()> {
        let path = self.path(name)?;
        let _lock = self.lock()?;
        let ok = match expect {
            Expect::Any => true,
            Expect::Absent => !path.exists(),
            Expect::Tag(t) => read(&path)?.is_some_and(|d| content_tag(&d) == t),
        };
        if !ok {
            return Err(TransportError::Conflict);
        }
        let tmp = self
            .0
            .join(format!("chrust-sync-{}.tmp", std::process::id()));
        let write = || -> std::io::Result<()> {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(data)?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&tmp, &path)
        };
        write().map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            failed(&e)
        })
    }

    fn list(&mut self) -> Result<Vec<String>> {
        Ok(std::fs::read_dir(&self.0)
            .map_err(|e| failed(&e))?
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| known_name(n))
            .collect())
    }

    fn delete(&mut self, name: &str) -> Result<()> {
        std::fs::remove_file(self.path(name)?).map_err(|e| failed(&e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::MAIN;

    fn temp(tag: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("chrust-folder-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let f = Folder::new(dir.to_str().unwrap()).unwrap();
        f.create().unwrap();
        f
    }

    #[test]
    fn conditional_writes_and_no_leftovers() {
        let mut f = temp("cond");
        assert_eq!(f.read(MAIN).unwrap(), None);
        f.write(MAIN, b"uno", Expect::Absent).unwrap();
        assert_eq!(
            f.write(MAIN, b"x", Expect::Absent),
            Err(TransportError::Conflict)
        );
        let tag = f.read(MAIN).unwrap().unwrap().tag;
        f.write(MAIN, b"due", Expect::Tag(&tag)).unwrap();
        assert_eq!(
            f.write(MAIN, b"x", Expect::Tag(&tag)),
            Err(TransportError::Conflict)
        );
        assert_eq!(f.read(MAIN).unwrap().unwrap().data, b"due");
        assert_eq!(std::fs::read_dir(&f.0).unwrap().count(), 1);
        std::fs::remove_dir_all(&f.0).unwrap();
        // disco scollegato: errore, non "vuoto"
        assert!(matches!(f.read(MAIN), Err(TransportError::Unreachable(_))));
        assert!(f.write(MAIN, b"x", Expect::Any).is_err());
        assert!(!f.0.exists());
    }

    #[test]
    fn paths_and_names_are_checked() {
        assert!(Folder::new("relativa\\cartella").is_err());
        assert!(Folder::new("").is_err());
        let mut f = temp("nomi");
        std::fs::write(f.0.join("documento.txt"), "mio").unwrap();
        assert!(f.list().unwrap().is_empty());
        assert!(f.delete("documento.txt").is_err());
        assert!(f.read("..\\altro").is_err());
        assert!(f.0.join("documento.txt").exists());
        std::fs::remove_dir_all(&f.0).unwrap();
    }
}
