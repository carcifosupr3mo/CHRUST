//! Vita in background: area di notifica, chiusura nella tray, avvio con Windows e notifiche
//! di sistema (web e Google). Gira anche a finestra nascosta tramite `App::logic`.

use super::BrowserApp;
use crate::tray::{Tray, TrayEvent};
use engine::TabId;

/// Web app di chat/posta che non vanno mai sospese: devono poter ricevere messaggi e notificare.
const MESSAGING_HOSTS: [&str; 8] = [
    "web.whatsapp.com",
    "web.telegram.org",
    "discord.com",
    "www.messenger.com",
    "teams.microsoft.com",
    "teams.live.com",
    "app.slack.com",
    "mail.google.com",
];

/// Attesa massima delle fotografie delle pagine prima di uscire.
const QUIT_LIMIT: std::time::Duration = std::time::Duration::from_millis(500);

/// Passaggi di `ui()` forzati a finestra nascosta all'avvio con Windows, per creare le WebView.
const BOOT_HIDDEN_PASSES: u32 = 40;

#[derive(Default)]
pub(super) struct BgState {
    tray: Option<Tray>,
    /// Finestra nascosta nell'area di notifica (non solo ridotta a icona).
    in_tray: bool,
    /// "Esci" esplicito: la chiusura non va intercettata.
    quitting: bool,
    /// Uscita chiesta: si chiude quando le pagine aperte sono state fotografate, o a quest'ora.
    quit_by: Option<std::time::Instant>,
    boot_passes: u32,
    /// Scheda dell'ultima notifica di sistema, per aprirla al clic.
    last_notified: Option<TabId>,
    /// Host che hanno inviato notifiche in questa sessione: protetti dalla sospensione.
    pub(super) notify_hosts: Vec<String>,
    tray_hint_shown: bool,
}

impl BrowserApp {
    /// Crea l'icona nella tray (non in selftest) e sincronizza l'avvio automatico.
    pub(super) fn init_background(&mut self) {
        if self.test.is_some() || crate::is_secondary_window() {
            return;
        }
        let wake = self.ctx.clone();
        self.bg.tray = Tray::new(move || wake.request_repaint());
        if self.feat.settings.start_with_windows {
            // aggiorna il percorso dopo un'installazione in un'altra cartella
            let _ = crate::tray::set_autostart(true);
        }
    }

    /// `--background`: finestra creata invisibile, WebView create comunque.
    pub fn start_in_tray(&mut self) {
        self.bg.in_tray = true;
        self.bg.boot_passes = BOOT_HIDDEN_PASSES;
        self.bg.tray_hint_shown = true;
    }

