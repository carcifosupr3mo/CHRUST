//! Pagina `chrust://health`: controlli, riparazioni fatte e rapporto da leggere e condividere.

use super::BrowserApp;
use crate::health::{self, Check, State};
use ui::Action;
use ui::model::Tool;
use ui::sheet::{Button, Card, Part, Row, Sheet, Tone};

#[derive(Default)]
pub(crate) struct Health {
    pub(crate) checks: Vec<Check>,
    running: bool,
    shown: bool,
}

impl BrowserApp {
    /// All'avvio: se qualcosa e' stato riparato, si dice.
    pub(super) fn health_started(&mut self) {
        let done = health::fixed();
        if done.is_empty() {
            return;
        }
        let what: Vec<String> = done
            .iter()
            .map(|f| format!("{} ({})", f.what, f.how))
            .collect();
        self.shell.info_bar(ui::shell::InfoBar::new(
            "health_fixed",
            &format!(
                "Chrust ha trovato dei file rovinati e li ha sistemati. {}.",
                what.join("; ")
            ),
            &[("Dettagli", Action::OpenPage(Tool::Health.page()))],
        ));
    }

    /// L'avvio e' andato bene: si aggiornano le copie buone, su un thread.
    pub(super) fn health_remember(&mut self) {
        let paths = self.paths.clone();
        self.later("copie-buone", move || health::remember(&paths), |_, ()| {});
    }

    pub(super) fn health_command(&mut self, name: &str, _arg: &str) {
        match name {
            "health_check" => self.health_run(),
            "health_repair" => {
                if let Err(e) = health::ask_repair(&self.paths) {
                    self.shell.notice = Some(format!("Riparazione non preparata: {e}"));
                    return;
                }
                self.apply(Action::cmd("restart_normal", ""));
            }
            "health_report" => self.health.shown = !self.health.shown,
            "health_copy" => {
                let text = self.health_report();
                self.apply(Action::CopyText(text));
                self.shell.notice = Some("Rapporto copiato".into());
            }
            "health_save" => {
                let owner = self.hwnd.unwrap_or_default();
                let choice = crate::dialogs::save_file(
                    owner,
                    "Salva il rapporto",
                    std::path::Path::new("rapporto-chrust.txt"),
                );
                if let Some(p) = choice {
                    let done = std::fs::write(&p, self.health_report());
                    self.shell.notice = Some(match done {
                        Ok(()) => "Rapporto salvato".into(),
                        Err(e) => format!("Rapporto non salvato: {e}"),
                    });
                }
            }
            _ => {}
        }
        self.tool_changed(Tool::Health);
    }

    pub(crate) fn health_run(&mut self) {
        if self.health.running {
            return;
        }
        self.health.running = true;
        let (paths, filters) = (self.paths.clone(), self.feat.filters_ready());
        self.later(
            "autodiagnosi",
            move || health::examine(&paths, filters),
            |app, checks| {
                app.health.checks = checks;
                app.health.running = false;
                app.tool_changed(Tool::Health);
            },
        );
    }

    pub(crate) fn health_report(&self) -> String {
        health::report(&self.health.checks, &self.feat.settings, self.res.ram_gb)
    }

    pub(super) fn health_sheet(&mut self) -> Sheet {
        let list = &self.health.checks;
        let bad = list.iter().filter(|c| c.state == State::Bad).count();
        let warn = list.iter().filter(|c| c.state == State::Warn).count();
        let summary = if self.health.running {
            (Tone::Dim, "Controllo in corso...".to_string())
        } else if bad > 0 {
            (Tone::Bad, format!("Problemi trovati: {bad}"))
        } else if warn > 0 {
            (
                Tone::Warn,
                format!("Funziona tutto. Da tenere d'occhio: {warn}"),
            )
        } else {
            (Tone::Good, "Funziona tutto".to_string())
        };
        let mut first = Card::new("Stato di Chrust", "").with(Part::Lines(vec![summary]));
        for c in list {
            let badge = match c.state {
                State::Good => (Tone::Good, "bene".to_string()),
                State::Warn => (Tone::Warn, "attenzione".to_string()),
                State::Bad => (Tone::Bad, "problema".to_string()),
            };
            first = first.row(Row {
                label: c.name.clone(),
                hint: c.text.clone(),
                badge: Some(badge),
                ..Default::default()
            });
        }
        let mut buttons = vec![Button::cmd("Controlla di nuovo", "health_check", "")];
        if list.iter().any(|c| c.repair) {
            buttons.insert(
                0,
                Button::cmd("Ripara e riavvia", "health_repair", "")
                    .primary()
                    .confirm("Chrust si chiude, mette da parte i file rovinati, rimette le copie buone e si riapre con le tue schede. Continuare?"),
            );
        }
        let mut cards = vec![first.with(Part::Buttons(buttons))];
        let done = health::fixed();
        if !done.is_empty() {
            let mut card = Card::new(
                "Sistemato in questo avvio",
                "I file rovinati restano da parte nella cartella dei dati, in backup\\riparazioni",
            );
            for f in done {
                card = card.row(Row {
                    label: f.what,
                    hint: f.how,
                    ..Default::default()
                });
            }
            cards.push(card);
        }
        let mut card = Card::new(
            "Rapporto",
            "Versioni, esiti e interruttori: nessun indirizzo, password, nome o percorso. Leggilo prima di condividerlo.",
        );
        if self.health.shown {
            let lines = self
                .health_report()
                .lines()
                .map(|l| (Tone::Plain, l.to_string()))
                .collect();
            card = card.with(Part::Lines(lines));
        }
        let label = if self.health.shown {
            "Nascondi"
        } else {
            "Leggi il rapporto"
        };
        cards.push(card.with(Part::Buttons(vec![
            Button::cmd(label, "health_report", ""),
            Button::cmd("Copia", "health_copy", ""),
            Button::cmd("Salva in un file", "health_save", ""),
        ])));
        Sheet {
            intro: "Chrust controlla i suoi file a ogni avvio e ripara quelli rovinati, tenendo sempre da parte l'originale.".into(),
            cards,
        }
    }
}
