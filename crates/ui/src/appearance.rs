//! Aspetto: tema, preset, schede, densita', raggio angoli, Home e editor dei colori.
//! Lo stesso contenuto vive nel drawer laterale destro (senza barra del titolo) e nella
//! sezione "Aspetto e Home" di `chrust://settings`.

use crate::actions::Action;
use crate::model::{Model, TabLayout, ThemeMode, UiDensity};
use crate::newtab::HomeState;
use crate::theme::{self, Palette, field_label, hex, parse_hex};
use crate::widgets;
use common::settings::Settings;
use egui::{Align2, CornerRadius, Sense, Stroke, StrokeKind, Vec2, pos2};

#[derive(Default)]
pub struct Appearance {
    draft: Option<Palette>,
    hex_edit: [String; 9],
    pub drawer_open: bool,
    /// Buffer dei campi di testo "scritte": [assistente, saluto, segnaposto URL, segnaposto Home].
    labels: Option<[String; 4]>,
}

#[derive(Default)]
pub struct AppearanceResult {
    pub preview: Option<Palette>,
    pub save_theme: Option<Palette>,
    pub reset_theme: bool,
    pub prefs_changed: bool,
    pub closed: bool,
    /// Il drawer e' disegnato (anche durante l'animazione di chiusura).
    pub visible: bool,
}

fn set(key: &str, value: impl Into<String>) -> Action {
    Action::SettingsSet {
        key: key.into(),
        value: value.into(),
    }
}

impl Appearance {
    /// Pulsanti della barra, scritte personalizzate e scala del testo.
    fn bar_section(
        &mut self,
        ui: &mut egui::Ui,
        c: &Palette,
        st: &Settings,
        actions: &mut Vec<Action>,
    ) {
        widgets::section_label(ui, c, "SCALA DEL TESTO E DELL'INTERFACCIA");
        let mut scale = u32::from(st.ui_scale);
        ui.spacing_mut().slider_width = (ui.available_width() - 70.0).clamp(120.0, 260.0);
        let resp = ui.add(
            egui::Slider::new(&mut scale, 85..=125)
                .step_by(5.0)
                .suffix(" %"),
        );
        // applica al rilascio: cambiare la scala durante il trascinamento sposta lo slider
        if resp.drag_stopped() || (resp.changed() && !resp.dragged()) {
            actions.push(set("ui_scale", scale.to_string()));
        }
        ui.add_space(10.0);
        widgets::section_label(ui, c, "PULSANTI DELLA BARRA (tasto destro sulla barra)");
        for (key, label, on) in [
            (
                "tb_sidebar",
                "Mostra/nascondi barra laterale",
                st.tb_sidebar,
            ),
            ("tb_shield", "Badge scudo AdBlock", st.tb_shield),
            ("tb_star", "Stella segnalibro", st.tb_star),
            ("tb_split", "Vista divisa", st.tb_split),
            ("tb_userscript", "Userscript", st.tb_userscript),
            ("tb_rustpass", "Password di RustPass", st.tb_rustpass),
            ("tb_settings", "Impostazioni", st.tb_settings),
            ("tb_avatar", "Avatar profilo", st.tb_avatar),
            ("tb_assistant", "Pulsante Claude", st.tb_assistant),
            (
                "show_ws_strip",
                "Striscia Workspace in alto",
                st.show_ws_strip,
            ),
        ] {
            if let Some(v) = widgets::toggle_row(ui, c, key, label, None, on) {
                actions.push(set(key, v.to_string()));
            }
        }
        ui.add_space(10.0);
        widgets::section_label(ui, c, "SCRITTE PERSONALIZZATE");
        let buf = self.labels.get_or_insert_with(|| {
            [
                st.assistant_label.clone(),
                st.home_greeting.clone(),
                st.url_placeholder.clone(),
                st.home_search_placeholder.clone(),
            ]
        });
        let fields = [
            (
                0,
                "assistant_label",
                "Etichetta del pulsante Claude (vuoto = solo icona)",
                "Claude",
            ),
            (
                1,
                "home_greeting",
                "Saluto sopra la ricerca nella Home",
                "Es. Buongiorno Mario",
            ),
            (
                2,
                "url_placeholder",
                "Testo segnaposto della barra URL",
                "Cerca o digita un indirizzo",
            ),
            (
                3,
                "home_search_placeholder",
                "Testo segnaposto della ricerca nella Home",
                "Cerca sul web o inserisci un indirizzo...",
            ),
        ];
        for (i, key, label, hint) in fields {
            ui.label(egui::RichText::new(label).size(12.0).color(c.text_dim));
            let w = ui.available_width().min(460.0);
            if widgets::text_field(ui, c, &mut buf[i], hint, w, false).changed() {
                actions.push(set(key, buf[i].clone()));
            }
            ui.add_space(4.0);
        }
        ui.label(
            egui::RichText::new("Rinomina scheda: tasto destro su una scheda > Rinomina scheda...")
                .size(11.5)
                .color(c.text_dim),
        );
        ui.add_space(4.0);
        if widgets::secondary_button(ui, c, "Ripristina scritte predefinite").clicked() {
            self.labels = None;
            actions.push(Action::cmd("labels_reset", ""));
        }
    }

