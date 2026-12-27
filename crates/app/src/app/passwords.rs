//! "Vuoi importare le tue password?": installazione di RustPass e importazione nell'archivio di
//! Chrust. Le password non restano in memoria tra l'anteprima e la conferma: il file si rilegge.

use super::BrowserApp;
use crate::rustpass_setup::{self as setup, Offer, Places};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use ui::Action;
use ui::password_setup::RustPassState;
use ui::shell::InfoBar;

#[derive(Default)]
pub(crate) struct Passwords {
    cancel: Arc<AtomicBool>,
    /// Byte scaricati e totali.
    progress: Arc<(AtomicU64, AtomicU64)>,
    busy: bool,
    /// RustPass piu' nuovo di quello installato.
    news: Option<Offer>,
}

impl BrowserApp {
    /// Stato di RustPass come lo vede la schermata.
    pub(super) fn passwords_refresh(&mut self) {
        if self.passwords.busy {
            return;
        }
        self.shell.passwords.rustpass = match Places::find().and_then(|p| p.installed()) {
            Some(version) => RustPassState::Ready {
                version,
                update: self.passwords.news.as_ref().map(|o| o.version.clone()),
            },
            None => RustPassState::Missing,
        };
    }

    pub(super) fn passwords_command(&mut self, name: &str, arg: &str) {
        match name {
            "pw_setup" => {
                self.shell.passwords = Default::default();
                self.passwords_refresh();
                self.shell.onboarding.open_passwords();
            }
            "pw_install" => self.rustpass_install(),
            "pw_update" => {
                self.shell.close_info_bar("rustpass_news");
                self.passwords_command("pw_setup", "");
                self.rustpass_install();
            }
            "pw_cancel" => self.passwords.cancel.store(true, Relaxed),
            "pw_open" => {
                let opened = Places::find().map(|p| setup::open(&p));
                if let Some(Err(e)) = opened {
                    self.shell.passwords.rustpass = RustPassState::Failed(format!("{e:#}"));
                }
            }
            "pw_pick" => {
                let hwnd = self.hwnd.unwrap_or(0);
                let types = [("File CSV (*.csv)", "*.csv"), ("Tutti i file", "*.*")];
                if let Some(p) =
                    crate::dialogs::open_file(hwnd, "Scegli il file CSV con le password", &types)
                {
                    self.passwords_file(&p);
                }
            }
            "pw_file" => self.passwords_file(Path::new(arg)),
            "pw_import" => {
                let v = &mut self.shell.passwords;
                if v.preview.take().is_none() {
                    return;
                }
                v.error.clear();
                match self.lib.csv_import() {
                    Ok((n, complete)) => {
                        v.imported = Some(n);
                        v.can_delete = complete;
                        v.keeps = !complete;
                    }
                    Err(e) => v.error = format!("Importazione non riuscita: {e}"),
                }
            }
            "pw_delete" => {
                let v = &mut self.shell.passwords;
                if std::mem::take(&mut v.can_delete) {
                    v.note = match self.lib.csv_delete() {
                        Ok(()) => "File CSV eliminato.".into(),
                        Err(e) => e,
                    };
                }
            }
            "pw_keep" => {
                let v = &mut self.shell.passwords;
                v.can_delete = false;
                v.note = "Il file CSV e' ancora li', in chiaro: eliminalo appena puoi.".into();
                self.lib.csv_forget();
            }
            "pw_drop" => {
                self.shell.passwords = Default::default();
                self.lib.csv_forget();
                self.passwords_refresh();
            }
            _ => {}
        }
    }

    fn passwords_file(&mut self, path: &Path) {
        let v = &mut self.shell.passwords;
        (v.preview, v.imported) = (None, None);
        match self.lib.csv_preview(path) {
            Ok(p) => {
                v.error.clear();
                v.preview = Some(p);
            }
            Err(e) => v.error = format!("Questo file non si puo' importare: {e}"),
        }
    }

