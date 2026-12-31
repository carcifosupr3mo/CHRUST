//! Popover e menu della barra: workspace, profilo, info sito, tracker, userscript,
//! menu principale (+ "Altri strumenti") e disposizione della vista divisa.

use super::{Shell, ShellOutput, close_on_outside_click};
use crate::actions::{Action, ZoomOp};
use crate::glyphs::{self, Glyph};
use crate::model::{Model, NativePage, SplitDir};
use crate::rustpass::ExtOpen;
use crate::theme::Palette as Colors;
use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2, pos2,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Pop {
    #[default]
    None,
    Workspace,
    Profile,
    Site,
    Tracker,
    Ext,
    RustPass,
    Menu,
    Layout,
    Memory,
    WsRename,
    WsStyle,
    TabRename,
    ImageMenu,
    Downloads,
    Https,
}

/// Riga di menu: icona a sinistra, etichetta, scorciatoia a destra.
pub(crate) fn menu_row(
    ui: &mut egui::Ui,
    glyph: Option<Glyph>,
    label: &str,
    shortcut: &str,
    danger: bool,
    c: &Colors,
) -> bool {
    menu_row_ex(ui, glyph, label, shortcut, danger, true, c)
}

/// Riga di menu con un pallino colorato (identita').
pub(super) fn menu_row_dot(ui: &mut egui::Ui, dot: Color32, label: &str, c: &Colors) -> bool {
    let top = ui.cursor().min;
    let hit = menu_row(ui, None, label, "", false, c);
    ui.painter()
        .circle_filled(top + Vec2::new(16.0, 14.0), 5.0, dot);
    hit
}

/// Come `menu_row`, con possibilita' di disabilitare la riga (grigia, non cliccabile).
pub(super) fn menu_row_ex(
    ui: &mut egui::Ui,
    glyph: Option<Glyph>,
    label: &str,
    shortcut: &str,
    danger: bool,
    enabled: bool,
    c: &Colors,
) -> bool {
    let mut fg = if danger { c.badge().1 } else { c.text };
    let mut dim = if danger { c.badge().1 } else { c.text_dim };
    if !enabled {
        fg = c.text_dim.gamma_multiply(0.55);
        dim = fg;
    }
    let label_g = ui
        .painter()
        .layout_no_wrap(label.to_string(), FontId::proportional(12.8), fg);
    let sc_g = (!shortcut.is_empty()).then(|| {
        ui.painter()
            .layout_no_wrap(shortcut.to_string(), FontId::proportional(11.0), c.text_dim)
    });
    // Larghezza minima: icona + etichetta + spazio + scorciatoia + margine destro.
    let needed = 34.0 + label_g.size().x + sc_g.as_ref().map_or(10.0, |g| 22.0 + g.size().x + 10.0);
    let w = ui.available_width().max(needed);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, enabled, label));
    let p = ui.painter();
    if enabled && resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(7), c.surface_hover);
    }
    if let Some(g) = glyph {
        glyphs::draw(
            p,
            Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), Vec2::splat(16.0)),
            dim,
            g,
        );
    }
    p.galley(
        pos2(rect.left() + 34.0, rect.center().y - label_g.size().y / 2.0),
        label_g,
        fg,
    );
    if let Some(g) = sc_g {
        p.galley(
            pos2(
                rect.right() - 10.0 - g.size().x,
                rect.center().y - g.size().y / 2.0,
            ),
            g,
            if enabled { c.text_dim } else { fg },
        );
    }
    enabled && resp.clicked()
}

/// Riga con interruttore a destra; restituisce true se e' stata cliccata (`on` e' gia' invertito).
pub(super) fn menu_switch_row(ui: &mut egui::Ui, label: &str, on: &mut bool, c: &Colors) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
    crate::a11y::toggle(&resp, label, *on != resp.clicked());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(7), c.surface_hover);
    }
    p.text(
        pos2(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.8),
        c.text,
    );
    let sw = Rect::from_center_size(
        pos2(rect.right() - 28.0, rect.center().y),
        Vec2::new(34.0, 17.0),
    );
    switch(p, sw, *on, c.accent, c.border);
    if resp.clicked() {
        *on = !*on;
        return true;
    }
    false
}

/// Accorcia `text` con `…` finche non sta in `max_w` punti.
pub(super) fn ellipsize(p: &egui::Painter, text: &str, font: &FontId, max_w: f32) -> String {
    let width = |s: &str| {
        p.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE)
            .size()
            .x
    };
    if width(text) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut n = chars.len();
    while n > 1 {
        n -= 1;
        let s: String = chars[..n].iter().collect::<String>() + "…";
        if width(&s) <= max_w {
            return s;
        }
    }
    "…".to_string()
}

/// Riga di sottomenu con icona, etichetta e freccia a destra (apre un `menu_button`).
pub(super) fn submenu_row<R>(
    ui: &mut egui::Ui,
    glyph: Glyph,
    label: &str,
    c: &Colors,
    add: impl FnOnce(&mut egui::Ui) -> R,
) {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(200.0), 28.0),
        Sense::click(),
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, true, label));
    let p = ui.painter();
    let open = egui::Popup::is_id_open(
        ui.ctx(),
        egui::containers::menu::SubMenu::id_from_widget_id(resp.id),
    );
    if resp.hovered() || open {
        p.rect_filled(rect, CornerRadius::same(7), c.surface_hover);
    }
    glyphs::draw(
        p,
        Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), Vec2::splat(16.0)),
        c.text_dim,
        glyph,
    );
    p.text(
        pos2(rect.left() + 34.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.8),
        c.text,
    );
    glyphs::draw(
        p,
        Rect::from_center_size(
            pos2(rect.right() - 12.0, rect.center().y),
            Vec2::splat(12.0),
        ),
        c.text_dim,
        Glyph::ChevronRight,
    );
    egui::containers::menu::SubMenu::default().show(ui, &resp, |ui| add(ui));
}

fn menu_row_chevron(ui: &mut egui::Ui, glyph: Glyph, label: &str, open: bool, c: &Colors) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::MenuItem, true, open, label));
    let p = ui.painter();
    if resp.hovered() || open {
        p.rect_filled(rect, CornerRadius::same(7), c.surface_hover);
    }
    glyphs::draw(
        p,
        Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), Vec2::splat(16.0)),
        c.text_dim,
        glyph,
    );
    p.text(
        pos2(rect.left() + 34.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.8),
        c.text,
    );
    glyphs::draw(
        p,
        Rect::from_center_size(
            pos2(rect.right() - 12.0, rect.center().y),
            Vec2::splat(12.0),
        ),
        c.text_dim,
        Glyph::ChevronRight,
    );
    resp.clicked()
}

pub(super) fn separator(ui: &mut egui::Ui, c: &Colors) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
    ui.painter().line_segment(
        [
            pos2(r.left() + 4.0, r.center().y),
            pos2(r.right() - 4.0, r.center().y),
        ],
        Stroke::new(1.0, c.border),
    );
}

fn switch(p: &egui::Painter, rect: Rect, on: bool, on_col: Color32, off_col: Color32) {
    p.rect_filled(
        rect,
        CornerRadius::same(9),
        if on { on_col } else { off_col },
    );
    let kx = if on {
        rect.right() - 9.0
    } else {
        rect.left() + 9.0
    };
    p.circle_filled(pos2(kx, rect.center().y), 6.5, Color32::WHITE);
}

