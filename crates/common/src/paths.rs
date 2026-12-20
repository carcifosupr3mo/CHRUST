//! Data paths under `%LOCALAPPDATA%\Chrust\` (never next to the executable).

use crate::{APP_NAME, Error, Result};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppPaths {
    root: PathBuf,
}

impl AppPaths {
    /// Standard location: `%LOCALAPPDATA%\Chrust`.
    pub fn standard() -> Result<Self> {
        let dirs = directories::BaseDirs::new().ok_or(Error::NoProjectDirs)?;
        Ok(Self {
            root: dirs.data_local_dir().join(APP_NAME),
        })
    }

    /// Custom root (self-test uses an isolated temp profile).
    pub fn with_root(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn profile_dir(&self, workspace: &str) -> PathBuf {
        self.root.join("profiles").join(workspace)
    }
    pub fn db(&self) -> PathBuf {
        self.root.join("Chrust.db")
    }
    pub fn vault(&self) -> PathBuf {
        self.root.join("vault.bin")
    }
    pub fn theme(&self) -> PathBuf {
        self.root.join("theme.toml")
    }
    pub fn settings(&self) -> PathBuf {
        self.root.join("settings.toml")
    }
    pub fn userscripts(&self) -> PathBuf {
        self.root.join("userscripts")
    }
    pub fn usercss(&self) -> PathBuf {
        self.root.join("usercss")
    }
    pub fn filters(&self) -> PathBuf {
        self.root.join("filters")
    }
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }
    pub fn wallpapers(&self) -> PathBuf {
        self.root.join("wallpapers")
    }
    pub fn thumbnails(&self) -> PathBuf {
        self.root.join("thumbnails")
    }

    /// Create the directory skeleton.
    pub fn ensure(&self) -> Result<()> {
        for d in [
            self.root.clone(),
            self.root.join("profiles"),
            self.userscripts(),
            self.usercss(),
            self.filters(),
            self.logs(),
            self.thumbnails(),
            self.wallpapers(),
        ] {
            std::fs::create_dir_all(&d).map_err(|e| Error::io(&d, e))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_and_ensure() {
        let tmp = std::env::temp_dir().join(format!("chrust-paths-{}", std::process::id()));
        let p = AppPaths::with_root(&tmp);
        p.ensure().unwrap();
        assert!(p.logs().is_dir());
        assert!(p.profile_dir("Personale").ends_with("Personale"));
        assert_eq!(p.db().file_name().unwrap(), "Chrust.db");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
