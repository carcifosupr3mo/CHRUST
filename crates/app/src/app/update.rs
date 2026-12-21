//! Collegamento tra l'updater (thread di rete) e il popup "Aggiornamento disponibile".

use super::BrowserApp;
use crate::updater::{Msg, Release, Staged};
use ui::shell::UpdateView;

#[derive(Default)]
pub(crate) struct UpdateState {
    /// Ultima release piu' nuova trovata.
    pub(crate) release: Option<Release>,
    /// "Piu' tardi": niente popup automatici fino al prossimo avvio.
    pub(crate) snoozed: bool,
    /// Solo selftest: file scaricato e verificato (non viene installato).
    pub(crate) staged: Option<Staged>,
}

impl BrowserApp {
    pub(super) fn poll_updates(&mut self, ctx: &egui::Context) {
        while let Some(msg) = self.updater.try_recv() {
            match msg {
                Msg::Available {
                    release: rel,
                    manual,
                } => {
                    // una versione gia' annullata perche' non si avviava torna solo su richiesta
                    let bad = crate::update_guard::is_blocked(&self.paths, &rel.version);
                    let show = !self.upd.snoozed && (manual || !bad);
                    self.upd.release = Some(rel.clone());
                    // nessun popup sopra un download gia' in corso o se l'utente ha detto "piu' tardi"
                    #[cfg(feature = "update-test")]
                    if show && std::env::var_os("CHRUST_TEST_RELEASES").is_some() {
                        self.apply(ui::actions::Action::UpdateInstall);
                        continue;
                    }
                    if show && !self.updater.downloading {
                        self.shell.update = Some(UpdateView::Available {
                            version: rel.version,
                            notes: rel.notes,
                        });
                    }
                }
                Msg::UpToDate { manual } => {
                    if manual {
                        self.shell.notice = Some(format!(
                            "Chrust e' aggiornato (versione {})",
                            crate::install::VERSION
                        ));
                    }
                }
                Msg::CheckFailed { manual, error } => {
                    if manual {
                        self.shell.notice =
                            Some(format!("Controllo aggiornamenti non riuscito: {error}"));
                    }
                }
                Msg::Progress { done, total } => {
                    if let Some(UpdateView::Downloading { version, .. }) = &self.shell.update {
                        self.shell.update = Some(UpdateView::Downloading {
                            version: version.clone(),
                            done,
                            total,
                        });
                    }
                }
                Msg::DownloadFailed(e) => {
                    tracing::warn!("aggiornamento rifiutato: {e}");
                    let cancelled = e.contains("annullato");
                    self.shell.update = (!cancelled).then_some(UpdateView::Failed { message: e });
                    if cancelled {
                        self.shell.notice = Some("Aggiornamento annullato".into());
                    }
                }
                Msg::Downloaded(staged) => self.install_update(ctx, staged),
            }
        }
    }

    fn install_update(&mut self, ctx: &egui::Context, staged: Staged) {
        let version = staged.version.clone();
        if self.test.is_some() {
            // il selftest verifica download e SHA-256 ma non sostituisce l'eseguibile
            self.shell.update = Some(UpdateView::Restarting { version });
            self.upd.staged = Some(staged);
            return;
        }
        self.save_session();
        self.shell.update = Some(UpdateView::Restarting {
            version: version.clone(),
        });
        let guarded = self.feat.settings.update_guard;
        match crate::updater::install_and_relaunch(&staged, &self.paths, guarded) {
            Ok(()) => {
                tracing::info!("aggiornamento a {version}: riavvio");
                self.quit(ctx);
            }
            Err(e) => {
                let _ = std::fs::remove_file(&staged.path);
                self.shell.update = Some(UpdateView::Failed {
                    message: format!("{e:#}"),
                });
            }
        }
    }

    pub(super) fn update_action(&mut self, action: &ui::actions::Action) {
        use ui::actions::Action;
        match action {
            Action::UpdateInstall => {
                let Some(rel) = self.upd.release.clone() else {
                    self.shell.update = None;
                    return;
                };
                let exe = match std::env::current_exe() {
                    Ok(p) => p,
                    Err(e) => {
                        self.shell.update = Some(UpdateView::Failed {
                            message: e.to_string(),
                        });
                        return;
                    }
                };
                self.shell.update = Some(UpdateView::Downloading {
                    version: rel.version.clone(),
                    done: 0,
                    total: rel.size,
                });
                self.updater.download(rel, exe);
            }
            Action::UpdateLater => {
                self.upd.snoozed = true;
                self.shell.update = None;
            }
            Action::UpdateCancel => {
                self.updater.cancel();
                self.shell.update = None;
            }
            Action::UpdateCheckNow => {
                self.upd.snoozed = false;
                self.shell.notice = Some("Ricerca aggiornamenti...".into());
                self.updater.check_now();
            }
            _ => {}
        }
    }

    /// Avvio dopo un aggiornamento: riapre le schede anche se all'avvio e' impostata un'altra
    /// pagina, e lo comunica.
    pub fn after_update(&mut self) {
        self.reopen_everything();
        self.shell.notice = Some(format!(
            "Chrust aggiornato alla versione {}",
            crate::install::VERSION
        ));
    }

    /// Avvio dopo un aggiornamento annullato: tutto com'era, con la spiegazione.
    pub fn after_failed_update(&mut self, version: &str) {
        self.reopen_everything();
        self.shell.update = Some(UpdateView::Failed {
            message: format!(
                "La versione {version} non si e' avviata correttamente. Ho ripristinato la {} \
                 con schede, impostazioni e dati di prima. Non te la riproporro' da sola: puoi \
                 riprovare da Impostazioni, Cerca aggiornamenti.",
                crate::install::VERSION
            ),
        });
    }

    fn reopen_everything(&mut self) {
        if self.feat.settings.startup != "restore" {
            let blank_only = self.model.tabs.len() == 1
                && self
                    .model
                    .tabs
                    .first()
                    .is_some_and(|t| t.url == super::NEWTAB_URL);
            if blank_only && let Some(id) = self.model.tabs.first().map(|t| t.id) {
                self.model.close(id);
            }
            // dopo un aggiornamento si ritrova tutto: anche le schede del workspace in uso
            self.restore_session(true, false);
            if self.model.tabs.is_empty() {
                self.model.open(super::NEWTAB_URL, false);
            }
        }
    }
}
