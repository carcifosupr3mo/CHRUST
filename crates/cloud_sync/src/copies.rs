//! Copie cifrate di questo PC, fatte prima di applicare cio' che arriva dagli altri.

use crate::transport::{Blob, Expect, Result, Transport, TransportError, content_tag, known_name};
use std::path::{Path, PathBuf};

pub struct Copies(PathBuf);

fn failed(e: &std::io::Error) -> TransportError {
    TransportError::Other(format!("copie locali: {e}"))
}

impl Copies {
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir).map_err(|e| failed(&e))?;
        Ok(Self(dir.to_path_buf()))
    }

    fn path(&self, name: &str) -> Result<PathBuf> {
        if known_name(name) {
            Ok(self.0.join(name))
        } else {
            Err(TransportError::Other("nome non ammesso".into()))
        }
    }
}

impl Transport for Copies {
    fn read(&mut self, name: &str) -> Result<Option<Blob>> {
        match std::fs::read(self.path(name)?) {
            Ok(data) => Ok(Some(Blob {
                tag: content_tag(&data),
                data,
            })),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(failed(&e)),
        }
    }

    fn write(&mut self, name: &str, data: &[u8], expect: Expect<'_>) -> Result<()> {
        let current = self.read(name)?.map(|b| b.tag);
        let ok = match expect {
            Expect::Any => true,
            Expect::Absent => current.is_none(),
            Expect::Tag(t) => current.as_deref() == Some(t),
        };
        if !ok {
            return Err(TransportError::Conflict);
        }
        common::fsutil::write_atomic(&self.path(name)?, data).map_err(|e| failed(&e))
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

    #[test]
    fn only_our_files_are_read_listed_or_deleted() {
        let dir = std::env::temp_dir().join(format!("chrust-copie-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut c = Copies::open(&dir).unwrap();
        assert_eq!(c.read(MAIN).unwrap(), None);
        c.write(MAIN, b"uno", Expect::Absent).unwrap();
        assert_eq!(
            c.write(MAIN, b"x", Expect::Absent),
            Err(TransportError::Conflict)
        );
        let tag = c.read(MAIN).unwrap().unwrap().tag;
        c.write(MAIN, b"due", Expect::Tag(&tag)).unwrap();
        assert_eq!(c.read(MAIN).unwrap().unwrap().data, b"due");
        std::fs::write(dir.join("documento.txt"), "mio").unwrap();
        assert_eq!(c.list().unwrap(), [MAIN]);
        assert!(c.delete("documento.txt").is_err() && c.read("..\\altro").is_err());
        c.delete(MAIN).unwrap();
        assert!(dir.join("documento.txt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
