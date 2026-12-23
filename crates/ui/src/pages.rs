use crate::actions::Action;
use crate::glyphs::{self, Glyph};
use crate::model::NativePage;
use crate::theme::Palette as Colors;
use crate::widgets;
use egui::{Align2, Color32, CornerRadius, FontId, Key, Rect, RichText, Sense, Vec2, pos2};

#[derive(Debug, Clone, Default)]
pub struct HistoryItem {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub last_visit_ms: i64,
    pub visits: i64,
}

#[derive(Debug, Clone, Default)]
pub struct BookmarkItem {
    pub id: String,
    pub parent: Option<String>,
    pub title: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct DownloadItem {
    pub url: String,
    pub path: String,
    pub state: String,
    pub started_ms: i64,
}

#[derive(Debug, Clone, Default)]
pub struct VaultItem {
    pub id: String,
    pub name: String,
    pub origin: String,
    pub username: String,
    pub weak: bool,
    pub duplicate: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VaultStatus {
    #[default]
    Missing,
    Locked,
    Unlocked,
}

#[derive(Debug, Clone, Default)]
pub struct ImportSource {
    pub browser: String,
    pub profile_dir: String,
    pub label: String,
}

/// Dati mostrati dalle pagine native, forniti dall'app.
#[derive(Debug, Clone, Default)]
pub struct PagesData {
    pub tz_offset_min: i32,
    pub history: Vec<HistoryItem>,
    pub bookmarks: Vec<BookmarkItem>,
    pub downloads: Vec<DownloadItem>,
    pub vault_status: VaultStatus,
    pub vault_items: Vec<VaultItem>,
    pub hello_available: bool,
    pub hello_enabled: bool,
    pub generated: Option<String>,
    pub import_sources: Vec<ImportSource>,
    pub message: Option<String>,
}

pub struct PagesState {
    history_query: String,
    master: String,
    master_confirm: String,
    vault_query: String,
    new_name: String,
    new_url: String,
    new_user: String,
    new_pass: String,
    new_note: String,
    gen_len: u8,
    gen_symbols: bool,
    csv_path: String,
    /// Voce dell'archivio di cui si sta confermando l'eliminazione.
    confirm_delete: Option<String>,
    import_idx: usize,
    import_bookmarks: bool,
    import_history: bool,
    folder_name: String,
    rename: Option<(String, String)>,
}

impl Default for PagesState {
    fn default() -> Self {
        Self {
            history_query: String::new(),
            master: String::new(),
            master_confirm: String::new(),
            vault_query: String::new(),
            new_name: String::new(),
            new_url: String::new(),
            new_user: String::new(),
            new_pass: String::new(),
            new_note: String::new(),
            gen_len: 20,
            gen_symbols: true,
            csv_path: String::new(),
            confirm_delete: None,
            import_idx: 0,
            import_bookmarks: true,
            import_history: true,
            folder_name: String::new(),
            rename: None,
        }
    }
}

pub fn format_time(ms: i64, tz_offset_min: i32) -> String {
    let secs = ms.div_euclid(1000) + i64::from(tz_offset_min) * 60;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}",
        rem / 3600,
        rem % 3600 / 60
    )
}

/// Colore stabile per dominio (badge con iniziale).
fn host_color(s: &str) -> Color32 {
    const PAL: [u32; 8] = [
        0x4285F4, 0xDB4437, 0x0F9D58, 0xF4B400, 0x9334E6, 0x00ACC1, 0xE8710A, 0x5F6368,
    ];
    let h = s
        .bytes()
        .fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(u32::from(b)));
    let v = PAL[(h as usize) % PAL.len()];
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

fn host_of(url: &str) -> &str {
    crate::safe_text::url_authority(url).trim_start_matches("www.")
}

/// Cerchio colorato con l'iniziale del dominio.
fn letter_badge(ui: &mut egui::Ui, seed: &str, label: &str) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
    let ch = label
        .chars()
        .find(|c| c.is_alphanumeric())
        .map_or('?', |c| c.to_ascii_uppercase());
    ui.painter()
        .circle_filled(r.center(), 14.0, host_color(seed));
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        ch,
        FontId::proportional(13.0),
        Color32::WHITE,
    );
}

