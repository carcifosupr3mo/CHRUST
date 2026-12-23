use crate::actions::Action;
use crate::pages::format_time;
use crate::theme::Palette as Colors;
use crate::widgets;
use egui::{Key, RichText, TextEdit};

mod panel;
pub use panel::{PanelCmd, PanelCtx};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AccountState {
    #[default]
    NotConfigured,
    Disconnected,
    Connecting,
    Connected,
    Reconnect,
}

#[derive(Debug, Clone, Default)]
pub struct ThreadItem {
    pub id: String,
    pub from: String,
    pub subject: String,
    pub snippet: String,
    pub date_ms: i64,
    pub unread: bool,
    pub url: String,
}

#[derive(Debug, Clone, Default)]
pub struct EventItem {
    pub summary: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub all_day: bool,
    pub meet_url: Option<String>,
    pub link: String,
}

#[derive(Debug, Clone, Default)]
pub struct FileItem {
    pub name: String,
    pub link: String,
    pub mime: String,
}

#[derive(Debug, Clone, Default)]
pub struct TaskItem {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, Default)]
pub struct TaskListItem {
    pub id: String,
    pub title: String,
    pub tasks: Vec<TaskItem>,
}

#[derive(Debug, Clone, Default)]
pub struct DeviceItem {
    pub name: String,
    pub tabs: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default)]
pub struct GoogleView {
    pub state: AccountState,
    pub email: String,
    pub error: Option<String>,
    pub unread: u32,
    pub threads: Vec<ThreadItem>,
    pub events: Vec<EventItem>,
    pub drive: Vec<FileItem>,
    pub task_lists: Vec<TaskListItem>,
    pub note: String,
    pub note_revision: u64,
    pub client_id: String,
    pub sync_enabled: bool,
    pub sync_status: String,
    pub devices: Vec<DeviceItem>,
    pub tz_offset_min: i32,
    pub now_ms: i64,
    /// Login Google fatto nel browser (cookie di sessione del workspace), senza OAuth.
    pub web_signed_in: bool,
    pub web_name: String,
    pub web_email: String,
    /// Mail non lette lette dal feed Gmail (None = non ancora note).
    pub web_unread: Option<u32>,
    /// (mittente, oggetto) delle ultime mail non lette.
    pub web_mail: Vec<(String, String)>,
}

impl GoogleView {
    /// Account da mostrare: quello OAuth se collegato, altrimenti quello della sessione web.
    pub fn account_email(&self) -> &str {
        if !self.email.is_empty() {
            &self.email
        } else {
            &self.web_email
        }
    }

    /// Nome visualizzato: nome web, altrimenti la parte locale dell'email.
    pub fn account_label(&self) -> String {
        if !self.web_name.is_empty() {
            return self.web_name.clone();
        }
        let e = self.account_email();
        if e.is_empty() {
            return if self.web_signed_in {
                "Account Google attivo".to_string()
            } else {
                String::new()
            };
        }
        e.split('@').next().unwrap_or("").replace(['.', '_'], " ")
    }