    pub(super) fn messaging_whitelist(&self) -> impl Iterator<Item = String> + '_ {
        MESSAGING_HOSTS
            .iter()
            .map(|h| (*h).to_string())
            .chain(self.bg.notify_hosts.iter().cloned())
    }

    pub(super) fn window_hidden(&self) -> bool {
        self.bg.in_tray || self.was_minimized
    }

    /// Chiamato da `App::logic` a ogni passaggio, anche a finestra nascosta.
    pub(super) fn background_tick(&mut self, ctx: &egui::Context) {
        if self.bg.boot_passes > 0 {
            self.bg.boot_passes -= 1;
            // eframe mostra la finestra dopo il primo frame disegnato: resta nascosta
            if let Some(h) = self.hwnd {
                crate::winstyle::show_window(h, false);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            if self.bg.boot_passes == 0 {
                self.engine.set_window_hidden(true);
                // senza icona nell'area di notifica l'utente non potrebbe riaprire Chrust
                if !self.tray_ready() {
                    self.show_window(ctx);
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }

        // stato reale della finestra (l'input egui puo' restare indietro di un passaggio
        // dopo un ripristino dalla tray)
        let minimized = match self.hwnd {
            Some(h) => crate::winstyle::is_minimized(h),
            None => ctx.input(|i| i.viewport().minimized).unwrap_or(false),
        };
        if minimized != self.was_minimized && !self.bg.in_tray {
            self.was_minimized = minimized;
            self.engine.set_window_hidden(minimized);
            if minimized {
                crate::winstyle::trim_own_working_set();
            }
            self.cloud.send(crate::cloud::Cmd::Minimized(minimized));
        }

        // X della finestra / Alt+F4: nella tray, salvo "Esci" o tray assente
        if ctx.input(|i| i.viewport().close_requested()) && !self.bg.quitting && self.test.is_none()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.feat.settings.close_to_tray
                && self.tray_ready()
                && crate::webapps::current().is_none()
            {
                self.hide_to_tray(ctx);
            } else {
                self.quit(ctx);
            }
        }
        if let Some(limit) = self.bg.quit_by {
            if self.snapshots_done(limit) {
                self.bg.quit_by = None;
                self.save_session();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            }
        }

        let events: Vec<TrayEvent> = self
            .bg
            .tray
            .as_ref()
            .map(|t| t.rx.try_iter().collect())
            .unwrap_or_default();
        for ev in events {
            match ev {
                TrayEvent::Open => self.show_window(ctx),
                TrayEvent::Quit => self.quit(ctx),
                TrayEvent::NotificationClicked => {
                    self.show_window(ctx);
                    if let Some(tab) = self.bg.last_notified.take()
                        && self.model.tab(tab).is_some()
                    {
                        self.apply(ui::actions::Action::Activate(tab));
                        self.engine.click_notification(tab);
                    }
                }
            }
        }

        // seconda apertura di Chrust (menu Start, link esterno) mentre e' nella tray
        if self.bg.in_tray && !self.ext_urls.is_empty() {
            self.show_window(ctx);
        }
        if crate::winstyle::take_session_lock() {
            tracing::info!("sessione di Windows bloccata: archivio password chiuso");
            self.lib.session_locked();
        }
        self.drop_stale_login();
        // richiesta di permesso di una scheda chiusa o crashata: la barra non resta appesa
        if let Some((tab, _)) = &self.shell.permission_prompt
            && self.model.tab(*tab).is_none()
        {
            self.shell.permission_prompt = None;
        }
        // Claude lavora sulle pagine a schermo: a finestra nascosta non se ne creano
        if self.window_hidden() && self.agent_waiting() {
            self.show_window(ctx);
        }
        // schede aperte, chiuse o rinominate in un'altra finestra
        self.shared_tick(ctx);
        // a finestra nascosta `ui()` non gira: eventi WebView (notifiche), Google e gestione
        // risorse (ibernazione/trim delle schede) qui
        if self.window_hidden() && self.bg.boot_passes == 0 {
            self.session_flush(ctx);
            self.apply_engine_events();
            self.run_finished_tasks();
            self.poll_cloud();
            // appunti da svuotare e archivio da bloccare non aspettano che la finestra torni
            if let Some(n) = self.lib.timers(ctx) {
                self.shell.notice = Some(n);
            }
            if self.res.poll() {
                self.timeline_tick();
                self.engine.housekeeping();
                if self.test.is_none() {
                    self.run_policy();
                }
            }
        }
    }

    /// Icona presente nell'area di notifica (ritenta l'aggiunta se era fallita).
    fn tray_ready(&self) -> bool {
        self.bg.tray.as_ref().is_some_and(Tray::ensure_shown)
    }

    fn hide_to_tray(&mut self, ctx: &egui::Context) {
        if self.bg.in_tray {
            return;
        }
        self.bg.in_tray = true;
        self.snapshot_visible();
        self.save_session();
        match self.hwnd {
            Some(h) => crate::winstyle::show_window(h, false),
            None => ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false)),
        }
        self.engine.set_window_hidden(true);
        crate::winstyle::trim_own_working_set();
        self.cloud.send(crate::cloud::Cmd::Minimized(true));
        if !self.bg.tray_hint_shown {
            self.bg.tray_hint_shown = true;
            self.notify_system(
                "Chrust è ancora attivo",
                "Riceverai le notifiche qui. Clic sull'icona per riaprire, tasto destro per uscire.",
                None,
            );
        }
    }

    pub(super) fn show_window(&mut self, ctx: &egui::Context) {
        if self.bg.in_tray {
            self.bg.in_tray = false;
            self.bg.boot_passes = 0;
            self.cloud.send(crate::cloud::Cmd::Minimized(false));
        }
        match self.hwnd {
            Some(h) => crate::winstyle::show_window(h, true),
            None => ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true)),
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        self.was_minimized = false;
        self.engine.set_window_hidden(false);
        ctx.request_repaint();
    }

    /// Uscita vera (menu "Esci" o tray).
    pub(super) fn quit(&mut self, ctx: &egui::Context) {
        if self.bg.quit_by.is_some() {
            return;
        }
        self.bg.quitting = true;
        self.claude_quit();
        self.note_flush();
        self.projects_sync();
        self.snapshot_visible();
        self.save_session();
        self.bg.quit_by = Some(std::time::Instant::now() + QUIT_LIMIT);
        ctx.request_repaint();
    }

    /// Notifica di sistema se c'e' la tray, altrimenti avviso nella finestra.
    pub(super) fn notify_system(&mut self, title: &str, body: &str, tab: Option<TabId>) {
        if let Some(app) = crate::webapps::current() {
            let done = self.answer();
            let clicked = move || {
                done(Box::new(move |a: &mut Self| {
                    let ctx = a.ctx.clone();
                    a.show_window(&ctx);
                    if let Some(t) = tab {
                        a.engine.click_notification(t);
                    }
                }));
            };
            if let Err(e) = crate::webapps::toast(&app.id, title, body, clicked) {
                tracing::warn!("notifica dell'app non mostrata: {e}");
                self.shell.notice = Some(format!("{title}: {body}"));
            }
            return;
        }
        match &self.bg.tray {
            Some(t) if t.ensure_shown() => {
                t.notify(title, body);
                if tab.is_some() {
                    self.bg.last_notified = tab;
                }
            }
            _ => self.shell.notice = Some(format!("{title}: {body}")),
        }
    }

    /// Avviso generico (Google, sync): nella finestra se visibile, altrimenti di sistema.
    pub(super) fn notify_toast(&mut self, msg: String) {
        if self.window_hidden() && self.bg.tray.is_some() {
            self.notify_system(common::APP_NAME, &msg, None);
        } else {
            self.shell.notice = Some(msg);
        }
    }

    /// Notifica di una pagina web (WhatsApp, Telegram...).
    pub(super) fn on_web_notification(
        &mut self,
        tab: TabId,
        origin: &str,
        title: &str,
        body: &str,
    ) {
        if !self.feat.settings.notifications {
            return;
        }
        let host = crate::features::host_of(origin);
        // il sito che notifica resta sveglio (niente ibernazione), con un tetto alla lista
        if !host.is_empty()
            && !self.bg.notify_hosts.contains(&host)
            && self.bg.notify_hosts.len() < 64
        {
            self.bg.notify_hosts.push(host.clone());
            self.apply_resource_settings();
        }
        // testo della pagina: niente a capo/controlli; il sito si firma con l'host reale,
        // non con il titolo (che la pagina potrebbe falsificare)
        let clean = |s: &str| -> String {
            s.chars()
                .map(|ch| if ch.is_control() { ' ' } else { ch })
                .collect::<String>()
                .trim()
                .to_string()
        };
        let site = host.strip_prefix("www.").unwrap_or(&host).to_string();
        let title = clean(title);
        let heading = if title.is_empty() {
            site
        } else {
            format!("{title} · {site}")
        };
        self.notify_system(&heading, &clean(body), Some(tab));
    }

    /// Interruttore "Avvia con Windows".
    pub(super) fn set_start_with_windows(&mut self, on: bool) {
        match crate::tray::set_autostart(on) {
            Ok(()) => {
                self.feat.settings.start_with_windows = on;
                self.shell.notice = Some(if on {
                    "Chrust partirà con Windows, nascosto nell'area di notifica".into()
                } else {
                    "Avvio con Windows disattivato".into()
                });
            }
            Err(e) => {
                self.shell.notice = Some(format!("Avvio con Windows non modificato: {e}"));
            }
        }
    }
}