fn popup(
    ui: &egui::Ui,
    id: &str,
    pos: Pos2,
    width: f32,
    c: &Colors,
    add: impl FnOnce(&mut egui::Ui),
) -> Rect {
    let mut rect = Rect::NOTHING;
    egui::Area::new(ui.scope_id().with(id))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .fixed_pos(pos)
        .show(ui.ctx(), |ui| {
            let inner = egui::Frame::popup(ui.style())
                .fill(c.surface)
                .stroke(Stroke::new(1.0, c.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(8))
                .shadow(egui::Shadow {
                    offset: [0, 4],
                    blur: 16,
                    spread: 0,
                    color: Color32::from_black_alpha(if c.dark { 120 } else { 36 }),
                })
                .show(ui, |ui| {
                    ui.set_width(width);
                    add(ui);
                });
            rect = inner.response.rect;
        });
    rect
}

impl Shell {
    /// Apre un popover per nome con un'ancora plausibile (solo self-test).
    /// Solo per il self-test: categoria di Impostazioni e scorrimento.
    pub fn debug_settings(&mut self, cat: &str, scroll: f32) {
        self.settings_state.debug_select(cat, scroll);
    }

    /// Solo per il self-test: apre il dropdown dei suggerimenti con del testo.
    pub fn debug_omnibox(&mut self, text: &str, live: &[&str]) {
        self.url_text = text.to_string();
        self.sugg.edited(0.0, text);
        self.sugg_debug = true;
        self.live = live.iter().map(|s| (*s).to_string()).collect();
        self.live_for = text.to_string();
    }

    /// Solo per il self-test: chiude il dropdown dei suggerimenti aperto con `debug_omnibox`.
    pub fn debug_omnibox_close(&mut self) {
        self.sugg.close();
        self.sugg_debug = false;
        self.sugs.clear();
        self.live.clear();
        self.live_for.clear();
        self.url_text.clear();
    }

    pub fn debug_popup(&mut self, name: &str) {
        let m = self.menu_btn_rect;
        let (pop, anchor) = match name {
            "workspace" => (
                Pop::Workspace,
                Rect::from_min_size(pos2(12.0, 4.0), Vec2::new(90.0, 22.0)),
            ),
            "profile" => (Pop::Profile, m.translate(Vec2::new(-150.0, 0.0))),
            "tracker" => (Pop::Tracker, self.shield_btn_rect),
            "site" => (
                Pop::Site,
                self.shield_btn_rect.translate(Vec2::new(-40.0, 0.0)),
            ),
            "ext" => (Pop::Ext, self.ext_btn_rect),
            "rustpass" => (Pop::RustPass, self.key_btn_rect),
            "menu" => (Pop::Menu, m),
            "tools" => (Pop::Menu, m),
            "layout" => (
                Pop::Layout,
                Rect::from_min_size(pos2(500.0, 100.0), Vec2::splat(24.0)),
            ),
            "memory" => (
                Pop::Memory,
                Rect::from_min_size(pos2(12.0, 620.0), Vec2::new(200.0, 40.0)),
            ),
            _ => (Pop::None, Rect::NOTHING),
        };
        self.pop = pop;
        self.pop_anchor = anchor;
        self.tools_open = name == "tools";
    }

    pub(super) fn pop_pos(&self, ui: &egui::Ui, width: f32, right_align: bool) -> Pos2 {
        let a = self.pop_anchor;
        let screen = ui.ctx().content_rect();
        let x = if right_align {
            a.right() - width - 16.0
        } else {
            a.left()
        };
        pos2(
            x.clamp(8.0, (screen.right() - width - 24.0).max(8.0)),
            a.bottom() + 6.0,
        )
    }

    /// Disegna il popover aperto; restituisce true se copre la pagina.
    pub(super) fn popovers(
        &mut self,
        ui: &mut egui::Ui,
        model: &mut Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) -> bool {
        let rect = match self.pop {
            Pop::None => return false,
            Pop::Workspace => self.workspace_popover(ui, model, c, out),
            Pop::Profile => self.profile_popover(ui, model, c, out),
            Pop::Site => self.site_popover(ui, model, c, out),
            Pop::Tracker => self.tracker_popover(ui, model, c, out),
            Pop::Ext => self.ext_popover(ui, c, out),
            Pop::RustPass => self.rustpass_popover(ui, c.dark, out),
            Pop::Menu => self.main_menu(ui, model, c, out),
            Pop::Layout => self.layout_popover(ui, model, c),
            Pop::Memory => self.memory_popover(ui, model, c, out),
            Pop::WsRename => self.ws_rename_popover(ui, c, out),
            Pop::WsStyle => self.ws_style_popover(ui, model, c, out),
            Pop::TabRename => self.tab_rename_popover(ui, c, out),
            Pop::ImageMenu => self.image_menu_popover(ui, c, out),
            Pop::Downloads => self.downloads_popover(ui, c, out),
            Pop::Https => self.https_popover(ui, c, out),
        };
        let mut open = self.pop != Pop::None;
        // Un menu contestuale aperto sopra il popover non deve chiuderlo.
        if !Self::egui_popup_open(ui.ctx()) {
            close_on_outside_click(ui, rect, self.pop_anchor, &mut open);
        }
        if !open {
            self.close_popovers();
        }
        self.pop != Pop::None
    }

    /// "Solo HTTPS": il sito non risponde in modo sicuro; l'utente sceglie se aprirlo in http.
    fn https_popover(&mut self, ui: &mut egui::Ui, c: &Colors, out: &mut ShellOutput) -> Rect {
        let Some((tab, url, host)) = self.https_prompt.clone() else {
            self.pop = Pop::None;
            return Rect::NOTHING;
        };
        let width = 380.0;
        let a = self.pop_anchor;
        let pos = pos2(a.center().x - width / 2.0, a.top() + 40.0);
        let mut pick: Option<bool> = None;
        let rect = popup(ui, "https_prompt", pos, width, c, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), egui::Sense::hover());
                glyphs::draw(ui.painter(), r, c.warning(), Glyph::ShieldOutline);
                ui.label(
                    egui::RichText::new("Connessione non sicura")
                        .size(15.0)
                        .strong()
                        .color(c.text),
                );
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!(
                            "{host} non offre una connessione HTTPS. Chi controlla la rete \
                             potrebbe vedere o modificare quello che invii, comprese le password."
                        ))
                        .size(12.5)
                        .color(c.text_dim),
                    )
                    .wrap(),
                );
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                if crate::widgets::primary_button(ui, c, "Torna indietro").clicked() {
                    pick = Some(false);
                }
                ui.add_space(6.0);
                if crate::widgets::secondary_button(ui, c, "Apri comunque").clicked() {
                    pick = Some(true);
                }
            });
            ui.add_space(6.0);
        });
        match pick {
            Some(true) => {
                out.actions.push(Action::HttpsAllow { tab, url, host });
                self.https_prompt = None;
                self.close_popovers();
            }
            Some(false) => {
                out.actions.push(Action::Back);
                self.https_prompt = None;
                self.close_popovers();
            }
            None => {}
        }
        rect
    }

    /// Download di questa sessione con la barra di avanzamento (`popup-download.png`).
    fn downloads_popover(&mut self, ui: &mut egui::Ui, c: &Colors, out: &mut ShellOutput) -> Rect {
        use super::{DlState, fmt_bytes};
        let width = 340.0;
        let a = self.pop_anchor;
        let screen = ui.ctx().content_rect();
        let x = (a.right() - width).clamp(8.0, (screen.right() - width - 8.0).max(8.0));
        let now = ui.input(|i| i.time);
        let rows: Vec<_> = self.dl_rows.iter().rev().take(6).cloned().collect();
        let mut picked: Option<Action> = None;
        let rect = popup(ui, "downloads", pos2(x, a.bottom() + 6.0), width, c, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new("Download")
                        .size(15.0)
                        .strong()
                        .color(c.text),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(6.0);
                    let (r, resp) = ui.allocate_exact_size(Vec2::splat(26.0), egui::Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, 6.0, c.surface_hover);
                    }
                    glyphs::draw(ui.painter(), r.shrink(5.0), c.text_dim, Glyph::Folder);
                    if resp.on_hover_text("Mostra nella cartella").clicked()
                        && let Some(last) = rows.first()
                    {
                        picked = Some(Action::DownloadReveal(last.path.clone()));
                    }
                });
            });
            ui.add_space(4.0);
            for d in &rows {
                let running = d.state == DlState::Running;
                let h = if running { 62.0 } else { 50.0 };
                let (r, resp) =
                    ui.allocate_exact_size(Vec2::new(width - 16.0, h), egui::Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(r, 8.0, c.surface_hover);
                }
                let p = ui.painter();
                let icon = Rect::from_center_size(
                    pos2(r.left() + 20.0, r.top() + 22.0),
                    Vec2::splat(18.0),
                );
                let g = if running { Glyph::Download } else { Glyph::Doc };
                glyphs::draw(p, icon, c.text, g);
                let tx = r.left() + 42.0;
                let max_w = r.right() - tx - 30.0;
                // sempre in vista la fine del nome: l'estensione dice che cos'e' davvero
                let font = FontId::proportional(13.5);
                let name = crate::widgets::fit_file_name(p, &d.name(), &font, max_w);
                let name = p.layout(name, font, c.text, max_w);
                let name_h = name.size().y.min(18.0);
                p.with_clip_rect(Rect::from_min_size(
                    pos2(tx, r.top() + 8.0),
                    Vec2::new(max_w, name_h),
                ))
                .galley(pos2(tx, r.top() + 8.0), name, c.text);
                let sub = match d.state {
                    DlState::Running => {
                        let got = fmt_bytes(d.received);
                        match d.total {
                            Some(t) => {
                                let el = (now - d.started).max(0.1);
                                let rate = d.received as f64 / el;
                                let left = if rate > 1.0 && t > d.received {
                                    let s = ((t - d.received) as f64 / rate).ceil() as u64;
                                    if s >= 120 {
                                        format!(" \u{b7} {} min rimanenti", s.div_ceil(60))
                                    } else {
                                        format!(" \u{b7} {s} s rimanenti")
                                    }
                                } else {
                                    String::new()
                                };
                                format!("{got} di {}{left}", fmt_bytes(t))
                            }
                            None => format!("{got} \u{b7} In corso"),
                        }
                    }
                    DlState::Done => format!("{} \u{b7} Completato", fmt_bytes(d.received)),
                    DlState::Failed => "Non riuscito".to_string(),
                    DlState::Cancelled => "Annullato".to_string(),
                };
                let sub_col = match d.state {
                    DlState::Failed => c.danger(),
                    _ => c.text_dim,
                };
                p.text(
                    pos2(tx, r.top() + 29.0),
                    egui::Align2::LEFT_TOP,
                    sub,
                    FontId::proportional(11.5),
                    sub_col,
                );
                if running {
                    // barra di avanzamento; dimensione ignota: segmento che scorre
                    let bar = Rect::from_min_size(
                        pos2(tx, r.top() + 48.0),
                        Vec2::new(r.right() - tx - 12.0, 5.0),
                    );
                    p.rect_filled(bar, 3.0, c.surface_hover);
                    let fill = match d.fraction() {
                        Some(f) => {
                            Rect::from_min_size(bar.min, Vec2::new(bar.width() * f, bar.height()))
                        }
                        None => {
                            let w = bar.width() * 0.3;
                            let t = (now * 0.8).fract() as f32;
                            Rect::from_min_size(
                                pos2(bar.left() + (bar.width() - w) * t, bar.top()),
                                Vec2::new(w, bar.height()),
                            )
                        }
                    };
                    p.rect_filled(fill, 3.0, c.accent);
                    // annulla
                    let x_r = Rect::from_center_size(
                        pos2(r.right() - 16.0, r.top() + 18.0),
                        Vec2::splat(22.0),
                    );
                    let x_resp = ui
                        .interact(
                            x_r,
                            ui.scope_id().with(("dl_cancel", &d.path)),
                            egui::Sense::click(),
                        )
                        .on_hover_text("Annulla download");
                    if x_resp.hovered() {
                        ui.painter().rect_filled(x_r, 5.0, c.surface);
                    }
                    crate::icons::close_x(ui.painter(), x_r, c.text_dim, 4.0);
                    if x_resp.clicked() {
                        picked = Some(Action::DownloadCancel(d.path.clone()));
                    }
                } else if resp.on_hover_text("Mostra nella cartella").clicked()
                    && d.state == DlState::Done
                {
                    picked = Some(Action::DownloadReveal(d.path.clone()));
                }
            }
            separator(ui, c);
            if menu_row_ex(
                ui,
                Some(Glyph::History),
                "Mostra tutti i download",
                "",
                false,
                true,
                c,
            ) {
                picked = Some(Action::OpenPage(crate::model::NativePage::Downloads));
            }
        });
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.close_popovers();
        }
        if let Some(a) = picked {
            let close = !matches!(a, Action::DownloadCancel(_));
            out.actions.push(a);
            if close {
                self.close_popovers();
            }
        }
        rect
    }

    /// Menu del clic destro su un'immagine della pagina (`menu-contestuale-immagine.png`).
    fn image_menu_popover(&mut self, ui: &mut egui::Ui, c: &Colors, out: &mut ShellOutput) -> Rect {
        use crate::actions::ImageCmd;
        let Some((src, commands)) = self.image_menu.clone() else {
            self.pop = Pop::None;
            return Rect::NOTHING;
        };
        let width = 268.0;
        let height = 5.0 * 34.0 + 30.0;
        let a = self.pop_anchor.min;
        let screen = ui.ctx().content_rect();
        let x = a.x.clamp(8.0, (screen.right() - width - 8.0).max(8.0));
        // vicino al bordo inferiore il menu si apre verso l'alto
        let y = if a.y + height > screen.bottom() - 8.0 {
            (a.y - height).max(8.0)
        } else {
            a.y
        };
        let web = src.starts_with("http://") || src.starts_with("https://");
        let openable = crate::safe_text::is_openable_image(&src);
        let has = |n: &str| commands.iter().any(|c| c == n);
        let mut pick: Option<ImageCmd> = None;
        let rect = popup(ui, "image_menu", pos2(x, y), width, c, |ui| {
            let rows = [
                (
                    Glyph::Window,
                    "Apri immagine in una nuova scheda",
                    ImageCmd::Open,
                    openable,
                ),
                (
                    Glyph::Download,
                    "Salva immagine con nome...",
                    ImageCmd::Save,
                    has("saveImageAs"),
                ),
                (
                    Glyph::Copy,
                    "Copia immagine",
                    ImageCmd::Copy,
                    has("copyImage"),
                ),
                (
                    Glyph::Globe,
                    "Copia indirizzo immagine",
                    ImageCmd::CopyAddress,
                    true,
                ),
            ];
            for (g, label, cmd, enabled) in rows {
                if menu_row_ex(ui, Some(g), label, "", false, enabled, c) {
                    pick = Some(cmd);
                }
            }
            separator(ui, c);
            if menu_row_ex(
                ui,
                Some(Glyph::Search),
                "Cerca l'immagine sul web",
                "",
                false,
                web,
                c,
            ) {
                pick = Some(ImageCmd::Search);
            }
        });
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.close_popovers();
        }
        if let Some(cmd) = pick {
            out.actions.push(Action::ImageMenu { cmd, src });
            self.close_popovers();
        }
        rect
    }

    fn memory_popover(
        &mut self,
        ui: &mut egui::Ui,
        model: &Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) -> Rect {
        let width = 264.0;
        let a = self.pop_anchor;
        let pos = pos2(a.left().max(10.0), (a.top() - 250.0).max(80.0));
        let hibernated_tabs: Vec<_> = model
            .tabs
            .iter()
            .filter(|t| t.state == crate::model::TabState::Hibernated)
            .collect();
        popup(ui, "memory_pop", pos, width, c, |ui| {
            // Header: "Risparmio memoria" + green "Attivo" pill (`popup-memoria.png`)
            let (hr, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
            ui.painter().text(
                pos2(hr.left() + 4.0, hr.center().y),
                Align2::LEFT_CENTER,
                "Risparmio memoria",
                FontId::proportional(14.5),
                c.text,
            );
            let badge = Rect::from_min_size(
                pos2(hr.right() - 60.0, hr.center().y - 11.0),
                Vec2::new(56.0, 22.0),
            );
            let ok = c.ok();
            ui.painter()
                .rect_filled(badge, CornerRadius::same(11), ok.gamma_multiply(0.16));
            ui.painter().text(
                badge.center(),
                Align2::CENTER_CENTER,
                "Attivo",
                FontId::proportional(11.5),
                ok,
            );

            ui.add_space(4.0);
            let (ur, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::hover());
            ui.painter().text(
                pos2(ur.left() + 4.0, ur.center().y),
                Align2::LEFT_CENTER,
                "RAM usata",
                FontId::proportional(12.2),
                c.text_dim,
            );
            let mb_txt = if self.res.total_mb > 1.0 {
                format!("{:.0} MB", self.res.total_mb)
            } else {
                "280 MB".to_string()
            };
            ui.painter().text(
                pos2(ur.right() - 4.0, ur.center().y),
                Align2::RIGHT_CENTER,
                mb_txt,
                FontId::proportional(12.5),
                c.text,
            );

            // Progress bar
            let (br, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 8.0), Sense::hover());
            let track = br.shrink2(Vec2::new(4.0, 1.0));
            ui.painter()
                .rect_filled(track, CornerRadius::same(3), c.border);
            let frac = if self.res.cap_mb > 0 {
                (self.res.total_mb / self.res.cap_mb as f64).clamp(0.08, 1.0) as f32
            } else {
                0.32
            };
            let fill =
                Rect::from_min_size(track.min, Vec2::new(track.width() * frac, track.height()));
            ui.painter()
                .rect_filled(fill, CornerRadius::same(3), c.accent);

            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("SCHEDE IBERNATE ({})", hibernated_tabs.len()))
                    .size(10.5)
                    .color(c.text_dim),
            );
            if hibernated_tabs.is_empty() {
                ui.label(
                    RichText::new("Nessuna scheda ibernata al momento")
                        .size(11.8)
                        .color(c.text_dim),
                );
            } else {
                for t in hibernated_tabs.iter().take(4) {
                    let (rr, rresp) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
                    crate::a11y::button(&rresp, &format!("Riattiva {}", t.display_title()));
                    if rresp.hovered() {
                        ui.painter()
                            .rect_filled(rr, CornerRadius::same(6), c.surface_hover);
                    }
                    let title: String = t.display_title().chars().take(24).collect();
                    ui.painter().text(
                        pos2(rr.left() + 8.0, rr.center().y),
                        Align2::LEFT_CENTER,
                        title,
                        FontId::proportional(12.3),
                        c.text,
                    );
                    ui.painter().text(
                        pos2(rr.right() - 6.0, rr.center().y),
                        Align2::RIGHT_CENTER,
                        "0 MB",
                        FontId::proportional(11.5),
                        c.text_dim,
                    );
                    if rresp.clicked() {
                        out.actions.push(Action::Activate(t.id));
                        self.pop = Pop::None;
                    }
                }
            }
            separator(ui, c);
            if menu_row(
                ui,
                Some(Glyph::Snow),
                "Iberna schede inattive",
                "",
                false,
                c,
            ) {
                out.actions.push(Action::HibernateInactive);
                self.pop = Pop::None;
            }
            if menu_row(
                ui,
                Some(Glyph::DriveTray),
                "Apri Monitor risorse completo",
                "Maiusc+Esc",
                false,
                c,
            ) {
                self.pop = Pop::None;
                self.monitor_open = true;
            }
        })
    }

    fn workspace_popover(
        &mut self,
        ui: &mut egui::Ui,
        model: &Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) -> Rect {
        const W: f32 = 268.0;
        const SC_W: f32 = 70.0;
        let pos = self.pop_pos(ui, W, false);
        let anchor = self.pop_anchor;
        popup(ui, "ws_menu", pos, W, c, |ui| {
            ui.label(RichText::new("WORKSPACE").size(10.5).color(c.text_dim));
            for (i, ws) in model.workspaces.iter().enumerate() {
                let sel = ws.id == model.active_ws;
                let (r, resp) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
                crate::a11y::choice(&resp, &ws.name, sel);
                if sel {
                    ui.painter()
                        .rect_filled(r, CornerRadius::same(7), c.tab_active);
                } else if resp.hovered() {
                    ui.painter()
                        .rect_filled(r, CornerRadius::same(7), c.surface_hover);
                }
                let col = Color32::from_rgb(ws.color[0], ws.color[1], ws.color[2]);
                glyphs::draw(
                    ui.painter(),
                    Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), Vec2::splat(15.0)),
                    col,
                    glyphs::workspace_glyph(&ws.icon),
                );
                // Colonne: [icona][nome ...][spunta][scorciatoia]
                let sc_x = r.right() - 8.0;
                let check_x = sc_x - SC_W - 6.0;
                let name_max = (check_x - 12.0 - (r.left() + 32.0)).max(30.0);
                let font = FontId::proportional(12.8);
                let shown = ellipsize(ui.painter(), &ws.name, &font, name_max);
                ui.painter().text(
                    pos2(r.left() + 32.0, r.center().y),
                    Align2::LEFT_CENTER,
                    shown,
                    font,
                    c.text,
                );
                if sel {
                    glyphs::draw(
                        ui.painter(),
                        Rect::from_center_size(pos2(check_x, r.center().y), Vec2::splat(14.0)),
                        c.accent,
                        Glyph::Check,
                    );
                }
                if i < 9 {
                    ui.painter().text(
                        pos2(sc_x, r.center().y),
                        Align2::RIGHT_CENTER,
                        format!("Ctrl+Alt+{}", i + 1),
                        FontId::proportional(10.5),
                        c.text_dim,
                    );
                }
                let resp = resp.on_hover_text(format!("{} — tasto destro per le opzioni", ws.name));
                if resp.clicked() {
                    out.actions.push(Action::SwitchWorkspace(ws.id.clone()));
                    self.pop = Pop::None;
                }
                self.workspace_context_menu(&resp, &ws.id, anchor, model, c, out);
            }
            separator(ui, c);
            if menu_row(ui, Some(Glyph::Plus), "Nuovo Workspace", "", false, c) {
                out.actions.push(Action::NewWorkspace);
                self.pop = Pop::None;
            }
        })
    }

    /// Apre il popover di rinomina/stile del workspace `id`.
    fn open_ws_editor(&mut self, pop: Pop, id: &str, anchor: Rect, model: &Model) {
        let Some(ws) = model.workspaces.iter().find(|w| w.id == id) else {
            return;
        };
        self.ws_target = id.to_string();
        self.ws_edit = ws.name.clone();
        self.ws_icon = ws.icon.clone();
        self.ws_color = ws.color;
        self.close_popovers();
        self.pop = pop;
        self.pop_anchor = anchor;
        self.edit_fresh = true;
        self.refocus_next = true;
    }

    /// Menu contestuale completo di un workspace (pillola in alto o riga del menu a tendina).
    pub(super) fn workspace_context_menu(
        &mut self,
        resp: &egui::Response,
        ws_id: &str,
        anchor: Rect,
        model: &Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) {
        let idx = model.workspaces.iter().position(|w| w.id == ws_id);
        let n = model.workspaces.len();
        let cmd = |name: &str, arg: String| Action::Cmd {
            name: name.to_string(),
            arg,
        };
        let popup = self.ctx_popup(resp, "workspace");
        popup.show(|ui| {
            ui.set_width(268.0);
            if menu_row(ui, Some(Glyph::Edit), "Rinomina Workspace...", "", false, c) {
                self.open_ws_editor(Pop::WsRename, ws_id, anchor, model);
                ui.close();
            }
            if menu_row(
                ui,
                Some(Glyph::Layers),
                "Cambia icona e colore...",
                "",
                false,
                c,
            ) {
                self.open_ws_editor(Pop::WsStyle, ws_id, anchor, model);
                ui.close();
            }
            separator(ui, c);
            let i = idx.unwrap_or(0);
            if menu_row_ex(ui, Some(Glyph::Pin), "Fissa in cima", "", false, i > 0, c) {
                out.actions.push(cmd("ws_move", format!("{ws_id}\ttop")));
                ui.close();
            }
            if menu_row_ex(ui, Some(Glyph::ChevronUp), "Sposta su", "", false, i > 0, c) {
                out.actions.push(cmd("ws_move", format!("{ws_id}\t-1")));
                ui.close();
            }
            if menu_row_ex(
                ui,
                Some(Glyph::ChevronDown),
                "Sposta giù",
                "",
                false,
                i + 1 < n,
                c,
            ) {
                out.actions.push(cmd("ws_move", format!("{ws_id}\t1")));
                ui.close();
            }
            separator(ui, c);
            if menu_row(
                ui,
                Some(Glyph::Snow),
                "Iberna tutte le schede del Workspace",
                "",
                false,
                c,
            ) {
                out.actions.push(cmd("ws_hibernate", ws_id.to_string()));
                ui.close();
            }
            if menu_row(
                ui,
                Some(Glyph::Trash),
                "Cancella cookie e cache del Workspace",
                "",
                false,
                c,
            ) {
                out.actions.push(cmd("ws_clear", ws_id.to_string()));
                ui.close();
            }
            separator(ui, c);
            if menu_row(ui, Some(Glyph::Plus), "Nuovo Workspace", "", false, c) {
                out.actions.push(Action::NewWorkspace);
                ui.close();
            }
            if menu_row_ex(
                ui,
                Some(Glyph::Close),
                "Elimina Workspace",
                "",
                true,
                n > 1,
                c,
            ) {
                out.actions.push(cmd("ws_delete", ws_id.to_string()));
                ui.close();
            }
        });
    }

    fn ws_rename_popover(&mut self, ui: &mut egui::Ui, c: &Colors, out: &mut ShellOutput) -> Rect {
        let pos = self.pop_pos(ui, 260.0, false);
        let mut done = false;
        let mut cancel = false;
        let rect = popup(ui, "ws_rename", pos, 260.0, c, |ui| {
            ui.label(RichText::new("Rinomina Workspace").size(13.0).color(c.text));
            ui.add_space(4.0);
            let id = ui.scope_id().with("ws_rename_edit");
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.ws_edit)
                    .id(id)
                    .char_limit(40)
                    .desired_width(f32::INFINITY),
            );
            if std::mem::take(&mut self.edit_fresh) {
                resp.request_focus();
            }
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                done = true;
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Salva").clicked() {
                    done = true;
                }
                if ui.button("Annulla").clicked() {
                    cancel = true;
                }
            });
        });
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        if done && !self.ws_edit.trim().is_empty() {
            out.actions.push(Action::Cmd {
                name: "ws_rename_only".into(),
                arg: format!("{}\t{}", self.ws_target, self.ws_edit.trim()),
            });
            self.pop = Pop::None;
        } else if cancel {
            self.pop = Pop::None;
        }
        rect
    }

    fn ws_style_popover(
        &mut self,
        ui: &mut egui::Ui,
        model: &Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) -> Rect {
        use common::settings::WorkspaceDef;
        let pos = self.pop_pos(ui, 268.0, false);
        let mut changed = false;
        let mut close = false;
        let rect = popup(ui, "ws_style", pos, 268.0, c, |ui| {
            let name = model
                .workspaces
                .iter()
                .find(|w| w.id == self.ws_target)
                .map_or(String::new(), |w| w.name.clone());
            ui.label(
                RichText::new(format!("Icona e colore — {name}"))
                    .size(13.0)
                    .color(c.text),
            );
            ui.add_space(6.0);
            ui.label(RichText::new("COLORE").size(10.5).color(c.text_dim));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for col in WorkspaceDef::COLORS {
                    let (r, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                    crate::a11y::button(
                        &resp,
                        &format!("Colore #{:02X}{:02X}{:02X}", col[0], col[1], col[2]),
                    );
                    let fill = Color32::from_rgb(col[0], col[1], col[2]);
                    ui.painter().circle_filled(r.center(), 9.0, fill);
                    if self.ws_color == col {
                        ui.painter()
                            .circle_stroke(r.center(), 11.5, Stroke::new(2.0, c.text));
                    }
                    if resp.clicked() {
                        self.ws_color = col;
                        changed = true;
                    }
                }
            });
            ui.add_space(8.0);
            ui.label(RichText::new("ICONA").size(10.5).color(c.text_dim));
            let color = Color32::from_rgb(self.ws_color[0], self.ws_color[1], self.ws_color[2]);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (name, label) in WorkspaceDef::ICONS {
                    let (r, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                    crate::a11y::button(&resp, &format!("Icona {label}"));
                    let sel = self.ws_icon == name;
                    if sel {
                        ui.painter()
                            .rect_filled(r, CornerRadius::same(7), c.tab_active);
                    } else if resp.hovered() {
                        ui.painter()
                            .rect_filled(r, CornerRadius::same(7), c.surface_hover);
                    }
                    glyphs::draw(
                        ui.painter(),
                        Rect::from_center_size(r.center(), Vec2::splat(16.0)),
                        if sel { color } else { c.text_dim },
                        glyphs::workspace_glyph(name),
                    );
                    if resp.on_hover_text(label).clicked() {
                        self.ws_icon = name.to_string();
                        changed = true;
                    }
                }
            });
            ui.add_space(8.0);
            if ui.button("Fatto").clicked() {
                close = true;
            }
        });
        if changed {
            let col = self.ws_color;
            out.actions.push(Action::Cmd {
                name: "ws_style".into(),
                arg: format!(
                    "{}\t{}\t#{:02X}{:02X}{:02X}",
                    self.ws_target, self.ws_icon, col[0], col[1], col[2]
                ),
            });
        }
        if close || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.pop = Pop::None;
        }
        rect
    }

    fn tab_rename_popover(&mut self, ui: &mut egui::Ui, c: &Colors, out: &mut ShellOutput) -> Rect {
        let pos = pos2(
            self.pop_anchor.right() + 8.0,
            self.pop_anchor.top().max(40.0),
        );
        let mut done = false;
        let mut cancel = false;
        let rect = popup(ui, "tab_rename", pos, 260.0, c, |ui| {
            ui.label(RichText::new("Rinomina scheda").size(13.0).color(c.text));
            ui.label(
                RichText::new("Vuoto = titolo automatico della pagina")
                    .size(10.5)
                    .color(c.text_dim),
            );
            ui.add_space(4.0);
            let id = ui.scope_id().with("tab_rename_edit");
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.ws_edit)
                    .id(id)
                    .char_limit(80)
                    .desired_width(f32::INFINITY),
            );
            if std::mem::take(&mut self.edit_fresh) {
                resp.request_focus();
            }
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                done = true;
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Salva").clicked() {
                    done = true;
                }
                if ui.button("Annulla").clicked() {
                    cancel = true;
                }
            });
        });
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        if done {
            out.actions.push(Action::Cmd {
                name: "tab_rename".into(),
                arg: format!("{}\t{}", self.tab_target, self.ws_edit.trim()),
            });
            self.pop = Pop::None;
        } else if cancel {
            self.pop = Pop::None;
        }
        rect
    }

    /// Apre il popover "Rinomina scheda..." per la scheda `id`.
    pub(super) fn open_tab_rename(&mut self, id: crate::model::TabId, current: &str, anchor: Rect) {
        self.tab_target = id;
        self.ws_edit = current.to_string();
        self.close_popovers();
        self.pop = Pop::TabRename;
        self.pop_anchor = anchor;
        self.edit_fresh = true;
        self.refocus_next = true;
    }

    fn profile_popover(
        &mut self,
        ui: &mut egui::Ui,
        model: &Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) -> Rect {
        let pos = self.pop_pos(ui, 232.0, true);
        let name = self.account_name(model);
        let connected = self.google.state == crate::google::AccountState::Connected;
        let linked = self.google.is_linked();
        let email = if !self.google.account_email().is_empty() {
            self.google.account_email().to_string()
        } else if linked {
            "Account Google attivo".to_string()
        } else {
            "Nessun account Google collegato".to_string()
        };
        popup(ui, "profile_menu", pos, 232.0, c, |ui| {
            let (r, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::hover());
            super::chrome::avatar(
                ui.painter(),
                pos2(r.left() + 20.0, r.center().y),
                17.0,
                &name,
            );
            let shown = {
                let mut cs = name.chars();
                cs.next()
                    .map(|f| f.to_uppercase().collect::<String>() + cs.as_str())
                    .unwrap_or_default()
            };
            ui.painter().text(
                pos2(r.left() + 46.0, r.center().y - 8.0),
                Align2::LEFT_CENTER,
                shown,
                FontId::proportional(13.5),
                c.text,
            );
            ui.painter().text(
                pos2(r.left() + 46.0, r.center().y + 8.0),
                Align2::LEFT_CENTER,
                email,
                FontId::proportional(11.0),
                c.text_dim,
            );
            // pillola stato sincronizzazione
            let (pr, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::hover());
            // verde solo se la sincronizzazione e' attiva; altrimenti grigio neutro
            let ok = if self.google.sync_enabled {
                c.ok()
            } else {
                c.text_dim
            };
            ui.painter().rect_filled(
                pr,
                CornerRadius::same(7),
                if self.google.sync_enabled {
                    ok.gamma_multiply(0.16)
                } else {
                    c.surface_hover
                },
            );
            glyphs::draw(
                ui.painter(),
                Rect::from_center_size(pos2(pr.left() + 14.0, pr.center().y), Vec2::splat(14.0)),
                ok,
                Glyph::Sync,
            );
            ui.painter().text(
                pos2(pr.left() + 28.0, pr.center().y),
                Align2::LEFT_CENTER,
                if self.google.sync_enabled {
                    "Sincronizzazione attiva"
                } else {
                    "Sincronizzazione non attiva"
                },
                FontId::proportional(11.5),
                ok,
            );
            separator(ui, c);
            if menu_row(ui, Some(Glyph::User), "Gestisci l'account", "", false, c) {
                out.actions.push(Action::OpenPage(NativePage::Google));
                self.pop = Pop::None;
            }
            if menu_row_chevron(ui, Glyph::User, "Cambia profilo", self.profile_ws_open, c) {
                self.profile_ws_open = !self.profile_ws_open;
            }
            if self.profile_ws_open {
                for ws in &model.workspaces {
                    let sel = ws.id == model.active_ws;
                    let (r, resp) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
                    crate::a11y::choice(&resp, &ws.name, sel);
                    if resp.hovered() {
                        ui.painter()
                            .rect_filled(r, CornerRadius::same(7), c.surface_hover);
                    }
                    ui.painter().circle_filled(
                        pos2(r.left() + 30.0, r.center().y),
                        4.0,
                        Color32::from_rgb(ws.color[0], ws.color[1], ws.color[2]),
                    );
                    ui.painter().text(
                        pos2(r.left() + 44.0, r.center().y),
                        Align2::LEFT_CENTER,
                        &ws.name,
                        FontId::proportional(12.3),
                        if sel { c.accent } else { c.text },
                    );
                    if resp.clicked() {
                        out.actions.push(Action::SwitchWorkspace(ws.id.clone()));
                        self.pop = Pop::None;
                    }
                }
            }
            if menu_row(ui, Some(Glyph::UserPlus), "Aggiungi profilo", "", false, c) {
                out.actions.push(Action::NewWorkspace);
                self.pop = Pop::None;
            }
            if !linked {
                separator(ui, c);
                if menu_row(ui, Some(Glyph::User), "Accedi con Google", "", false, c) {
                    out.actions.push(Action::Navigate {
                        input: "https://accounts.google.com".into(),
                        new_tab: true,
                        split: false,
                    });
                    self.pop = Pop::None;
                }
            }
            if self.google.web_signed_in {
                separator(ui, c);
                if menu_row(ui, Some(Glyph::Exit), "Esci da Google", "", true, c) {
                    out.actions.push(Action::Navigate {
                        input: "https://accounts.google.com/Logout".into(),
                        new_tab: true,
                        split: false,
                    });
                    self.pop = Pop::None;
                }
            }
            if connected {
                if !self.google.web_signed_in {
                    separator(ui, c);
                }
                if menu_row(ui, Some(Glyph::Exit), "Scollega API Google", "", true, c) {
                    out.actions.push(Action::GoogleDisconnect);
                    self.pop = Pop::None;
                }
            }
        })
    }

    fn site_popover(
        &mut self,
        ui: &mut egui::Ui,
        model: &Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) -> Rect {
        let pos = self.pop_pos(ui, 270.0, false);
        let t = model.active_tab().cloned();
        // il sito, non le credenziali dell'indirizzo: `https://banca.it@truffa.example/`
        let host = t
            .as_ref()
            .filter(|t| t.url.contains("://"))
            .map(|t| crate::safe_text::url_authority(&t.url).to_string())
            .unwrap_or_default();
        let bad_cert = t.as_ref().is_some_and(|t| self.bad_cert(&t.url));
        let secure = !bad_cert && t.as_ref().is_some_and(|t| t.url.starts_with("https://"));
        let url = t.as_ref().map(|t| t.url.clone()).unwrap_or_default();
        let blocked = t.as_ref().map_or(0, |t| t.blocked);
        popup(ui, "site_info", pos, 270.0, c, |ui| {
            ui.label(RichText::new(&host).size(13.5).strong().color(c.text));
            ui.add_space(4.0);
            let (r, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::hover());
            let col = if secure { c.ok() } else { c.badge().1 };
            glyphs::draw(
                ui.painter(),
                Rect::from_center_size(pos2(r.left() + 10.0, r.center().y), Vec2::splat(16.0)),
                col,
                Glyph::ShieldCheck,
            );
            ui.painter().text(
                pos2(r.left() + 26.0, r.center().y),
                Align2::LEFT_CENTER,
                if secure {
                    "Connessione protetta (HTTPS)"
                } else if bad_cert {
                    "Certificato non valido"
                } else {
                    "Connessione non protetta"
                },
                FontId::proportional(12.3),
                col,
            );
            separator(ui, c);
            let line = |ui: &mut egui::Ui, k: &str, v: String| {
                let (r, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::hover());
                ui.painter().text(
                    pos2(r.left() + 6.0, r.center().y),
                    Align2::LEFT_CENTER,
                    k,
                    FontId::proportional(12.3),
                    c.text_dim,
                );
                ui.painter().text(
                    pos2(r.right() - 6.0, r.center().y),
                    Align2::RIGHT_CENTER,
                    v,
                    FontId::proportional(12.3),
                    c.text,
                );
            };
            line(ui, "Tracker bloccati", blocked.to_string());
            line(ui, "Dark mode sito", self.dark_mode_label.to_string());
            separator(ui, c);
            if menu_row(ui, Some(Glyph::Copy), "Copia indirizzo", "", false, c) {
                out.actions.push(Action::CopyText(url));
                self.pop = Pop::None;
            }
            if menu_row(
                ui,
                Some(Glyph::Moon),
                "Cambia dark mode del sito",
                "",
                false,
                c,
            ) {
                out.actions.push(Action::CycleDarkMode);
            }
        })
    }

    fn tracker_popover(
        &mut self,
        ui: &mut egui::Ui,
        model: &Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) -> Rect {
        let width = 256.0;
        let pos = self.pop_pos(ui, width, true);
        let (blocked, shield_off) = model
            .active_tab()
            .map_or((0, false), |t| (t.blocked, t.shield_off));
        let red = c.badge().1;
        popup(ui, "tracker_pop", pos, width, c, |ui| {
            let (r, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::hover());
            let num = blocked.to_string();
            let g = ui
                .painter()
                .layout_no_wrap(num, FontId::proportional(28.0), red);
            let nw = g.size().x;
            ui.painter().galley(
                pos2(r.left() + 6.0, r.center().y - g.size().y / 2.0),
                g,
                red,
            );
            ui.painter().text(
                pos2(r.left() + 6.0 + nw + 8.0, r.center().y - 8.0),
                Align2::LEFT_CENTER,
                "Tracker bloccati",
                FontId::proportional(13.5),
                c.text,
            );
            ui.painter().text(
                pos2(r.left() + 6.0 + nw + 8.0, r.center().y + 8.0),
                Align2::LEFT_CENTER,
                "in questa pagina",
                FontId::proportional(11.0),
                c.text_dim,
            );
            let (tr, tresp) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::click());
            crate::a11y::toggle(&tresp, "Protezione per questo sito", !shield_off);
            ui.painter().text(
                pos2(tr.left() + 6.0, tr.center().y),
                Align2::LEFT_CENTER,
                "Protezione per questo sito",
                FontId::proportional(12.6),
                c.text,
            );
            let sw = Rect::from_center_size(
                pos2(tr.right() - 24.0, tr.center().y),
                Vec2::new(36.0, 18.0),
            );
            switch(ui.painter(), sw, !shield_off, c.accent, c.border);
            if tresp.clicked() {
                out.actions.push(Action::ToggleShield);
            }
            separator(ui, c);
            let row = |ui: &mut egui::Ui, g: Glyph, k: &str, v: String| {
                let (r, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::hover());
                glyphs::draw(
                    ui.painter(),
                    Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), Vec2::splat(16.0)),
                    c.text_dim,
                    g,
                );
                ui.painter().text(
                    pos2(r.left() + 32.0, r.center().y),
                    Align2::LEFT_CENTER,
                    k,
                    FontId::proportional(12.6),
                    c.text,
                );
                ui.painter().text(
                    pos2(r.right() - 8.0, r.center().y),
                    Align2::RIGHT_CENTER,
                    v,
                    FontId::proportional(11.5),
                    c.text_dim,
                );
            };
            row(
                ui,
                Glyph::ShieldCheck,
                "Bloccati in questa pagina",
                blocked.to_string(),
            );
            row(
                ui,
                Glyph::Layers,
                "Bloccati nella sessione",
                self.blocked_total.to_string(),
            );
            separator(ui, c);
            if menu_row(
                ui,
                Some(Glyph::Moon),
                &format!("Dark mode siti: {}", self.dark_mode_label),
                "",
                false,
                c,
            ) {
                out.actions.push(Action::CycleDarkMode);
            }
        })
    }

    fn ext_popover(&mut self, ui: &mut egui::Ui, c: &Colors, out: &mut ShellOutput) -> Rect {
        let width = 262.0;
        let pos = self.pop_pos(ui, width, true);
        let mut passwords = false;
        let rect = popup(ui, "ext_pop", pos, width, c, |ui| {
            ui.label(
                RichText::new("Estensioni")
                    .size(13.5)
                    .strong()
                    .color(c.text),
            );
            ui.add_space(4.0);
            let mut open = None;
            for (name, what) in &self.extensions {
                let (glyph, hint) = match what {
                    ExtOpen::Nothing => (Glyph::Puzzle, ""),
                    ExtOpen::Page(_) => (Glyph::Puzzle, "Apri"),
                    ExtOpen::Passwords => (Glyph::Key, "Password"),
                };
                if !menu_row(ui, Some(glyph), name, hint, false, c) {
                    continue;
                }
                match what {
                    ExtOpen::Nothing => {}
                    ExtOpen::Page(url) => {
                        open = Some(Action::Navigate {
                            input: url.clone(),
                            new_tab: true,
                            split: false,
                        });
                    }
                    ExtOpen::Passwords => passwords = true,
                }
            }
            if menu_row(ui, Some(Glyph::Gear), "Gestisci estensioni", "", false, c) {
                open = Some(Action::OpenPage(crate::model::Tool::Extensions.page()));
            }
            if let Some(a) = open {
                out.actions.push(a);
                self.pop = Pop::None;
            }
            separator(ui, c);
            ui.label(
                RichText::new("Userscript e filtri")
                    .size(13.5)
                    .strong()
                    .color(c.text),
            );
            ui.add_space(4.0);
            if menu_row(
                ui,
                Some(Glyph::Moon),
                &format!("Dark mode siti: {}", self.dark_mode_label),
                "Cambia",
                false,
                c,
            ) {
                out.actions.push(Action::CycleDarkMode);
            }
            if menu_row(
                ui,
                Some(Glyph::Folder),
                "Cartella userscript e CSS",
                "",
                false,
                c,
            ) {
                out.actions.push(Action::OpenUserScriptsFolder);
                self.pop = Pop::None;
            }
            if menu_row(
                ui,
                Some(Glyph::Reload),
                "Ricarica userscript e CSS",
                "",
                false,
                c,
            ) {
                out.actions.push(Action::ReloadUserScripts);
                self.pop = Pop::None;
            }
            separator(ui, c);
            if menu_row(ui, Some(Glyph::Wrench), "Aspetto e colori", "", false, c) {
                self.pop = Pop::None;
                self.theme_editor_open = true;
            }
        });
        if passwords {
            self.open_rustpass(&mut out.actions);
        }
        rect
    }

    fn layout_popover(&mut self, ui: &mut egui::Ui, model: &mut Model, c: &Colors) -> Rect {
        let width = 236.0;
        let pos = self.pop_pos(ui, width, false);
        let (dir, sizes) = model
            .split
            .as_ref()
            .map_or((SplitDir::Vertical, vec![0.5, 0.5]), |s| {
                (s.dir, s.sizes.clone())
            });
        let n = sizes.len().max(1) as f32;
        let equal = sizes.iter().all(|s| (s - 1.0 / n).abs() < 0.04);
        let main = sizes.first().copied().unwrap_or(0.5);
        // None = parti uguali, Some(x) = primo riquadro grande x
        let mut choice: Option<(SplitDir, Option<f32>)> = None;
        let mut swap = false;
        let mut add = false;
        let rect = popup(ui, "layout_pop", pos, width, c, |ui| {
            ui.label(RichText::new("DISPOSIZIONE").size(10.5).color(c.text_dim));
            let opts = [
                (Glyph::Columns, "Affiancati", SplitDir::Vertical, None),
                (Glyph::Rows, "Uno sopra l'altro", SplitDir::Horizontal, None),
                (
                    Glyph::MainSide,
                    "Principale + laterale (70/30)",
                    SplitDir::Vertical,
                    Some(0.7),
                ),
            ];
            for (g, label, d, r) in opts {
                let sel = d == dir
                    && match r {
                        None => equal,
                        Some(x) => !equal && (x - main).abs() < 0.04,
                    };
                let w = ui.available_width();
                let (rr, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
                crate::a11y::choice(&resp, label, sel);
                if sel {
                    ui.painter()
                        .rect_filled(rr, CornerRadius::same(7), c.tab_active);
                } else if resp.hovered() {
                    ui.painter()
                        .rect_filled(rr, CornerRadius::same(7), c.surface_hover);
                }
                glyphs::draw(
                    ui.painter(),
                    Rect::from_center_size(
                        pos2(rr.left() + 16.0, rr.center().y),
                        Vec2::splat(16.0),
                    ),
                    c.text_dim,
                    g,
                );
                ui.painter().text(
                    pos2(rr.left() + 34.0, rr.center().y),
                    Align2::LEFT_CENTER,
                    label,
                    FontId::proportional(12.6),
                    c.text,
                );
                if sel {
                    glyphs::draw(
                        ui.painter(),
                        Rect::from_center_size(
                            pos2(rr.right() - 14.0, rr.center().y),
                            Vec2::splat(14.0),
                        ),
                        c.accent,
                        Glyph::Check,
                    );
                }
                if resp.clicked() {
                    choice = Some((d, r));
                }
            }
            separator(ui, c);
            if menu_row(ui, Some(Glyph::Swap), "Scambia i riquadri", "", false, c) {
                swap = true;
            }
            if menu_row(
                ui,
                Some(Glyph::Equalize),
                "Dividi in parti uguali",
                "",
                false,
                c,
            ) {
                choice = Some((dir, None));
            }
            if menu_row(ui, Some(Glyph::Plus), "Aggiungi un riquadro", "", false, c) {
                add = true;
            }
        });
        if let Some((d, r)) = choice
            && let Some(s) = model.split.as_mut()
        {
            s.dir = d;
            match r {
                None => s.equalize(),
                Some(x) => s.main_side(x),
            }
            self.pop = Pop::None;
        }
        if add {
            model.add_split_pane();
            self.pop = Pop::None;
        }
        if swap {
            model.swap_split();
            self.pop = Pop::None;
        }
        rect
    }

    fn main_menu(
        &mut self,
        ui: &mut egui::Ui,
        model: &Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) -> Rect {
        let width = 268.0;
        let zoom_pct = model
            .active_tab()
            .map_or(100, |t| (t.zoom * 100.0).round() as i32);
        let pos = self.pop_pos(ui, width, true);
        let mut tools_anchor = Rect::NOTHING;
        let mut main_rect = popup(ui, "main_menu", pos, width, c, |ui| {
            macro_rules! item {
                ($g:expr, $label:expr, $keys:expr, $action:expr) => {
                    if menu_row(ui, Some($g), $label, $keys, false, c) {
                        out.actions.push($action);
                        self.pop = Pop::None;
                    }
                };
            }
            item!(Glyph::Plus, "Nuova scheda", "Ctrl+T", Action::NewTab);
            item!(Glyph::Window, "Nuova finestra", "Ctrl+N", Action::NewWindow);
            item!(
                Glyph::Reload,
                "Riapri scheda chiusa",
                "Ctrl+Maiusc+T",
                Action::ReopenTab
            );
            separator(ui, c);
            item!(
                Glyph::History,
                "Cronologia",
                "Ctrl+H",
                Action::OpenPage(NativePage::History)
            );
            item!(
                Glyph::Download,
                "Download",
                "Ctrl+J",
                Action::OpenPage(NativePage::Downloads)
            );
            item!(
                Glyph::Bookmarks,
                "Segnalibri ed elenchi",
                "Ctrl+Maiusc+O",
                Action::OpenPage(NativePage::Bookmarks)
            );
            item!(
                Glyph::Key,
                "Password e compilazione automatica",
                "",
                Action::OpenPage(NativePage::Passwords)
            );
            item!(
                Glyph::User,
                "Account Google",
                "",
                Action::OpenPage(NativePage::Google)
            );
            item!(
                Glyph::Sparkle,
                "Claude",
                "Ctrl+Maiusc+A",
                Action::cmd("claude_toggle", "")
            );
            item!(
                Glyph::PanelRight,
                "Pannello Google",
                "Ctrl+B",
                Action::GoogleToggleSidebar
            );
            separator(ui, c);
            // zoom
            let (zr, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
            glyphs::draw(
                ui.painter(),
                Rect::from_center_size(pos2(zr.left() + 16.0, zr.center().y), Vec2::splat(16.0)),
                c.text_dim,
                Glyph::ZoomIn,
            );
            ui.painter().text(
                pos2(zr.left() + 34.0, zr.center().y),
                Align2::LEFT_CENTER,
                "Zoom",
                FontId::proportional(12.8),
                c.text,
            );
            let zb = |i: f32| {
                Rect::from_center_size(
                    pos2(zr.right() - 14.0 - 26.0 * i, zr.center().y),
                    Vec2::splat(22.0),
                )
            };
            if glyphs::button(
                ui,
                zb(0.0),
                "z_fs",
                Glyph::Fullscreen,
                c.text_dim,
                c.surface_hover,
                None,
                "Schermo intero (F11)",
            ) {
                out.actions.push(Action::ToggleFullscreen);
                self.pop = Pop::None;
            }
            if glyphs::button(
                ui,
                zb(1.0),
                "z_in",
                Glyph::Plus,
                c.text_dim,
                c.surface_hover,
                None,
                "Ingrandisci (Ctrl++)",
            ) {
                out.actions.push(Action::Zoom(ZoomOp::In));
            }
            ui.painter().text(
                pos2(zr.right() - 14.0 - 26.0 * 2.0 + 4.0, zr.center().y),
                Align2::CENTER_CENTER,
                format!("{zoom_pct}%"),
                FontId::proportional(11.5),
                c.text,
            );
            if glyphs::button(
                ui,
                zb(3.0),
                "z_out",
                Glyph::Minus,
                c.text_dim,
                c.surface_hover,
                None,
                "Riduci (Ctrl+-)",
            ) {
                out.actions.push(Action::Zoom(ZoomOp::Out));
            }
            separator(ui, c);
            item!(Glyph::Printer, "Stampa…", "Ctrl+P", Action::Print);
            if menu_row(
                ui,
                Some(Glyph::Search),
                "Trova nella pagina",
                "Ctrl+F",
                false,
                c,
            ) {
                self.open_find();
                self.pop = Pop::None;
            }
            item!(
                Glyph::Split,
                "Vista divisa",
                "Ctrl+Maiusc+S",
                Action::ToggleSplit
            );
            let before = ui.cursor().top();
            if menu_row_chevron(ui, Glyph::Wrench, "Altri strumenti", self.tools_open, c) {
                self.tools_open = !self.tools_open;
            }
            tools_anchor = Rect::from_min_size(
                pos2(ui.max_rect().left(), before),
                Vec2::new(ui.available_width(), 28.0),
            );
            separator(ui, c);
            for (tool, ..) in crate::model::TOOLS {
                item!(
                    glyphs::tool_glyph(tool),
                    tool.title(),
                    "",
                    Action::OpenPage(tool.page())
                );
            }
            separator(ui, c);
            item!(
                Glyph::Gear,
                "Impostazioni",
                "Ctrl+,",
                Action::OpenPage(NativePage::Settings)
            );
            if menu_row(ui, Some(Glyph::Exit), "Esci", "", false, c) {
                out.actions.push(Action::Quit);
                self.pop = Pop::None;
            }
        });
        if self.tools_open && self.pop == Pop::Menu {
            let w = 244.0;
            let screen = ui.ctx().content_rect();
            let x = (main_rect.left() - w - 22.0).max(8.0);
            let y = tools_anchor.top().min(screen.bottom() - 260.0).max(8.0);
            let sub = popup(ui, "tools_menu", pos2(x, y), w, c, |ui| {
                if menu_row(
                    ui,
                    Some(Glyph::Chip),
                    "Monitor risorse",
                    "Maiusc+Esc",
                    false,
                    c,
                ) {
                    self.monitor_open = true;
                    self.pop = Pop::None;
                }
                if menu_row(
                    ui,
                    Some(Glyph::Snow),
                    "Iberna schede inattive",
                    "",
                    false,
                    c,
                ) {
                    out.actions.push(Action::HibernateInactive);
                    self.pop = Pop::None;
                }
                if menu_row(
                    ui,
                    Some(Glyph::Search),
                    "Centro di comando",
                    "Ctrl+K",
                    false,
                    c,
                ) {
                    self.pop = Pop::None;
                    self.palette.show();
                }
                if menu_row(ui, Some(Glyph::Doc), "Sorgente pagina", "", false, c) {
                    out.actions.push(Action::ViewSource);
                    self.pop = Pop::None;
                }
                if menu_row(
                    ui,
                    Some(Glyph::Wrench),
                    "Strumenti sviluppatore",
                    "F12",
                    false,
                    c,
                ) {
                    out.actions.push(Action::DevTools);
                    self.pop = Pop::None;
                }
                separator(ui, c);
                if menu_row(ui, Some(Glyph::Edit), "Aspetto e colori", "", false, c) {
                    self.pop = Pop::None;
                    self.theme_editor_open = true;
                }
                if menu_row(ui, Some(Glyph::Moon), "Tema chiaro/scuro", "", false, c) {
                    out.actions.push(Action::ToggleTheme);
                    self.pop = Pop::None;
                }
                if menu_row(
                    ui,
                    Some(Glyph::Bookmarks),
                    "Barra dei segnalibri",
                    "Ctrl+Maiusc+B",
                    false,
                    c,
                ) {
                    out.actions.push(Action::ToggleBookmarksBar);
                    self.pop = Pop::None;
                }
            });
            main_rect = main_rect.union(sub);
        }
        if self.pop != Pop::Menu {
            self.tools_open = false;
        }
        main_rect
    }
}