    /// Vero se c'e' un account Google utilizzabile (login web o OAuth).
    pub fn is_linked(&self) -> bool {
        self.web_signed_in || self.state == AccountState::Connected
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Section {
    #[default]
    Gmail,
    Calendar,
    Drive,
    Tasks,
}

#[derive(Default)]
pub struct GoogleState {
    section: Section,
    drive_query: String,
    task_text: String,
    note_text: String,
    panel_query: String,
    note_seen_revision: u64,
    client_id: String,
    client_secret: String,
    sync_master: String,
}

fn open(actions: &mut Vec<Action>, url: &str) {
    let lower = url.trim().to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return;
    }
    actions.push(Action::Navigate {
        input: url.to_string(),
        new_tab: true,
        split: false,
    });
}

impl GoogleState {
    fn drive(&mut self, ui: &mut egui::Ui, v: &GoogleView, c: &Colors, actions: &mut Vec<Action>) {
        let r = ui.add(
            TextEdit::singleline(&mut self.drive_query)
                .hint_text("Cerca nei file")
                .desired_width(f32::INFINITY),
        );
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            actions.push(Action::DriveSearch(self.drive_query.clone()));
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            for f in &v.drive {
                if ui
                    .add(egui::Button::new(RichText::new(&f.name).color(c.text)).frame(false))
                    .on_hover_text(&f.mime)
                    .clicked()
                {
                    open(actions, &f.link);
                }
            }
        });
    }

    fn tasks(&mut self, ui: &mut egui::Ui, v: &GoogleView, actions: &mut Vec<Action>) {
        for list in &v.task_lists {
            ui.label(RichText::new(&list.title).strong());
            for t in &list.tasks {
                ui.horizontal(|ui| {
                    if ui.small_button("Fatto").clicked() {
                        actions.push(Action::TaskComplete {
                            list: list.id.clone(),
                            task: t.id.clone(),
                        });
                    }
                    ui.label(&t.title);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Elimina").clicked() {
                            actions.push(Action::TaskDelete {
                                list: list.id.clone(),
                                task: t.id.clone(),
                            });
                        }
                    });
                });
            }
        }
        if let Some(first) = v.task_lists.first() {
            ui.horizontal(|ui| {
                let r = ui.add(
                    TextEdit::singleline(&mut self.task_text)
                        .hint_text("Nuova attivita")
                        .desired_width(160.0),
                );
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if (ui.button("Aggiungi").clicked() || enter) && !self.task_text.trim().is_empty() {
                    actions.push(Action::TaskAdd {
                        list: first.id.clone(),
                        title: std::mem::take(&mut self.task_text),
                    });
                }
            });
        }
    }

    /// Pagina `chrust://google`: collegamento dell'account e sincronizzazione.
    pub fn account_page(
        &mut self,
        ui: &mut egui::Ui,
        v: &GoogleView,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        if self.client_id.is_empty() && !v.client_id.is_empty() {
            self.client_id.clone_from(&v.client_id);
        }
        let state = match v.state {
            AccountState::NotConfigured => "non configurato",
            AccountState::Disconnected => "non collegato",
            AccountState::Connecting => "autorizzazione in corso",
            AccountState::Connected => "collegato",
            AccountState::Reconnect => "da ricollegare",
        };
        let col = match v.state {
            AccountState::Connected => c.ok(),
            AccountState::Connecting | AccountState::Reconnect => c.accent,
            _ => c.text_dim,
        };
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(760.0));
            web_account_card(ui, v, c, actions);
            widgets::card(ui, c, |ui| {
                egui::CollapsingHeader::new(
                    RichText::new("Opzioni avanzate sviluppatori (Sync API OAuth proprio)")
                        .size(12.5)
                        .color(c.text_dim),
                )
                .default_open(false)
                .show(ui, |ui| {
                    widgets::row(
                        ui,
                        c,
                        if v.email.is_empty() {
                            "Nessun account API collegato"
                        } else {
                            &v.email
                        },
                        v.error.as_deref(),
                        |ui| widgets::badge(ui, state, col, col.gamma_multiply(0.16)),
                    );
                    ui.add_space(6.0);
                    for step in [
                        "1. console.cloud.google.com: crea un progetto (gratuito).",
                        "2. Abilita Gmail API, Google Calendar API, Google Drive API, Google Tasks API.",
                        "3. Schermata di consenso OAuth: tipo Esterno, aggiungi la tua email come utente di test e gli scope richiesti.",
                        "4. Stato di pubblicazione: In produzione, per evitare la scadenza dei token dopo 7 giorni.",
                        "5. Credenziali: ID client OAuth di tipo App desktop; copia Client ID e Client Secret qui sotto.",
                        "6. Al primo accesso: App non verificata, Avanzate, Vai a Chrust (non sicura).",
                    ] {
                        ui.label(RichText::new(step).size(12.5).color(c.text_dim));
                    }
                    if ui.link("Apri Google Cloud Console").clicked() {
                        open(actions, "https://console.cloud.google.com/");
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new("Client ID").size(12.0).color(c.text_dim));
                    widgets::text_field(ui, c, &mut self.client_id, "", 440.0, false);
                    ui.add_space(4.0);
                    ui.label(RichText::new("Client Secret").size(12.0).color(c.text_dim));
                    widgets::password_field(ui, c, &mut self.client_secret, "", 440.0);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let ok = !self.client_id.trim().is_empty()
                            && !self.client_secret.trim().is_empty();
                        ui.add_enabled_ui(ok, |ui| {
                            if widgets::primary_button(ui, c, "Collega").clicked() {
                                actions.push(Action::GoogleConnect {
                                    client_id: self.client_id.trim().to_string(),
                                    client_secret: std::mem::take(&mut self.client_secret)
                                        .trim()
                                        .to_string(),
                                });
                            }
                        });
                        ui.add_enabled_ui(
                            matches!(v.state, AccountState::Connected | AccountState::Reconnect),
                            |ui| {
                                if widgets::secondary_button(ui, c, "Revoca e scollega").clicked() {
                                    actions.push(Action::GoogleDisconnect);
                                }
                            },
                        );
                    });
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("Sincronizzazione tra PC")
                            .strong()
                            .color(c.text),
                    );
                    let st = if v.sync_status.is_empty() {
                        "non attiva"
                    } else {
                        &v.sync_status
                    };
                    ui.label(RichText::new(format!("Stato: {st}")).size(12.5).color(c.text));
                    ui.add_space(6.0);
                    if v.sync_enabled {
                        ui.horizontal(|ui| {
                            if widgets::primary_button(ui, c, "Sincronizza ora").clicked() {
                                actions.push(Action::SyncNow);
                            }
                            if widgets::secondary_button(ui, c, "Disattiva").clicked() {
                                actions.push(Action::SyncDisable);
                            }
                        });
                    } else {
                        widgets::password_field(
                            ui,
                            c,
                            &mut self.sync_master,
                            "Password principale dell'archivio",
                            320.0,
                        );
                        ui.add_space(6.0);
                        let ok = v.state == AccountState::Connected
                            && common::settings::sync_password_ok(&self.sync_master);
                        ui.add_enabled_ui(ok, |ui| {
                            if widgets::primary_button(ui, c, "Attiva sincronizzazione").clicked() {
                                actions
                                    .push(Action::SyncEnable(std::mem::take(&mut self.sync_master)));
                            }
                        });
                    }
                });
            });
            if !v.devices.is_empty() {
                widgets::card(ui, c, |ui| {
                    widgets::card_title(ui, c, "Schede su altri PC", None);
                    for d in &v.devices {
                        ui.label(RichText::new(&d.name).strong().color(c.text));
                        for (title, url) in &d.tabs {
                            ui.horizontal(|ui| {
                                ui.add_space(12.0);
                                if ui
                                    .add(
                                        egui::Button::new(if title.is_empty() { url } else { title })
                                            .frame(false),
                                    )
                                    .on_hover_text(url)
                                    .clicked()
                                {
                                    open(actions, url);
                                }
                            });
                        }
                    }
                });
            }
        });
    }
}