/// Badge circolare con un glifo vettoriale.
fn glyph_badge(ui: &mut egui::Ui, g: Glyph, col: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
    ui.painter()
        .circle_filled(r.center(), 14.0, col.gamma_multiply(0.18));
    glyphs::draw(
        ui.painter(),
        Rect::from_center_size(r.center(), Vec2::splat(15.0)),
        col,
        g,
    );
}

/// Riga di elenco con evidenziazione animata al passaggio del mouse.
fn item_row(ui: &mut egui::Ui, c: &Colors, h: f32, add: impl FnOnce(&mut egui::Ui)) {
    let bg = ui.painter().add(egui::Shape::Noop);
    let w = ui.available_width();
    let inner = ui.allocate_ui_with_layout(
        Vec2::new(w, h),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.add_space(8.0);
            add(ui);
        },
    );
    let rect = inner.response.rect;
    let hv = ui.ctx().animate_bool_with_time(
        ui.scope_id().with(("row", rect.min.y as i32)),
        ui.rect_contains_pointer(rect),
        0.12,
    );
    ui.painter().set(
        bg,
        egui::Shape::rect_filled(
            rect,
            CornerRadius::same(8),
            c.surface_hover.gamma_multiply(hv),
        ),
    );
}

/// Pulsante icona (cestino ecc.) con hover; true al clic.
fn icon_button(ui: &mut egui::Ui, c: &Colors, id: &str, g: Glyph, tip: &str) -> bool {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
    glyphs::button(ui, r, id, g, c.text_dim, c.surface_hover, None, tip)
}

fn page_header(ui: &mut egui::Ui, c: &Colors, title: &str, msg: Option<&str>) {
    ui.add_space(6.0);
    ui.label(RichText::new(title).size(21.0).strong().color(c.text));
    if let Some(m) = msg {
        ui.label(RichText::new(m).size(12.5).color(c.accent));
    }
    ui.add_space(8.0);
}

/// Titolo e sottotitolo (host) di una riga, cliccabile; true al clic sul titolo.
fn two_lines(ui: &mut egui::Ui, c: &Colors, w: f32, title: &str, sub: &str) -> egui::Response {
    ui.vertical(|ui| {
        ui.set_width(w);
        ui.spacing_mut().item_spacing.y = 0.0;
        let r = ui.add(
            egui::Label::new(RichText::new(title).size(13.5).color(c.text))
                .truncate()
                .sense(Sense::click()),
        );
        ui.add(egui::Label::new(RichText::new(sub).size(11.5).color(c.text_dim)).truncate());
        r
    })
    .inner
}