    /// Contenuto condiviso. `c` e' la palette effettiva corrente.
    #[allow(clippy::too_many_arguments)]
    pub fn content(
        &mut self,
        ui: &mut egui::Ui,
        c: &Palette,
        model: &mut Model,
        st: &Settings,
        home: &mut HomeState,
        actions: &mut Vec<Action>,
        show_home: bool,
    ) -> AppearanceResult {
        let mut res = AppearanceResult::default();
        let cfg_before = model.ui_cfg.clone();
        let (layout_before, mode_before, bar_before) =
            (model.layout, model.theme, model.bookmarks_bar);

        // ---- tema --------------------------------------------------------------------
        widgets::section_label(ui, c, "TEMA");
        let cur = match model.theme {
            ThemeMode::System => "system",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        };
        if let Some(v) = widgets::segmented(
            ui,
            c,
            "theme_mode",
            &[
                ("system", "Sistema"),
                ("light", "Chiaro"),
                ("dark", "Scuro"),
            ],
            cur,
        ) {
            model.theme = match v.as_str() {
                "light" => ThemeMode::Light,
                "dark" => ThemeMode::Dark,
                _ => ThemeMode::System,
            };
            model.custom_theme = None;
            self.draft = None;
            res.reset_theme = true;
            actions.push(set("theme_preset", ""));
        }
        ui.add_space(8.0);
        widgets::section_label(ui, c, "PRESET TEMI");
        let cell_w = ((ui.available_width() - 16.0) / 3.0).floor();
        for row in theme::PRESETS.chunks(3) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (id, name) in row {
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(cell_w, 52.0), Sense::click());
                    let pal = theme::preset(id);
                    let sel = st.theme_preset == *id;
                    crate::a11y::choice(&resp, &format!("Tema {name}"), sel);
                    let t = ui
                        .ctx()
                        .animate_bool_with_time(resp.id, sel || resp.hovered(), 0.12);
                    let p = ui.painter();
                    let (bg, surf, acc, txt) = pal
                        .map_or((c.bg, c.surface, c.accent, c.text), |p| {
                            (p.bg, p.surface, p.accent, p.text)
                        });
                    p.rect_filled(r, CornerRadius::same(8), bg);
                    let inner = egui::Rect::from_min_max(
                        pos2(r.left() + 8.0, r.top() + 8.0),
                        pos2(r.right() - 8.0, r.top() + 24.0),
                    );
                    p.rect_filled(inner, CornerRadius::same(5), surf);
                    p.rect_filled(
                        egui::Rect::from_min_size(
                            pos2(inner.left() + 5.0, inner.center().y - 2.0),
                            Vec2::new(inner.width() * 0.45, 4.0),
                        ),
                        CornerRadius::same(2),
                        txt.gamma_multiply(0.55),
                    );
                    p.circle_filled(pos2(inner.right() - 8.0, inner.center().y), 4.0, acc);
                    p.text(
                        pos2(r.center().x, r.bottom() - 12.0),
                        Align2::CENTER_CENTER,
                        name,
                        egui::FontId::proportional(11.5),
                        txt,
                    );
                    p.rect_stroke(
                        r,
                        CornerRadius::same(8),
                        Stroke::new(
                            if sel { 2.0 } else { 1.0 },
                            c.border
                                .lerp_to_gamma(c.accent, if sel { 1.0 } else { t * 0.6 }),
                        ),
                        StrokeKind::Inside,
                    );
                    if resp.clicked() {
                        match *id {
                            "chrust-light" => {
                                model.theme = ThemeMode::Light;
                                model.custom_theme = None;
                                res.reset_theme = true;
                                self.draft = None;
                            }
                            "chrust-dark" => {
                                model.theme = ThemeMode::Dark;
                                model.custom_theme = None;
                                res.reset_theme = true;
                                self.draft = None;
                            }
                            "custom" => {}
                            _ => {
                                if let Some(p) = pal {
                                    self.draft = Some(p);
                                    self.hex_edit = Default::default();
                                    model.custom_theme = Some(p);
                                    res.save_theme = Some(p);
                                }
                            }
                        }
                        actions.push(set("theme_preset", *id));
                    }
                }
            });
            ui.add_space(4.0);
        }

        // ---- schede, densita', angoli -----------------------------------------------
        ui.add_space(6.0);
        widgets::section_label(ui, c, "SCHEDE");
        let lay = if model.layout == TabLayout::Vertical {
            "v"
        } else {
            "h"
        };
        if let Some(v) = widgets::segmented(
            ui,
            c,
            "tab_layout",
            &[("v", "Verticali"), ("h", "Orizzontali")],
            lay,
        ) {
            model.layout = if v == "v" {
                TabLayout::Vertical
            } else {
                TabLayout::Horizontal
            };
        }
        ui.add_space(8.0);
        widgets::section_label(ui, c, "DENSITA'");
        let den = match model.ui_cfg.density {
            UiDensity::Compact => "c",
            UiDensity::Normal => "n",
            UiDensity::Comfortable => "a",
        };
        if let Some(v) = widgets::segmented(
            ui,
            c,
            "density",
            &[("c", "Compatta"), ("n", "Normale"), ("a", "Ampia")],
            den,
        ) {
            model.ui_cfg.density = match v.as_str() {
                "n" => UiDensity::Normal,
                "a" => UiDensity::Comfortable,
                _ => UiDensity::Compact,
            };
        }
        ui.add_space(8.0);
        widgets::section_label(ui, c, "RAGGIO ANGOLI");
        ui.spacing_mut().slider_width = (ui.available_width() - 70.0).clamp(120.0, 260.0);
        let mut r = u32::from(model.ui_cfg.corner_radius);
        if ui
            .add(egui::Slider::new(&mut r, 0..=16).suffix(" px"))
            .changed()
        {
            model.ui_cfg.corner_radius = r as u8;
        }
        ui.add_space(8.0);
        widgets::section_label(ui, c, "COLORE PRINCIPALE");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(8.0);
            let current = model.ui_cfg.accent;
            // Automatico = colore del tema (o della foto della Home)
            let auto_r = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
            {
                let (r, resp) = auto_r;
                let p = ui.painter();
                let half = egui::Rect::from_min_max(r.min, pos2(r.center().x, r.max.y));
                p.circle_filled(r.center(), 11.0, c.surface_hover);
                p.with_clip_rect(half)
                    .circle_filled(r.center(), 11.0, c.accent);
                if current.is_none() {
                    p.circle_stroke(r.center(), 13.0, Stroke::new(2.0, c.text));
                }
                crate::a11y::choice(&resp, "Colore del tema", current.is_none());
                if resp.on_hover_text("Colore del tema").clicked() {
                    model.ui_cfg.accent = None;
                }
            }
            for (name, rgb) in crate::model::ACCENTS {
                let col = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
                let p = ui.painter();
                p.circle_filled(r.center(), 11.0, col);
                let on = current == Some(col);
                if on {
                    p.circle_stroke(r.center(), 13.0, Stroke::new(2.0, c.text));
                }
                crate::a11y::choice(&resp, name, on);
                if resp.on_hover_text(name).clicked() {
                    model.ui_cfg.accent = Some(col);
                }
            }
        });
        ui.add_space(6.0);
        for (id, label, val) in [
            (
                "show_home",
                "Pulsante Home",
                &mut model.ui_cfg.show_home_button,
            ),
            (
                "show_ram",
                "RAM nella barra",
                &mut model.ui_cfg.show_ram_badge,
            ),
            ("bm_bar", "Barra Preferiti", &mut model.bookmarks_bar),
        ] {
            widgets::row(ui, c, label, None, |ui| {
                widgets::switch(ui, c, id, val);
            });
        }
        res.prefs_changed = model.ui_cfg != cfg_before
            || model.layout != layout_before
            || model.theme != mode_before
            || model.bookmarks_bar != bar_before;

        // ---- barra e scritte ------------------------------------------------------------
        if show_home {
            ui.add_space(10.0);
            self.bar_section(ui, c, st, actions);
        }

        // ---- Home ---------------------------------------------------------------------
        if show_home {
            ui.add_space(10.0);
            home.options(ui, st, c, actions);
        }

        // ---- editor colori (theme.toml) -----------------------------------------------
        ui.add_space(12.0);
        widgets::section_label(ui, c, "COLORI (theme.toml)");
        let draft = self.draft.get_or_insert(*c);
        let before = *draft;
        widgets::row(ui, c, "Controlli scuri", None, |ui| {
            widgets::switch(ui, c, "draft_dark", &mut draft.dark);
        });
        ui.add_space(2.0);
        let hex_edit = &mut self.hex_edit;
        egui::Grid::new(ui.next_auto_id())
            .num_columns(2)
            .spacing(Vec2::new(18.0, 8.0))
            .show(ui, |ui| {
                for (i, (key, color)) in draft.fields_mut().into_iter().enumerate() {
                    ui.label(egui::RichText::new(field_label(key)).color(c.text));
                    ui.horizontal(|ui| {
                        let text = &mut hex_edit[i];
                        if widgets::swatch(ui, c, ("sw", i), color) {
                            *text = hex(*color);
                        }
                        let focused = ui.memory(|m| m.focused().is_some());
                        if text.is_empty() || (parse_hex(text) != Some(*color) && !focused) {
                            *text = hex(*color);
                        }
                        // 96 px in Consolas: "#FFFFFF" non viene mai tagliato.
                        let r = widgets::text_field(ui, c, text, "#RRGGBB", 96.0, true);
                        if r.changed()
                            && let Some(col) = parse_hex(text)
                        {
                            *color = col;
                        }
                    });
                    ui.end_row();
                }
            });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if widgets::primary_button(ui, c, "Salva theme.toml").clicked() {
                res.save_theme = Some(*draft);
                actions.push(set("theme_preset", "custom"));
            }
            if widgets::secondary_button(ui, c, "Apri file").clicked() {
                actions.push(Action::OpenFolder("theme".into()));
            }
            if widgets::secondary_button(ui, c, "Ripristina predefiniti").clicked() {
                res.reset_theme = true;
                actions.push(set("theme_preset", ""));
            }
        });
        if *draft != before {
            res.preview = Some(*draft);
            if st.theme_preset != "custom" {
                actions.push(set("theme_preset", "custom"));
            }
        }
        if res.reset_theme {
            self.draft = None;
            self.hex_edit = Default::default();
        }
        if res.save_theme.is_some() {
            res.preview = res.save_theme;
        }
        res
    }

    /// Drawer laterale destro, senza barra del titolo, con animazione di scorrimento.
    pub fn drawer(
        &mut self,
        ctx: &egui::Context,
        c: &Palette,
        model: &mut Model,
        st: &Settings,
        home: &mut HomeState,
        actions: &mut Vec<Action>,
    ) -> AppearanceResult {
        let mut res = AppearanceResult::default();
        let id = egui::Id::NULL.with("appearance_drawer");
        let t = ctx.animate_bool_with_time(id, self.drawer_open, 0.18);
        if t <= 0.001 {
            return res;
        }
        res.visible = true;
        let screen = ctx.content_rect();
        let w = 360.0_f32.min(screen.width() - 16.0);
        let x = screen.right() - w - 8.0 + (1.0 - t) * (w + 16.0);
        let top = screen.top() + 82.0;
        let h = (screen.bottom() - top - 12.0).max(200.0);
        let mut close = false;
        egui::Area::new(id.with("area"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(x, top))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(c.surface)
                    .stroke(Stroke::new(1.0, c.border))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(egui::Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_width(w - 32.0);
                        ui.set_height(h - 32.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("Aspetto")
                                    .size(15.0)
                                    .strong()
                                    .color(c.text),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let (r, resp) =
                                        ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                                    crate::a11y::button(&resp, "Chiudi");
                                    if resp.hovered() {
                                        ui.painter().rect_filled(
                                            r,
                                            CornerRadius::same(7),
                                            c.surface_hover,
                                        );
                                    }
                                    crate::icons::close_x(ui.painter(), r, c.text_dim, 5.0);
                                    if resp.clicked() {
                                        close = true;
                                    }
                                },
                            );
                        });
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical()
                            .auto_shrink(false)
                            .show(ui, |ui| {
                                let r = self.content(ui, c, model, st, home, actions, true);
                                res = AppearanceResult { visible: true, ..r };
                            });
                    });
            });
        if close {
            self.drawer_open = false;
        }
        res
    }

    pub fn is_open(&self) -> bool {
        self.drawer_open
    }
}