/// Scheda in cima alle pagine Google: account collegato (login web) oppure "Accedi con Google".
pub fn web_account_card(ui: &mut egui::Ui, v: &GoogleView, c: &Colors, actions: &mut Vec<Action>) {
    if !v.is_linked() {
        widgets::card(ui, c, |ui| {
            widgets::card_title(
                ui,
                c,
                "Accedi a Google",
                Some(
                    "Accedi normalmente come su Chrome: il browser si collega subito al tuo account, senza nessuna configurazione.",
                ),
            );
            if widgets::primary_button(ui, c, "Accedi con Google").clicked() {
                open(actions, "https://accounts.google.com");
            }
        });
        return;
    }
    let ok = c.ok();
    egui::Frame::new()
        .fill(ok.gamma_multiply(if c.dark { 0.14 } else { 0.10 }))
        .stroke(egui::Stroke::new(1.0, ok.gamma_multiply(0.55)))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let label = v.account_label();
                let (r, _) = ui.allocate_exact_size(egui::Vec2::splat(46.0), egui::Sense::hover());
                crate::shell::avatar(ui.painter(), r.center(), 21.0, &label);
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    widgets::badge(ui, "Account Google collegato", ok, ok.gamma_multiply(0.18));
                    ui.label(RichText::new(&label).strong().size(15.0).color(c.text));
                    if !v.account_email().is_empty() {
                        ui.label(
                            RichText::new(v.account_email())
                                .size(12.5)
                                .color(c.text_dim),
                        );
                    }
                    if let Some(n) = v.web_unread {
                        ui.label(
                            RichText::new(format!("{n} mail non lette"))
                                .size(12.0)
                                .color(c.text_dim),
                        );
                    }
                });
            });
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if widgets::primary_button(ui, c, "Gestisci Account Google").clicked() {
                    open(actions, "https://myaccount.google.com");
                }
                for (label, url) in [
                    ("Apri Gmail", "https://mail.google.com"),
                    ("Apri Drive", "https://drive.google.com"),
                    ("Apri Calendar", "https://calendar.google.com"),
                ] {
                    if widgets::secondary_button(ui, c, label).clicked() {
                        open(actions, url);
                    }
                }
                if widgets::secondary_button(ui, c, "Esci da Google").clicked() {
                    open(actions, "https://accounts.google.com/Logout");
                }
            });
        });
    ui.add_space(8.0);
}