impl PagesState {
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        page: NativePage,
        data: &PagesData,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        ui.painter().rect_filled(rect, 0.0, c.bg);
        let w = (rect.width() - 32.0).clamp(120.0, 980.0);
        let x = rect.left() + ((rect.width() - w) / 2.0).max(12.0);
        let col = Rect::from_min_max(pos2(x, rect.top() + 4.0), pos2(x + w, rect.bottom() - 6.0));
        let mut ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(col)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        ui.set_clip_rect(col.intersect(ui.clip_rect()));
        let msg = data
            .message
            .as_deref()
            .filter(|_| matches!(page, NativePage::Passwords | NativePage::Bookmarks));
        page_header(&mut ui, c, page.title(), msg);
        match page {
            NativePage::History => self.history(&mut ui, data, c, actions),
            NativePage::Bookmarks => self.bookmarks(&mut ui, data, c, actions),
            NativePage::Downloads => downloads(&mut ui, data, c, actions),
            NativePage::Passwords => self.passwords(&mut ui, data, c, actions),
            NativePage::NewTab
            | NativePage::Google
            | NativePage::Settings
            | NativePage::Reader
            | NativePage::Tool(_) => {}
        }
    }

    fn history(
        &mut self,
        ui: &mut egui::Ui,
        data: &PagesData,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        ui.horizontal_wrapped(|ui| {
            let r = widgets::search_pill(
                ui,
                c,
                &mut self.history_query,
                "Cerca nella cronologia",
                (ui.available_width() - 140.0).clamp(120.0, 420.0),
            );
            if r.changed() {
                actions.push(Action::HistoryQuery(self.history_query.clone()));
            }
            if widgets::secondary_button(ui, c, "Cancella tutto").clicked() {
                actions.push(Action::HistoryClear);
            }
        });
        ui.add_space(8.0);
        if data.history.is_empty() {
            ui.label(RichText::new("Nessuna pagina in cronologia.").color(c.text_dim));
            return;
        }
        ui.spacing_mut().item_spacing.y = 2.0;
        let wide = ui.available_width() >= 420.0;
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(
            ui,
            44.0,
            data.history.len(),
            |ui, range| {
                for item in &data.history[range] {
                    let title = if item.title.is_empty() {
                        &item.url
                    } else {
                        &item.title
                    };
                    item_row(ui, c, 44.0, |ui| {
                        letter_badge(ui, host_of(&item.url), title);
                        ui.add_space(6.0);
                        let tw = (ui.available_width() - if wide { 170.0 } else { 60.0 }).max(60.0);
                        let resp = two_lines(ui, c, tw, title, host_of(&item.url));
                        if resp.on_hover_text(&item.url).clicked() {
                            actions.push(Action::Navigate {
                                input: item.url.clone(),
                                new_tab: false,
                                split: false,
                            });
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(6.0);
                            if icon_button(
                                ui,
                                c,
                                &format!("hd{}", item.id),
                                Glyph::Trash,
                                "Elimina",
                            ) {
                                actions.push(Action::HistoryDelete(item.id));
                            }
                            if wide {
                                ui.label(
                                    RichText::new(format_time(
                                        item.last_visit_ms,
                                        data.tz_offset_min,
                                    ))
                                    .size(11.5)
                                    .color(c.text_dim),
                                );
                            }
                        });
                    });
                }
            },
        );
    }

    fn bookmarks(
        &mut self,
        ui: &mut egui::Ui,
        data: &PagesData,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        widgets::card(ui, c, |ui| {
            ui.horizontal_wrapped(|ui| {
                widgets::text_field(ui, c, &mut self.folder_name, "Nome cartella", 200.0, false);
                if widgets::secondary_button(ui, c, "Nuova cartella").clicked()
                    && !self.folder_name.trim().is_empty()
                {
                    actions.push(Action::BookmarkAddFolder(std::mem::take(
                        &mut self.folder_name,
                    )));
                }
            });
            ui.add_space(6.0);
            let sources = &data.import_sources;
            if sources.is_empty() {
                ui.label(
                    RichText::new("Nessun profilo Chrome/Edge trovato per l'import")
                        .size(12.5)
                        .color(c.text_dim),
                );
            } else {
                self.import_idx = self.import_idx.min(sources.len() - 1);
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("import_src")
                        .selected_text(&sources[self.import_idx].label)
                        .show_ui(ui, |ui| {
                            for (i, s) in sources.iter().enumerate() {
                                ui.selectable_value(&mut self.import_idx, i, &s.label);
                            }
                        });
                    ui.add_space(6.0);
                    widgets::switch(ui, c, "imp_bm", &mut self.import_bookmarks);
                    ui.label(RichText::new("Preferiti").size(12.5).color(c.text));
                    widgets::switch(ui, c, "imp_hi", &mut self.import_history);
                    ui.label(RichText::new("Cronologia").size(12.5).color(c.text));
                    if widgets::primary_button(ui, c, "Importa").clicked() {
                        let s = &sources[self.import_idx];
                        actions.push(Action::ImportBrowser {
                            browser: s.browser.clone(),
                            profile_dir: s.profile_dir.clone(),
                            bookmarks: self.import_bookmarks,
                            history: self.import_history,
                        });
                    }
                });
            }
        });
        ui.spacing_mut().item_spacing.y = 2.0;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                if data.bookmarks.is_empty() {
                    ui.label(RichText::new("Nessun segnalibro.").color(c.text_dim));
                }
                self.bookmark_level(ui, data, None, 0, c, actions);
            });
    }

    fn bookmark_level(
        &mut self,
        ui: &mut egui::Ui,
        data: &PagesData,
        parent: Option<&str>,
        depth: usize,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        for b in data
            .bookmarks
            .iter()
            .filter(|b| b.parent.as_deref() == parent)
        {
            item_row(ui, c, 40.0, |ui| {
                ui.add_space(depth as f32 * 18.0);
                let renaming = self.rename.as_ref().is_some_and(|(id, _)| *id == b.id);
                if let Some(url) = &b.url {
                    let title = if b.title.is_empty() { url } else { &b.title };
                    letter_badge(ui, host_of(url), title);
                } else {
                    glyph_badge(ui, Glyph::Folder, c.accent);
                }
                ui.add_space(6.0);
                if renaming {
                    let mut commit = false;
                    if let Some((_, text)) = &mut self.rename {
                        let r = widgets::text_field(ui, c, text, "Titolo", 240.0, false);
                        commit = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    }
                    if commit && let Some((id, title)) = self.rename.take() {
                        actions.push(Action::BookmarkRename { id, title });
                    }
                } else if let Some(url) = &b.url {
                    let title = if b.title.is_empty() { url } else { &b.title };
                    let tw = (ui.available_width() - 80.0).max(60.0);
                    let resp = two_lines(ui, c, tw, title, host_of(url));
                    if resp.on_hover_text(url).clicked() {
                        actions.push(Action::Navigate {
                            input: url.clone(),
                            new_tab: false,
                            split: false,
                        });
                    }
                } else {
                    ui.label(RichText::new(&b.title).size(13.5).strong().color(c.text));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(6.0);
                    if icon_button(ui, c, &format!("bd{}", b.id), Glyph::Trash, "Elimina") {
                        actions.push(Action::BookmarkRemove(b.id.clone()));
                    }
                    if icon_button(ui, c, &format!("br{}", b.id), Glyph::Edit, "Rinomina") {
                        self.rename = Some((b.id.clone(), b.title.clone()));
                    }
                });
            });
            if b.url.is_none() {
                self.bookmark_level(ui, data, Some(&b.id), depth + 1, c, actions);
            }
        }
    }

    fn passwords(
        &mut self,
        ui: &mut egui::Ui,
        data: &PagesData,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        match data.vault_status {
            VaultStatus::Missing => {
                widgets::card(ui, c, |ui| {
                    widgets::card_title(
                        ui,
                        c,
                        "Crea l'archivio password",
                        Some(
                            "Password principale di almeno 8 caratteri. Non e' recuperabile se persa.",
                        ),
                    );
                    widgets::password_field(ui, c, &mut self.master, "Password principale", 300.0);
                    ui.add_space(4.0);
                    widgets::password_field(ui, c, &mut self.master_confirm, "Conferma", 300.0);
                    ui.add_space(8.0);
                    let ok = self.master.chars().count() >= 8 && self.master == self.master_confirm;
                    ui.add_enabled_ui(ok, |ui| {
                        if widgets::primary_button(ui, c, "Crea archivio").clicked() {
                            actions.push(Action::VaultCreate(std::mem::take(&mut self.master)));
                            self.master_confirm.clear();
                        }
                    });
                });
                widgets::card(ui, c, |ui| self.csv_import(ui, c, false, actions));
            }
            VaultStatus::Locked => {
                widgets::card(ui, c, |ui| {
                    widgets::card_title(
                        ui,
                        c,
                        "Archivio bloccato",
                        Some("Inserisci la password principale per sbloccarlo."),
                    );
                    let r = widgets::password_field(
                        ui,
                        c,
                        &mut self.master,
                        "Password principale",
                        300.0,
                    );
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if (widgets::primary_button(ui, c, "Sblocca").clicked() || enter)
                            && !self.master.is_empty()
                        {
                            actions.push(Action::VaultUnlock(std::mem::take(&mut self.master)));
                        }
                        if data.hello_available
                            && data.hello_enabled
                            && widgets::secondary_button(ui, c, "Windows Hello").clicked()
                        {
                            actions.push(Action::VaultHello);
                        }
                    });
                });
            }
            VaultStatus::Unlocked => self.vault_unlocked(ui, data, c, actions),
        }
    }

    fn csv_import(
        &mut self,
        ui: &mut egui::Ui,
        c: &Colors,
        unlocked: bool,
        actions: &mut Vec<Action>,
    ) {
        widgets::card_title(
            ui,
            c,
            "Importa da CSV",
            Some("File esportato da Chrome/Edge: viene sovrascritto ed eliminato dopo l'import."),
        );
        ui.horizontal_wrapped(|ui| {
            widgets::text_field(
                ui,
                c,
                &mut self.csv_path,
                "Percorso del file CSV",
                320.0,
                false,
            );
            ui.add_enabled_ui(unlocked, |ui| {
                if widgets::secondary_button(ui, c, "Sfoglia...").clicked() {
                    actions.push(Action::cmd("pick_csv", ""));
                }
                let can = !self.csv_path.trim().is_empty();
                ui.add_enabled_ui(can, |ui| {
                    if widgets::primary_button(ui, c, "Importa CSV").clicked() {
                        actions.push(Action::VaultImportCsv(std::mem::take(&mut self.csv_path)));
                    }
                });
            });
        });
        if !unlocked {
            ui.label(
                RichText::new("Crea o sblocca l'archivio per importare.")
                    .size(12.0)
                    .color(c.text_dim),
            );
        }
    }

    fn vault_unlocked(
        &mut self,
        ui: &mut egui::Ui,
        data: &PagesData,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        ui.horizontal_wrapped(|ui| {
            widgets::search_pill(
                ui,
                c,
                &mut self.vault_query,
                "Cerca nelle password",
                (ui.available_width() - 300.0).clamp(120.0, 360.0),
            );
            if widgets::secondary_button(ui, c, "Blocca").clicked() {
                actions.push(Action::VaultLock);
            }
            if data.hello_available {
                let mut on = data.hello_enabled;
                if widgets::switch(ui, c, "vault_hello", &mut on) {
                    actions.push(Action::VaultSetHello(on));
                }
                ui.label(RichText::new("Windows Hello").size(12.5).color(c.text));
            }
        });
        ui.add_space(8.0);
        widgets::card(ui, c, |ui| {
            egui::CollapsingHeader::new(RichText::new("Nuova voce").color(c.text))
                .default_open(false)
                .show(ui, |ui| {
                    for (label, text, hint, pw) in [
                        ("Nome", &mut self.new_name, "", false),
                        ("Indirizzo", &mut self.new_url, "https://esempio.it", false),
                        ("Utente", &mut self.new_user, "", false),
                        ("Password", &mut self.new_pass, "", true),
                        ("Note", &mut self.new_note, "", false),
                    ] {
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [80.0, 26.0],
                                egui::Label::new(RichText::new(label).color(c.text_dim)),
                            );
                            if pw {
                                widgets::password_field(ui, c, text, hint, 280.0);
                            } else {
                                widgets::text_field(ui, c, text, hint, 280.0, false);
                            }
                        });
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if let Some(g) = &data.generated
                            && widgets::secondary_button(ui, c, "Usa password generata").clicked()
                        {
                            self.new_pass = g.clone();
                        }
                        let ok = !self.new_url.trim().is_empty() && !self.new_pass.is_empty();
                        ui.add_enabled_ui(ok, |ui| {
                            if widgets::primary_button(ui, c, "Salva").clicked() {
                                actions.push(Action::VaultAdd {
                                    name: std::mem::take(&mut self.new_name),
                                    url: std::mem::take(&mut self.new_url),
                                    username: std::mem::take(&mut self.new_user),
                                    password: std::mem::take(&mut self.new_pass),
                                    note: std::mem::take(&mut self.new_note),
                                });
                            }
                        });
                    });
                });
            egui::CollapsingHeader::new(RichText::new("Generatore").color(c.text))
                .default_open(false)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Lunghezza").color(c.text_dim));
                        ui.add(egui::Slider::new(&mut self.gen_len, 8..=64));
                        widgets::switch(ui, c, "gen_sym", &mut self.gen_symbols);
                        ui.label(RichText::new("Simboli").color(c.text));
                        if widgets::secondary_button(ui, c, "Genera").clicked() {
                            actions.push(Action::VaultGenerate {
                                length: self.gen_len,
                                symbols: self.gen_symbols,
                            });
                        }
                    });
                    if let Some(g) = &data.generated {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(g).monospace().color(c.text));
                            if widgets::secondary_button(ui, c, "Copia").clicked() {
                                actions.push(Action::CopySecret(g.clone()));
                            }
                        });
                    }
                });
            egui::CollapsingHeader::new(RichText::new("Importa CSV").color(c.text))
                .default_open(false)
                .show(ui, |ui| self.csv_import(ui, c, true, actions));
        });
        let q = self.vault_query.to_lowercase();
        ui.spacing_mut().item_spacing.y = 2.0;
        let wide = ui.available_width() >= 600.0;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                for it in data.vault_items.iter().filter(|it| {
                    q.is_empty()
                        || it.name.to_lowercase().contains(&q)
                        || it.origin.to_lowercase().contains(&q)
                        || it.username.to_lowercase().contains(&q)
                }) {
                    let label = if it.name.is_empty() {
                        &it.origin
                    } else {
                        &it.name
                    };
                    item_row(ui, c, 46.0, |ui| {
                        letter_badge(ui, host_of(&it.origin), label);
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            let share = if wide { 0.34 } else { 0.46 };
                            ui.set_width((ui.available_width() * share).clamp(60.0, 260.0));
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.add(
                                egui::Label::new(RichText::new(label).size(13.5).color(c.text))
                                    .truncate(),
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(host_of(&it.origin))
                                        .size(11.5)
                                        .color(c.text_dim),
                                )
                                .truncate(),
                            );
                        });
                        if wide {
                            ui.add(
                                egui::Label::new(RichText::new(&it.username).color(c.text_dim))
                                    .truncate(),
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(6.0);
                            // l'eliminazione e' irreversibile (e si propaga con il Sync): conferma
                            if self.confirm_delete.as_deref() == Some(it.id.as_str()) {
                                if widgets::secondary_button(ui, c, "Annulla").clicked() {
                                    self.confirm_delete = None;
                                }
                                if widgets::primary_button(ui, c, "Elimina").clicked() {
                                    actions.push(Action::VaultDelete(it.id.clone()));
                                    self.confirm_delete = None;
                                }
                                ui.label(
                                    RichText::new("Eliminare definitivamente?").color(c.danger()),
                                );
                                return;
                            }
                            if icon_button(ui, c, &format!("vd{}", it.id), Glyph::Trash, "Elimina")
                            {
                                self.confirm_delete = Some(it.id.clone());
                            }
                            let copy_pw = if wide {
                                widgets::secondary_button(ui, c, "Password").clicked()
                            } else {
                                icon_button(
                                    ui,
                                    c,
                                    &format!("vp{}", it.id),
                                    Glyph::Key,
                                    "Copia password",
                                )
                            };
                            if copy_pw {
                                actions.push(Action::VaultCopy {
                                    id: it.id.clone(),
                                    password: true,
                                });
                            }
                            let copy_user = if wide {
                                widgets::secondary_button(ui, c, "Utente").clicked()
                            } else {
                                icon_button(
                                    ui,
                                    c,
                                    &format!("vu{}", it.id),
                                    Glyph::User,
                                    "Copia utente",
                                )
                            };
                            if copy_user {
                                actions.push(Action::VaultCopy {
                                    id: it.id.clone(),
                                    password: false,
                                });
                            }
                            if wide && it.duplicate {
                                widgets::badge(
                                    ui,
                                    "duplicata",
                                    c.warning(),
                                    c.warning().gamma_multiply(0.18),
                                );
                            }
                            if wide && it.weak {
                                widgets::badge(
                                    ui,
                                    "debole",
                                    c.danger(),
                                    c.danger().gamma_multiply(0.18),
                                );
                            }
                        });
                    });
                }
            });
    }
}

