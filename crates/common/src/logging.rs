//! Logging to `%LOCALAPPDATA%\Chrust\logs\` (daily rotation, max 7 files) and panic hook.

use crate::{Error, Result};
use std::path::{Path, PathBuf};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;

/// Keep alive for the whole process lifetime.
pub struct LogGuard {
    _guard: WorkerGuard,
}

pub fn init(log_dir: &Path, verbose: bool) -> Result<LogGuard> {
    let appender = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("chrust")
        .filename_suffix("log")
        .max_log_files(7)
        .build(log_dir)
        .map_err(|e| Error::Logging(e.to_string()))?;
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let level = if verbose { "debug" } else { "info" };
    // `RUST_LOG` ereditata da un altro programma non decide che cosa finisce su disco
    let filter = if verbose || cfg!(debug_assertions) {
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(level))
    } else {
        EnvFilter::new(level)
    };
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_ansi(false)
        .try_init()
        .map_err(|e| Error::Logging(e.to_string()))?;
    Ok(LogGuard { _guard: guard })
}

/// Redacts values of sensitive keys (`token=...`, `password=...`) before logging.
pub fn redact(s: &str) -> String {
    const KEYS: [&str; 6] = [
        "access_token",
        "refresh_token",
        "token",
        "password",
        "secret",
        "code",
    ];
    let mut out = s.to_string();
    for k in KEYS {
        let pat = format!("{k}=");
        let mut start = 0;
        while let Some(i) = out[start..].find(&pat) {
            let v0 = start + i + pat.len();
            let v1 = out[v0..]
                .find(|c: char| c == '&' || c.is_whitespace() || c == '"')
                .map_or(out.len(), |n| v0 + n);
            out.replace_range(v0..v1, "[REDACTED]");
            start = v0 + "[REDACTED]".len();
        }
    }
    out
}

/// Writes a crash report in the log directory; `on_crash` may show a dialog.
pub fn install_panic_hook(log_dir: PathBuf, on_crash: fn(&Path)) {
    std::panic::set_hook(Box::new(move |info| {
        let report = log_dir.join("crash.txt");
        let bt = std::backtrace::Backtrace::force_capture();
        let text = format!("panic: {info}\n\n{bt}\n");
        let _ = std::fs::write(&report, text);
        tracing::error!("panic: {info}");
        on_crash(&report);
    }));
}

#[cfg(test)]
mod tests {
    use super::redact;

    #[test]
    fn redacts_secrets() {
        let r = redact("GET /cb?code=abc123&state=x refresh_token=zzz end");
        assert!(!r.contains("abc123") && !r.contains("zzz"));
        assert!(r.contains("state=x"));
    }
}
