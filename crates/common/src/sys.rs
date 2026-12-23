//! Programmi di Windows avviati da Chrust: sempre con il percorso completo.
//!
//! Con il solo nome Windows cerca prima nella cartella dell'eseguibile in uso: per
//! `Chrust-Setup.exe` e' spesso Download, dove un sito puo' aver fatto arrivare un file omonimo.

use std::path::{Path, PathBuf};

/// Cartella di Windows (`SystemRoot`), oppure `C:\Windows` se la variabile non e' credibile.
fn windows_dir() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|d| d.is_absolute() && d.join("System32").is_dir())
        .unwrap_or_else(|| PathBuf::from("C:\\Windows"))
}

/// Cartella `System32`.
pub fn system_dir() -> PathBuf {
    windows_dir().join("System32")
}

/// Percorso completo di un programma di Windows (`cmd.exe`, `explorer.exe`, ...).
pub fn system_tool(name: &str) -> PathBuf {
    if name.eq_ignore_ascii_case("explorer.exe") {
        windows_dir().join(name)
    } else {
        system_dir().join(name)
    }
}

/// Apre le impostazioni di Windows alla pagina delle app predefinite.
pub fn open_default_apps() -> std::io::Result<()> {
    open_with_explorer(Path::new("ms-settings:defaultapps"))
}

/// Mostra `path` (cartella o file) con Esplora file.
pub fn open_with_explorer(path: &Path) -> std::io::Result<()> {
    std::process::Command::new(system_tool("explorer.exe"))
        .arg(path)
        .spawn()
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_programs_have_a_full_path() {
        for name in [
            "cmd.exe",
            "explorer.exe",
            "notepad.exe",
            "taskkill.exe",
            "ping.exe",
        ] {
            let p = system_tool(name);
            assert!(p.is_absolute() && p.is_file(), "{}", p.display());
        }
    }
}