fn downloads(ui: &mut egui::Ui, data: &PagesData, c: &Colors, actions: &mut Vec<Action>) {
    if widgets::secondary_button(ui, c, "Svuota elenco").clicked() {
        actions.push(Action::DownloadsClear);
    }
    ui.add_space(8.0);
    if data.downloads.is_empty() {
        ui.label(RichText::new("Nessun download.").color(c.text_dim));
        return;
    }
    ui.spacing_mut().item_spacing.y = 2.0;
    let wide = ui.available_width() >= 520.0;
    egui::ScrollArea::vertical().auto_shrink(false).show_rows(
        ui,
        48.0,
        data.downloads.len(),
        |ui, range| {
            for d in &data.downloads[range] {
                let (state, col) = match d.state.as_str() {
                    "done" => ("completato", c.ok()),
                    "failed" => ("non riuscito", c.danger()),
                    "cancelled" => ("annullato", c.warning()),
                    _ => ("in corso", c.accent),
                };
                let name = std::path::Path::new(&d.path)
                    .file_name()
                    .map_or_else(|| d.path.clone(), |n| n.to_string_lossy().into_owned());
                item_row(ui, c, 48.0, |ui| {
                    glyph_badge(ui, Glyph::Download, col);
                    ui.add_space(6.0);
                    let tw = (ui.available_width() - if wide { 330.0 } else { 150.0 }).max(60.0);
                    let font = egui::FontId::proportional(13.5);
                    let shown = widgets::fit_file_name(ui.painter(), &name, &font, tw - 4.0);
                    two_lines(ui, c, tw, &shown, host_of(&d.url));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(6.0);
                        if d.state == "done" && widgets::secondary_button(ui, c, "Mostra").clicked()
                        {
                            actions.push(Action::DownloadReveal(d.path.clone()));
                        }
                        if d.state == "done"
                            && !common::files::is_risky_file(&name)
                            && widgets::secondary_button(ui, c, "Apri").clicked()
                        {
                            actions.push(Action::DownloadOpen(d.path.clone()));
                        }
                        if d.state == "progress"
                            && widgets::secondary_button(ui, c, "Annulla").clicked()
                        {
                            actions.push(Action::DownloadCancel(d.path.clone()));
                        }
                        if (d.state == "failed" || d.state == "cancelled")
                            && (d.url.starts_with("https://") || d.url.starts_with("http://"))
                            && widgets::secondary_button(ui, c, "Riprova").clicked()
                        {
                            actions.push(Action::DownloadRetry(d.url.clone()));
                        }
                        widgets::badge(ui, state, col, col.gamma_multiply(0.18));
                        if wide {
                            ui.label(
                                RichText::new(format_time(d.started_ms, data.tz_offset_min))
                                    .size(11.5)
                                    .color(c.text_dim),
                            );
                        }
                    });
                });
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::format_time;

    #[test]
    fn formats_utc_and_offset() {
        assert_eq!(format_time(0, 0), "1970-01-01 00:00");
        assert_eq!(
            format_time(1_709_164_800_000 + 3_600_000 * 13 + 60_000 * 5, 0),
            "2024-02-29 13:05"
        );
        assert_eq!(format_time(0, 60), "1970-01-01 01:00");
        assert_eq!(format_time(0, -30), "1969-12-31 23:30");
    }
}