fn gmail(ui: &mut egui::Ui, v: &GoogleView, c: &Colors, actions: &mut Vec<Action>) {
    egui::ScrollArea::vertical().show(ui, |ui| {
        for t in &v.threads {
            ui.horizontal(|ui| {
                let from = t.from.split('<').next().unwrap_or(&t.from).trim();
                let from = RichText::new(if from.is_empty() { &t.from } else { from });
                ui.label(if t.unread { from.strong() } else { from }.color(c.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format_time(t.date_ms, v.tz_offset_min))
                            .small()
                            .color(c.text_dim),
                    );
                });
            });
            if ui
                .add(egui::Button::new(RichText::new(&t.subject).color(c.text)).frame(false))
                .clicked()
            {
                open(actions, &t.url);
            }
            ui.label(RichText::new(&t.snippet).small().color(c.text_dim));
            ui.horizontal(|ui| {
                if t.unread && ui.small_button("Segna come letto").clicked() {
                    actions.push(Action::GmailMarkRead(t.id.clone()));
                }
                if ui.small_button("Archivia").clicked() {
                    actions.push(Action::GmailArchive(t.id.clone()));
                }
            });
            ui.separator();
        }
    });
}

fn calendar(ui: &mut egui::Ui, v: &GoogleView, c: &Colors, actions: &mut Vec<Action>) {
    egui::ScrollArea::vertical().show(ui, |ui| {
        for e in &v.events {
            let now = !e.all_day && e.start_ms <= v.now_ms && v.now_ms < e.end_ms;
            let when = if e.all_day {
                format!("{} (giornata)", &format_time(e.start_ms, 0)[..10])
            } else {
                let (s, en) = (
                    format_time(e.start_ms, v.tz_offset_min),
                    format_time(e.end_ms, v.tz_offset_min),
                );
                format!("{} - {}", s, &en[11..])
            };
            egui::Frame::new()
                .stroke(egui::Stroke::new(
                    1.0,
                    if now { c.accent } else { c.border },
                ))
                .inner_margin(egui::Margin::symmetric(6, 3))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(when).small().color(c.text_dim));
                    if ui
                        .add(
                            egui::Button::new(RichText::new(&e.summary).color(c.text)).frame(false),
                        )
                        .clicked()
                        && !e.link.is_empty()
                    {
                        open(actions, &e.link);
                    }
                    if let Some(m) = &e.meet_url
                        && ui.small_button("Entra in Meet").clicked()
                    {
                        open(actions, m);
                    }
                });
        }
        if v.events.is_empty() {
            ui.label("Nessun evento oggi o domani.");
        }
    });
}
