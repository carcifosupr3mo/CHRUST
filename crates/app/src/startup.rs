//! Avvii falliti e modalita' sicura.
//!
//! Ogni avvio lascia un segno in `avvio.txt`, cancellato dopo alcuni secondi di funzionamento
//! regolare o alla chiusura normale. Tre segni di fila: Chrust parte in modalita' sicura, senza
//! le aggiunte che potrebbero essere la causa (userscript, CSS personali, regole, estensioni) e
//! senza caricare subito la pagina che era aperta.

use common::paths::AppPaths;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

/// Avvii interrotti di fila oltre i quali si passa alla modalita' sicura.
const FAILED_STARTS: u32 = 3;

static SAFE: AtomicBool = AtomicBool::new(false);

/// Vero se questo avvio e' in modalita' sicura.
pub fn safe_mode() -> bool {
    SAFE.load(Ordering::Relaxed)
}

fn mark_path(paths: &AppPaths) -> PathBuf {
    paths.root().join("avvio.txt")
}

fn failed_starts(paths: &AppPaths) -> u32 {
    std::fs::read_to_string(mark_path(paths))
        .ok()
        .and_then(|t| t.trim().parse().ok())
        .unwrap_or(0)
}

/// L'ultima volta Chrust non e' arrivato in fondo.
pub fn interrupted(paths: &AppPaths) -> bool {
    failed_starts(paths) > 0
}

/// Registra l'avvio e decide la modalita'. `forced`: `--safe-mode`; `automatic`: impostazione
/// "Modalita' sicura dopo tre avvii falliti".
pub fn begin(paths: &AppPaths, forced: bool, automatic: bool) -> bool {
    let failed = failed_starts(paths);
    let next = failed.saturating_add(1).to_string();
    if let Err(e) = common::fsutil::write_atomic(&mark_path(paths), next.as_bytes()) {
        tracing::warn!("segno di avvio non scritto: {e}");
    }
    let safe = forced || (automatic && failed >= FAILED_STARTS);
    SAFE.store(safe, Ordering::Relaxed);
    if safe {
        tracing::warn!("modalita' sicura (avvii interrotti: {failed})");
    }
    safe
}

/// L'avvio e' riuscito (o Chrust si e' chiuso normalmente).
pub fn succeeded(paths: &AppPaths) {
    let _ = std::fs::remove_file(mark_path(paths));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_interrupted_starts_lead_to_safe_mode() {
        let dir = std::env::temp_dir().join(format!("chrust-startup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let paths = AppPaths::with_root(&dir);
        for _ in 0..FAILED_STARTS {
            assert!(!begin(&paths, false, true));
        }
        assert!(!begin(&paths, false, false), "spenta nelle impostazioni");
        assert!(begin(&paths, false, true));
        // resta sicura finche' un avvio non riesce
        assert!(begin(&paths, false, true));
        succeeded(&paths);
        assert!(!begin(&paths, false, true));
        assert!(begin(&paths, true, false), "chiesta dall'utente");
        // un segno illeggibile non blocca l'avvio
        std::fs::write(mark_path(&paths), "???").unwrap();
        assert!(!begin(&paths, false, true));
        SAFE.store(false, Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