    fn rustpass_install(&mut self) {
        let Some(places) = Places::find().filter(|_| !self.passwords.busy) else {
            return;
        };
        self.passwords.busy = true;
        self.passwords.cancel.store(false, Relaxed);
        self.passwords.progress = Default::default();
        let (cancel, progress) = (
            self.passwords.cancel.clone(),
            self.passwords.progress.clone(),
        );
        self.shell.passwords.rustpass =
            RustPassState::Working("Cerco RustPass su GitHub...".into(), Some(0.0));
        let (ep, keys) = self.updater.source();
        let ctx = self.ctx.clone();
        let work = move || -> anyhow::Result<Result<PathBuf, String>> {
            let offer = setup::find(&ep, &keys)?;
            setup::install(&places, &keys, &offer, &cancel, |done, total| {
                progress.0.store(done, Relaxed);
                progress.1.store(total, Relaxed);
                ctx.request_repaint();
            })?;
            Ok(setup::export_extension(&places).map_err(|e| format!("{e:#}")))
        };
        self.later("rustpass-installa", work, |app, r| {
            app.passwords.busy = false;
            match r {
                Ok(extension) => {
                    app.passwords.news = None;
                    app.passwords_refresh();
                    if let Err(e) = extension.and_then(|dir| app.rustpass_extension(&dir)) {
                        app.shell.notice = Some(format!(
                            "RustPass e' installato, ma l'estensione non si e' aggiunta: {e}"
                        ));
                    }
                }
                Err(e) => {
                    tracing::warn!("RustPass non installato: {e:#}");
                    app.shell.passwords.rustpass = RustPassState::Failed(format!("{e:#}"));
                }
            }
        });
    }

    /// Aggiunge a Chrust l'estensione di RustPass, attiva dappertutto: la persona ha appena detto
    /// di volerlo usare qui.
    fn rustpass_extension(&mut self, dir: &Path) -> Result<(), String> {
        if !self.feat.settings.extensions || !self.engine.extensions_on() {
            return Err("in Chrust le estensioni sono spente".into());
        }
        let m = extensions::read(dir)?;
        if m.key_id.as_deref() != Some(crate::rustpass_link::EXTENSION_ID) {
            return Err("non e' quella di RustPass".into());
        }
        self.extension_review(dir);
        if self.exts.review.is_none() {
            return Err(std::mem::take(&mut self.exts.error));
        }
        let all: serde_json::Map<_, _> = self
            .ext_profiles()
            .into_iter()
            .map(|(id, _)| (format!("in:{id}"), json!("true")))
            .collect();
        self.extension_install(&all.into());
        Ok(())
    }

    /// Chrust e' aggiornato: anche RustPass? Si dice soltanto; lo installa la persona.
    pub(crate) fn rustpass_news(&mut self) {
        let Some(places) = Places::find().filter(|p| !self.passwords.busy && p.exe().is_file())
        else {
            return;
        };
        let (ep, keys) = self.updater.source();
        self.later(
            "rustpass-novita",
            move || setup::news(&places, &ep, &keys),
            |app, r| match r {
                Ok(Some(offer)) => {
                    app.passwords.news = Some(offer);
                    app.passwords_refresh();
                    app.shell.info_bar(InfoBar::new(
                        "rustpass_news",
                        "C'e' una versione nuova di RustPass.",
                        &[("Aggiorna", Action::cmd("pw_update", ""))],
                    ));
                }
                Ok(None) => {}
                Err(e) => tracing::info!("novita' di RustPass: {e:#}"),
            },
        );
    }

    pub(super) fn passwords_tick(&mut self) {
        if !self.passwords.busy {
            return;
        }
        let (done, total) = &*self.passwords.progress;
        let (done, total) = (done.load(Relaxed), total.load(Relaxed));
        if total > 0 {
            let text = if done < total {
                "Scarico RustPass..."
            } else {
                "Controllo e installo..."
            };
            let part = done as f32 / total as f32;
            self.shell.passwords.rustpass = RustPassState::Working(text.into(), Some(part));
        }
    }
}
