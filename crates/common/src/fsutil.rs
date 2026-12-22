//! Scritture su disco sicure contro crash e interruzioni di corrente.

use std::io::Write;
use std::path::Path;

/// Scrive `data` in `path` in modo atomico e durevole: file temporaneo accanto alla
/// destinazione, `sync_all`, poi rinomina sopra il vecchio file. Dopo un crash resta il
/// contenuto vecchio o quello nuovo, mai un file troncato. Il nome temporaneo e' diverso in ogni
/// processo: due finestre che salvano insieme non si rovinano il file a vicenda.
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let tmp = std::path::PathBuf::from(tmp);
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

#[cfg(test)]
mod tests {
    use super::write_atomic;

    #[test]
    fn replaces_content_and_leaves_no_temp() {
        let dir = std::env::temp_dir().join(format!("chrust-fsutil-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("session.json");
        write_atomic(&p, b"uno").unwrap();
        write_atomic(&p, b"due").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"due");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
