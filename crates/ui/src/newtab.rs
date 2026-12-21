//! Home `chrust://newtab`: 100% egui (0 MB di WebView2). Sfondo (preset procedurali o foto
//! dell'utente caricata una sola volta in GPU), orologio, ricerca centrale con dropdown
//! live, griglia "Siti rapidi" personalizzabile e drawer "Personalizza Home".

use crate::actions::Action;
use crate::glyphs::{self, Glyph};
use crate::suggest::{self, Sources, Sug, SuggUi};
use crate::theme::{self, Palette as Colors};
use crate::widgets;
use common::settings::{HomeSite, Settings};
use egui::{
    Align2, Color32, CornerRadius, FontId, Key, Painter, Rect, Sense, Stroke, StrokeKind,
    TextureHandle, Vec2, pos2,
};

pub const TILE_H: f32 = 100.0;
const GAP: f32 = 14.0;

/// (id, nome) dei preset di sfondo, nell'ordine mostrato.
pub const BG_PRESETS: [(&str, &str); 6] = [
    ("", "Default Tema Pulito"),
    ("preset:aurora", "Aurora Nordica"),
    ("preset:twilight", "Crepuscolo Ardesia"),
    ("preset:ocean", "Oceano Profondo"),
    ("preset:sand", "Sabbia Calda"),
    ("preset:carbon", "Notte Carbonio"),
];

struct PresetDef {
    id: &'static str,
    corners: [u32; 4], // tl, tr, bl, br
    glows: &'static [(f32, f32, f32, u32, u8)],
    dark: bool,
}

const PRESET_DEFS: [PresetDef; 5] = [
    PresetDef {
        id: "aurora",
        corners: [0x0B1B2B, 0x123B4A, 0x0E2A3A, 0x1B2F5B],
        glows: &[
            (0.2, 0.15, 0.55, 0x2DD4BF, 46),
            (0.82, 0.3, 0.5, 0x8B5CF6, 44),
            (0.5, 0.95, 0.55, 0x22D3EE, 28),
        ],
        dark: true,
    },
    PresetDef {
        id: "twilight",
        corners: [0x1E2433, 0x3B3358, 0x2A3347, 0x55466B],
        glows: &[
            (0.85, 0.1, 0.55, 0xF59E9E, 34),
            (0.1, 0.9, 0.5, 0x60A5FA, 24),
        ],
        dark: true,
    },
    PresetDef {
        id: "ocean",
        corners: [0x04202F, 0x0A4A6B, 0x021424, 0x0B3A63],
        glows: &[
            (0.7, 0.2, 0.55, 0x38BDF8, 40),
            (0.15, 0.8, 0.5, 0x0EA5E9, 26),
        ],
        dark: true,
    },
    PresetDef {
        id: "sand",
        corners: [0xF6E7CF, 0xF9D8B0, 0xEFD9BC, 0xF2BF94],
        glows: &[
            (0.15, 0.1, 0.55, 0xFFFFFF, 110),
            (0.9, 0.9, 0.45, 0xFB923C, 40),
        ],
        dark: false,
    },
    PresetDef {
        id: "carbon",
        corners: [0x15171B, 0x22252B, 0x0C0D10, 0x1A1C21],
        glows: &[(0.5, 0.0, 0.65, 0x3B4252, 60)],
        dark: true,
    },
];

fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

fn preset(id: &str) -> Option<&'static PresetDef> {
    PRESET_DEFS.iter().find(|p| p.id == id)
}

fn gradient(p: &Painter, r: Rect, [tl, tr, bl, br]: [Color32; 4]) {
    let mut m = egui::Mesh::default();
    m.colored_vertex(r.left_top(), tl);
    m.colored_vertex(r.right_top(), tr);
    m.colored_vertex(r.left_bottom(), bl);
    m.colored_vertex(r.right_bottom(), br);
    m.add_triangle(0, 1, 2);
    m.add_triangle(1, 3, 2);
    p.add(egui::Shape::mesh(m));
}

/// Alone morbido approssimato con cerchi concentrici a bassa opacita'.
fn glow(p: &Painter, center: egui::Pos2, radius: f32, col: Color32, alpha: u8) {
    let steps = 16;
    for i in 0..steps {
        let t = i as f32 / steps as f32;
        let a = (alpha as f32 / steps as f32 * 1.6).round() as u8;
        let c = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), a);
        p.circle_filled(center, radius * (1.0 - t), c);
    }
}

/// Texture della foto + metadati (proporzioni, luminanza media 0..1).
struct Wallpaper {
    key: String,
    tex: TextureHandle,
    aspect: f32,
    luma: f32,
}

/// Sfondo risolto: cosa disegnare e con quale testo.
pub struct Look {
    pub fg: Color32,
    pub dim_fg: Color32,
    /// Riempimento "vetro" di barre e tessere.
    pub glass: Color32,
    pub glass_hover: Color32,
    pub glass_stroke: Color32,
    pub on_bg: bool,
}

#[derive(Default)]
struct EditSite {
    idx: Option<usize>,
    name: String,
    url: String,
}

#[derive(Default)]
pub struct HomeState {
    pub search: String,
    sugg: SuggUi,
    sugs: Vec<Sug>,
    pub customize: bool,
    edit: Option<EditSite>,
    wall: Option<Wallpaper>,
    /// File di sfondo da caricare (l'app decodifica l'immagine e chiama `set_wallpaper`).
    pub want_file: Option<String>,
    dim_edit: Option<u32>,
}

/// Dati forniti dallo `Shell` a ogni frame.
pub struct HomeInput<'a> {
    pub st: &'a Settings,
    pub tz_offset_min: i32,
    pub blocked: u64,
    pub tabs: usize,
    pub saved_mb: f64,
    pub sources: Sources<'a>,
    pub blank: bool,
}

pub struct HomeOut {
    /// Il dropdown o il drawer coprono la pagina (WebView vicine da nascondere).
    pub covering: bool,
}

fn hash(s: &str) -> u32 {
    s.bytes().fold(2166136261u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(16777619)
    })
}

fn badge_color(seed: &str) -> Color32 {
    const PALETTE: [u32; 8] = [
        0x2563EB, 0x16A34A, 0xDC2626, 0xD97706, 0x7C3AED, 0x0891B2, 0xDB2777, 0x475569,
    ];
    rgb(PALETTE[(hash(seed) % 8) as usize])
}

/// (anno, mese, giorno, giorno-settimana 0=lun, ora, minuto) da millisecondi unix + fuso.
pub fn civil(ms: i64, tz_min: i32) -> (i64, u32, u32, u32, u32, u32) {
    let secs = ms.div_euclid(1000) + i64::from(tz_min) * 60;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    // 1970-01-01 era un giovedi' (3 con lunedi' = 0)
    let wd = (days + 3).rem_euclid(7) as u32;
    (y, m, d, wd, (rem / 3600) as u32, (rem % 3600 / 60) as u32)
}

const GIORNI: [&str; 7] = [
    "lunedì",
    "martedì",
    "mercoledì",
    "giovedì",
    "venerdì",
    "sabato",
    "domenica",
];
const MESI: [&str; 12] = [
    "gennaio",
    "febbraio",
    "marzo",
    "aprile",
    "maggio",
    "giugno",
    "luglio",
    "agosto",
    "settembre",
    "ottobre",
    "novembre",
    "dicembre",
];

pub fn date_label(ms: i64, tz_min: i32) -> (String, String) {
    let (_, m, d, wd, h, mi) = civil(ms, tz_min);
    (
        format!("{h:02}:{mi:02}"),
        format!("{} {} {}", GIORNI[wd as usize], d, MESI[(m - 1) as usize]),
    )
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn effective_dim(st: &Settings, edit: Option<u32>) -> f32 {
    f32::from(edit.unwrap_or(u32::from(st.home_dim)).min(80) as u8) / 100.0
}

impl HomeState {
    pub fn set_wallpaper(&mut self, key: String, tex: TextureHandle, aspect: f32, luma: f32) {
        self.wall = Some(Wallpaper {
            key,
            tex,
            aspect,
            luma,
        });
    }

    pub fn wallpaper_key(&self) -> Option<&str> {
        self.wall.as_ref().map(|w| w.key.as_str())
    }

    pub fn clear_wallpaper(&mut self) {
        self.wall = None;
    }

    /// Calcola l'aspetto (colori testo/vetro) in base a sfondo, oscuramento e tema.
    pub fn look(&self, st: &Settings, c: &Colors, dim_edit: Option<u32>) -> Look {
        let dim = effective_dim(st, dim_edit);
        let dark_bg = if let Some(file) = st.home_bg.strip_prefix("file:") {
            self.wall
                .as_ref()
                .filter(|w| w.key == file)
                .is_some_and(|w| w.luma * (1.0 - dim) < 0.55)
        } else if let Some(id) = st.home_bg.strip_prefix("preset:") {
            preset(id).is_some_and(|p| p.dark)
        } else {
            c.dark
        };
        let on_bg = !st.home_bg.is_empty();
        if !on_bg {
            return Look {
                fg: c.text,
                dim_fg: c.text_dim,
                glass: c.surface,
                glass_hover: c.surface_hover,
                glass_stroke: c.border,
                on_bg: false,
            };
        }
        if dark_bg {
            Look {
                fg: Color32::from_rgb(0xF4, 0xF6, 0xFA),
                dim_fg: Color32::from_rgb(0xC3, 0xCA, 0xD8),
                glass: Color32::from_rgba_unmultiplied(18, 22, 30, 150),
                glass_hover: Color32::from_rgba_unmultiplied(40, 48, 62, 190),
                glass_stroke: Color32::from_rgba_unmultiplied(255, 255, 255, 46),
                on_bg: true,
            }
        } else {
            Look {
                fg: Color32::from_rgb(0x1A, 0x1D, 0x24),
                dim_fg: Color32::from_rgb(0x4B, 0x52, 0x60),
                glass: Color32::from_rgba_unmultiplied(255, 255, 255, 170),
                glass_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 215),
                glass_stroke: Color32::from_rgba_unmultiplied(0, 0, 0, 36),
                on_bg: true,
            }
        }
    }

    /// Disegna lo sfondo scelto dentro `rect`.
    pub fn paint_background(
        &self,
        p: &Painter,
        rect: Rect,
        st: &Settings,
        c: &Colors,
        dim_edit: Option<u32>,
    ) {
        let dim = effective_dim(st, dim_edit);
        if let Some(file) = st.home_bg.strip_prefix("file:") {
            p.rect_filled(rect, 0.0, Color32::from_gray(0x10));
            if let Some(w) = self.wall.as_ref().filter(|w| w.key == file) {
                let ra = rect.width() / rect.height().max(1.0);
                let (u0, u1, v0, v1) = if w.aspect > ra {
                    let u = (1.0 - ra / w.aspect) / 2.0;
                    (u, 1.0 - u, 0.0, 1.0)
                } else {
                    let v = (1.0 - w.aspect / ra) / 2.0;
                    (0.0, 1.0, v, 1.0 - v)
                };
                p.image(
                    w.tex.id(),
                    rect,
                    Rect::from_min_max(pos2(u0, v0), pos2(u1, v1)),
                    Color32::WHITE,
                );
            }
            if dim > 0.0 {
                p.rect_filled(rect, 0.0, Color32::from_black_alpha((dim * 255.0) as u8));
            }
        } else if let Some(def) = st.home_bg.strip_prefix("preset:").and_then(preset) {
            let [tl, tr, bl, br] = def.corners.map(rgb);
            gradient(p, rect, [tl, tr, bl, br]);
            let clip = p.with_clip_rect(rect);
            for (fx, fy, fr, col, a) in def.glows {
                glow(
                    &clip,
                    pos2(
                        rect.left() + rect.width() * fx,
                        rect.top() + rect.height() * fy,
                    ),
                    rect.width().max(rect.height()) * fr,
                    rgb(*col),
                    *a,
                );
            }
            if dim > 0.0 {
                p.rect_filled(rect, 0.0, Color32::from_black_alpha((dim * 120.0) as u8));
            }
        } else {
            gradient(
                p,
                rect,
                [
                    c.surface,
                    c.surface,
                    c.bg.lerp_to_gamma(c.surface, 0.5),
                    c.bg,
                ],
            );
        }
    }

    /// Pagina completa. `rect` = corpo del pannello.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        input: &HomeInput,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) -> HomeOut {
        let st = input.st;
        self.want_file = st
            .home_bg
            .strip_prefix("file:")
            .filter(|f| self.wall.as_ref().is_none_or(|w| w.key != *f))
            .map(str::to_string);
        let painter = ui.painter().with_clip_rect(rect);
        self.paint_background(&painter, rect, st, c, self.dim_edit);
        if input.blank {
            self.customize_button(ui, rect, c, &self.look(st, c, self.dim_edit));
            return HomeOut {
                covering: self.drawer(ui, rect, st, c, actions),
            };
        }
        let look = self.look(st, c, self.dim_edit);
        let ctx = ui.ctx().clone();

        // ---- misure --------------------------------------------------------------
        let (col_w, search_w, cols, tile_w) = home_columns(rect.width());
        let clock_h = if st.home_show_clock { 104.0 } else { 0.0 };
        let sites = self.visible_sites(&st.home_sites);
        let n_tiles = if st.home_show_sites {
            sites.len() + 1
        } else {
            0
        };
        let rows = n_tiles.div_ceil(cols);
        let grid_h = if rows == 0 {
            0.0
        } else {
            rows as f32 * TILE_H + (rows as f32 - 1.0) * GAP
        };
        let stats_h = if st.home_show_stats { 44.0 } else { 0.0 };
        let greeting = st.home_greeting.trim();
        let greet_h = if greeting.is_empty() { 0.0 } else { 46.0 };
        let block = clock_h + greet_h + 46.0 + if rows > 0 { 36.0 + grid_h } else { 0.0 } + stats_h;
        let top = rect.top() + ((rect.height() - block) * 0.32).max(28.0);
        let cx = rect.center().x;
        let mut y = top;

        // ---- orologio e data -----------------------------------------------------
        if st.home_show_clock {
            let (time, date) = date_label(now_ms(), input.tz_offset_min);
            painter.text(
                pos2(cx, y + 34.0),
                Align2::CENTER_CENTER,
                time,
                FontId::proportional(60.0 * (rect.width() / 360.0).clamp(0.6, 1.0)),
                look.fg,
            );
            painter.text(
                pos2(cx, y + 82.0),
                Align2::CENTER_CENTER,
                date,
                FontId::proportional(15.0),
                look.dim_fg,
            );
            // un solo repaint al cambio di minuto: a riposo 0% CPU
            let secs = (now_ms() / 1000).rem_euclid(60) as u64;
            ctx.request_repaint_after(std::time::Duration::from_secs(61 - secs));
            y += clock_h;
        }

        // ---- saluto personalizzato ----------------------------------------------------
        if !greeting.is_empty() {
            let shown: String = greeting.chars().take(80).collect();
            painter.text(
                pos2(cx, y + 18.0),
                Align2::CENTER_CENTER,
                shown,
                FontId::proportional(26.0),
                look.fg,
            );
            y += greet_h;
        }

        // ---- barra di ricerca centrale ---------------------------------------------
        let search_rect =
            Rect::from_min_size(pos2(cx - search_w / 2.0, y), Vec2::new(search_w, 46.0));
        self.search_bar(ui, search_rect, input, c, &look, actions);
        y += 46.0 + 36.0;

        // ---- siti rapidi -----------------------------------------------------------
        if st.home_show_sites {
            let x0 = cx - col_w / 2.0 - 0.0;
            let total_w = cols as f32 * tile_w + (cols as f32 - 1.0) * GAP;
            let x0 = if n_tiles >= cols {
                x0 + (col_w - total_w) / 2.0
            } else {
                // riga incompleta centrata
                let w = n_tiles as f32 * tile_w + (n_tiles as f32 - 1.0) * GAP;
                cx - w / 2.0
            };
            for (n, entry) in sites
                .iter()
                .map(|e| Some(*e))
                .chain(std::iter::once(None))
                .enumerate()
            {
                let (row, col) = (n / cols, n % cols);
                // centra l'ultima riga
                let in_row = if row == rows - 1 {
                    n_tiles - row * cols
                } else {
                    cols
                };
                let row_w = in_row as f32 * tile_w + (in_row as f32 - 1.0) * GAP;
                let rx = cx - row_w / 2.0 + col as f32 * (tile_w + GAP);
                let _ = x0;
                let r = Rect::from_min_size(
                    pos2(rx, y + row as f32 * (TILE_H + GAP)),
                    Vec2::new(tile_w, TILE_H),
                );
                self.tile(ui, r, entry, c, &look, actions);
            }
            y += grid_h + 18.0;
        }

        // ---- statistiche compatte ----------------------------------------------------
        if st.home_show_stats {
            let txt = format!(
                "{} tracker bloccati   ·   {} schede aperte   ·   {:.0} MB di RAM risparmiata",
                input.blocked, input.tabs, input.saved_mb
            );
            let g = painter.layout_no_wrap(txt, FontId::proportional(12.5), look.dim_fg);
            let r = Rect::from_center_size(pos2(cx, y + 14.0), g.size() + Vec2::new(28.0, 12.0));
            painter.rect_filled(r, CornerRadius::same(16), look.glass);
            painter.rect_stroke(
                r,
                CornerRadius::same(16),
                Stroke::new(1.0, look.glass_stroke),
                StrokeKind::Inside,
            );
            painter.galley(r.center() - g.size() / 2.0, g, look.dim_fg);
        }

        self.customize_button(ui, rect, c, &look);
        let drawer = self.drawer(ui, rect, st, c, actions);
        let editing = self.edit_dialog(&ctx, c, actions);
        HomeOut {
            covering: drawer || editing || (self.sugg.open && !self.sugs.is_empty()),
        }
    }

    /// Indici originali ordinati: prima i siti fissati.
    fn visible_sites<'a>(&self, sites: &'a [HomeSite]) -> Vec<(usize, &'a HomeSite)> {
        let mut v: Vec<(usize, &HomeSite)> = sites.iter().enumerate().collect();
        v.sort_by_key(|(_, s)| !s.pinned);
        v
    }

    pub fn set_search(&mut self, ctx: &egui::Context, text: String) {
        self.search = text;
        let now = ctx.input(|i| i.time);
        self.sugg.edited(now, &self.search);
        ctx.memory_mut(|m| m.request_focus(egui::Id::NULL.with("home_search")));
    }

    fn search_bar(
        &mut self,
        ui: &mut egui::Ui,
        r: Rect,
        input: &HomeInput,
        c: &Colors,
        look: &Look,
        actions: &mut Vec<Action>,
    ) {
        let ctx = ui.ctx().clone();
        let id = egui::Id::NULL.with("home_search");
        let focused = ctx.memory(|m| m.has_focus(id));
        let hv = ctx.animate_bool_with_time(id.with("f"), focused, 0.14);
        let p = ui.painter();
        p.rect_filled(r, CornerRadius::same(14), look.glass);
        p.rect_stroke(
            r,
            CornerRadius::same(14),
            Stroke::new(
                1.0 + 0.5 * hv,
                look.glass_stroke.lerp_to_gamma(c.accent, hv),
            ),
            StrokeKind::Inside,
        );
        // icona del motore di ricerca: cerchio colorato con l'iniziale
        let engine = input.st.search_engine.as_str();
        let (letter, col) = match engine {
            "duckduckgo" => ("D", rgb(0xDE5833)),
            "bing" => ("B", rgb(0x0C8484)),
            "brave" => ("B", rgb(0xFB542B)),
            "ecosia" => ("E", rgb(0x36ACB3)),
            "custom" => ("•", rgb(0x64748B)),
            _ => ("G", rgb(0x4285F4)),
        };
        let ic = pos2(r.left() + 26.0, r.center().y);
        p.circle_filled(ic, 12.0, col);
        p.text(
            ic,
            Align2::CENTER_CENTER,
            letter,
            FontId::proportional(13.0),
            Color32::WHITE,
        );
        let text_rect = Rect::from_min_max(
            pos2(r.left() + 48.0, r.top() + 4.0),
            pos2(r.right() - 16.0, r.bottom() - 4.0),
        );
        // clic sulla pillola -> focus
        let pill = ui.interact(r, id.with("pill"), Sense::click());
        crate::a11y::button(&pill, "Cerca o digita un indirizzo");
        if pill.clicked() {
            ctx.memory_mut(|m| m.request_focus(id));
        }
        // suggerimenti sul testo digitato
        self.sugs = if self.sugg.open {
            suggest::build(&self.sugg.typed, &input.sources)
        } else {
            Vec::new()
        };
        if focused {
            let kr = self.sugg.keys(&ctx, &self.sugs);
            if let Some(f) = kr.fill {
                self.search = f;
            }
        }
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("home_search_ui")
                .max_rect(text_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let resp = child.add_sized(
            text_rect.size(),
            egui::TextEdit::singleline(&mut self.search)
                .id(id)
                .frame(egui::Frame::NONE)
                .hint_text(if input.st.home_search_placeholder.trim().is_empty() {
                    "Cerca sul web o inserisci un indirizzo..."
                } else {
                    input.st.home_search_placeholder.trim()
                })
                .font(FontId::proportional(15.0))
                .text_color(look.fg)
                .align(egui::Align2::LEFT_CENTER)
                .margin(egui::Margin::symmetric(2, 4))
                .desired_width(text_rect.width()),
        );
        if resp.changed() {
            let now = ctx.input(|i| i.time);
            self.sugg.edited(now, &self.search);
        }
        resp.context_menu(|ui| {
            ui.set_min_width(188.0);
            let has_text = !self.search.is_empty();
            if ui
                .add_enabled(has_text, egui::Button::new("Taglia"))
                .clicked()
            {
                actions.push(Action::CopyText(std::mem::take(&mut self.search)));
                self.sugg.close();
                ui.close();
            }
            if ui
                .add_enabled(has_text, egui::Button::new("Copia"))
                .clicked()
            {
                actions.push(Action::CopyText(self.search.clone()));
                ui.close();
            }
            if ui.button("Incolla").clicked() {
                actions.push(Action::ClipboardPaste {
                    home: true,
                    go: false,
                });
                ui.close();
            }
            if ui.button("Incolla e cerca").clicked() {
                actions.push(Action::ClipboardPaste {
                    home: true,
                    go: true,
                });
                ui.close();
            }
            if has_text {
                ui.separator();
                if ui.button("Cancella").clicked() {
                    self.search.clear();
                    self.sugg.close();
                    ui.close();
                }
            }
        });
        if !resp.has_focus() && self.sugg.open {
            let over = ctx
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|pt| self.sugg.rect.expand(2.0).contains(pt));
            if !over {
                self.sugg.close();
            }
        }
        if resp.lost_focus() && ctx.input(|i| i.key_pressed(Key::Enter)) {
            let (alt, shift) =
                ctx.input(|i| (i.modifiers.alt || i.modifiers.command, i.modifiers.shift));
            let chosen = self.sugg.selected.and_then(|i| self.sugs.get(i)).cloned();
            let input_text = chosen
                .as_ref()
                .map_or_else(|| self.search.clone(), |s| s.target.clone());
            if let Some(Sug {
                kind: suggest::SugKind::Tab(tab),
                ..
            }) = chosen
                && !alt
            {
                actions.push(Action::Activate(tab));
            } else if !input_text.trim().is_empty() {
                actions.push(Action::Navigate {
                    input: input_text,
                    new_tab: alt,
                    split: shift,
                });
            }
            self.search.clear();
            self.sugg.close();
        }
        if resp.has_focus() && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.sugg.close();
            resp.surrender_focus();
        }
        if let Some(q) = self.sugg.pump(&ctx, input.st.suggest_google) {
            actions.push(Action::SuggestFetch(q));
        }
        if self.sugg.open && !self.sugs.is_empty() {
            let (rect, picked) = suggest::draw(
                &ctx,
                id.with("dropdown"),
                c,
                r,
                &self.sugs,
                self.sugg.selected,
            );
            self.sugg.rect = rect;
            if let Some(pk) = picked
                && let Some(s) = self.sugs.get(pk.index).cloned()
            {
                if let suggest::SugKind::Tab(tab) = s.kind {
                    actions.push(Action::Activate(tab));
                } else {
                    actions.push(Action::Navigate {
                        input: s.target,
                        new_tab: false,
                        split: false,
                    });
                }
                self.search.clear();
                self.sugg.close();
            }
        }
    }

    fn tile(
        &mut self,
        ui: &mut egui::Ui,
        r: Rect,
        entry: Option<(usize, &HomeSite)>,
        c: &Colors,
        look: &Look,
        actions: &mut Vec<Action>,
    ) {
        let key = entry.map_or(usize::MAX, |(i, _)| i);
        let id = egui::Id::NULL.with(("home_tile", key));
        let resp = ui.interact(r, id, Sense::click());
        crate::a11y::button(
            &resp,
            entry.map_or("Aggiungi sito", |(_, s)| s.name.as_str()),
        );
        let t = ui
            .ctx()
            .animate_bool_with_time(id.with("h"), resp.hovered(), 0.14);
        let lift = -3.0 * t;
        let rr = r.translate(Vec2::new(0.0, lift));
        let p = ui.painter();
        let Some((idx, site)) = entry else {
            // tessera "+ Aggiungi sito"
            p.rect_filled(
                rr,
                CornerRadius::same(14),
                look.glass.lerp_to_gamma(look.glass_hover, t),
            );
            p.rect_stroke(
                rr,
                CornerRadius::same(14),
                Stroke::new(1.0, look.glass_stroke),
                StrokeKind::Inside,
            );
            let ic =
                Rect::from_center_size(pos2(rr.center().x, rr.top() + 38.0), Vec2::splat(26.0));
            glyphs::draw(p, ic, look.dim_fg, Glyph::Plus);
            p.text(
                pos2(rr.center().x, rr.bottom() - 22.0),
                Align2::CENTER_CENTER,
                "Aggiungi sito",
                FontId::proportional(12.5),
                look.dim_fg,
            );
            if resp.clicked() {
                self.edit = Some(EditSite::default());
            }
            return;
        };
        p.rect_filled(
            rr,
            CornerRadius::same(14),
            look.glass.lerp_to_gamma(look.glass_hover, t),
        );
        p.rect_stroke(
            rr,
            CornerRadius::same(14),
            Stroke::new(1.0, look.glass_stroke.lerp_to_gamma(c.accent, t * 0.7)),
            StrokeKind::Inside,
        );
        let seed = if site.name.is_empty() {
            &site.url
        } else {
            &site.name
        };
        let centre = pos2(rr.center().x, rr.top() + 38.0);
        p.circle_filled(centre, 21.0, badge_color(seed));
        let initial = seed
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_start_matches("www.")
            .chars()
            .next()
            .map_or("?".to_string(), |ch| ch.to_uppercase().to_string());
        p.text(
            centre,
            Align2::CENTER_CENTER,
            initial,
            FontId::proportional(20.0),
            Color32::WHITE,
        );
        let title: String = site.name.chars().take(16).collect();
        p.text(
            pos2(rr.center().x, rr.bottom() - 20.0),
            Align2::CENTER_CENTER,
            title,
            FontId::proportional(12.5),
            look.fg,
        );
        if site.pinned {
            let pr =
                Rect::from_center_size(pos2(rr.left() + 14.0, rr.top() + 14.0), Vec2::splat(14.0));
            glyphs::draw(p, pr, look.dim_fg, Glyph::Pin);
        }
        if resp.clicked() {
            actions.push(Action::Navigate {
                input: site.url.clone(),
                new_tab: false,
                split: false,
            });
        }
        // menu "⋯" in alto a destra, visibile in hover
        let mb =
            Rect::from_center_size(pos2(rr.right() - 15.0, rr.top() + 15.0), Vec2::splat(22.0));
        let mresp = ui.interact(mb, id.with("menu"), Sense::click());
        crate::a11y::button(&mresp, "Opzioni collegamento");
        if t > 0.01 || mresp.hovered() {
            let p = ui.painter();
            if mresp.hovered() {
                p.rect_filled(mb, CornerRadius::same(7), look.glass_hover);
            }
            for dx in [-5.0, 0.0, 5.0] {
                p.circle_filled(
                    mb.center() + Vec2::new(dx, 0.0),
                    1.6,
                    look.dim_fg.gamma_multiply(t.max(0.4)),
                );
            }
        }
        let url = site.url.clone();
        let name = site.name.clone();
        let pinned = site.pinned;
        egui::Popup::menu(&mresp).show(|ui| {
            ui.set_min_width(150.0);
            if ui.button("Modifica").clicked() {
                self.edit = Some(EditSite {
                    idx: Some(idx),
                    name: name.clone(),
                    url: url.clone(),
                });
                ui.close();
            }
            if ui
                .button(if pinned { "Non fissare" } else { "Fissa" })
                .clicked()
            {
                actions.push(Action::cmd("home_site_pin", idx.to_string()));
                ui.close();
            }
            if ui.button("Rimuovi").clicked() {
                actions.push(Action::cmd("home_site_remove", idx.to_string()));
                ui.close();
            }
        });
    }

    fn edit_dialog(&mut self, ctx: &egui::Context, c: &Colors, actions: &mut Vec<Action>) -> bool {
        let Some(mut e) = self.edit.take() else {
            return false;
        };
        let mut keep = true;
        egui::Window::new("home_site_edit")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(
                egui::Frame::popup(&ctx.global_style())
                    .fill(c.surface)
                    .stroke(Stroke::new(1.0, c.border))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(18)),
            )
            .show(ctx, |ui| {
                ui.set_width(340.0);
                ui.label(
                    egui::RichText::new(if e.idx.is_some() {
                        "Modifica sito"
                    } else {
                        "Aggiungi sito"
                    })
                    .size(15.0)
                    .strong()
                    .color(c.text),
                );
                ui.add_space(8.0);
                widgets::section_label(ui, c, "Nome");
                widgets::text_field(ui, c, &mut e.name, "Nome", 340.0, false);
                ui.add_space(4.0);
                widgets::section_label(ui, c, "Indirizzo");
                widgets::text_field(ui, c, &mut e.url, "https://esempio.it", 340.0, false);
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let ok = !e.url.trim().is_empty();
                    if ui
                        .add_enabled_ui(ok, |ui| widgets::primary_button(ui, c, "Salva"))
                        .inner
                        .clicked()
                    {
                        let idx = e.idx.map_or("new".to_string(), |i| i.to_string());
                        actions.push(Action::cmd(
                            "home_site_save",
                            format!("{idx}\t{}\t{}", e.name.trim(), e.url.trim()),
                        ));
                        keep = false;
                    }
                    if widgets::secondary_button(ui, c, "Annulla").clicked() {
                        keep = false;
                    }
                });
            });
        if keep {
            self.edit = Some(e);
        }
        true
    }

    fn customize_button(&mut self, ui: &mut egui::Ui, rect: Rect, c: &Colors, look: &Look) {
        let label = "Personalizza Home";
        let g = ui
            .painter()
            .layout_no_wrap(label.into(), FontId::proportional(12.5), look.fg);
        let w = g.size().x + 44.0;
        let r = Rect::from_min_size(
            pos2(rect.right() - w - 18.0, rect.bottom() - 18.0 - 34.0),
            Vec2::new(w, 34.0),
        );
        let id = egui::Id::NULL.with("home_customize_btn");
        let resp = ui.interact(r, id, Sense::click());
        crate::a11y::button(&resp, "Personalizza Home");
        let t =
            ui.ctx()
                .animate_bool_with_time(id.with("h"), resp.hovered() || self.customize, 0.14);
        let p = ui.painter();
        let base = if look.on_bg { look.glass } else { c.surface };
        let hov = if look.on_bg {
            look.glass_hover
        } else {
            c.surface_hover
        };
        p.rect_filled(r, CornerRadius::same(17), base.lerp_to_gamma(hov, t));
        p.rect_stroke(
            r,
            CornerRadius::same(17),
            Stroke::new(1.0, look.glass_stroke),
            StrokeKind::Inside,
        );
        glyphs::draw(
            p,
            Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), Vec2::splat(16.0)),
            look.fg,
            Glyph::Equalize,
        );
        p.text(
            pos2(r.left() + 34.0, r.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(12.5),
            look.fg,
        );
        if resp.clicked() {
            self.customize = !self.customize;
        }
    }

    /// Drawer laterale destro "Personalizza Home" (senza barra del titolo).
    fn drawer(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        st: &Settings,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) -> bool {
        let ctx = ui.ctx().clone();
        let id = egui::Id::NULL.with("home_drawer");
        let t = ctx.animate_bool_with_time(id, self.customize, 0.18);
        if t <= 0.001 {
            return false;
        }
        let w = 330.0_f32.min(rect.width() - 24.0);
        let x = rect.right() - 12.0 - w + (1.0 - t) * (w + 24.0);
        let area_rect = Rect::from_min_size(
            pos2(x, rect.top() + 12.0),
            Vec2::new(w, rect.height() - 24.0),
        );
        let mut close = false;
        egui::Area::new(id.with("area"))
            .order(egui::Order::Foreground)
            .fixed_pos(area_rect.min)
            .show(&ctx, |ui| {
                egui::Frame::new()
                    .fill(c.surface)
                    .stroke(Stroke::new(1.0, c.border))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(egui::Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_width(w - 32.0);
                        ui.set_height(area_rect.height() - 32.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("Personalizza Home")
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
                        ui.add_space(6.0);
                        egui::ScrollArea::vertical()
                            .auto_shrink(false)
                            .show(ui, |ui| self.options(ui, st, c, actions));
                    });
            });
        if close {
            self.customize = false;
        }
        t > 0.001
    }

    /// Opzioni dello sfondo e dei widget della Home (drawer e Impostazioni > Aspetto).
    pub fn options(
        &mut self,
        ui: &mut egui::Ui,
        st: &Settings,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        widgets::section_label(ui, c, "SFONDO");
        // anteprima
        let pw = ui.available_width();
        let (pr, _) = ui.allocate_exact_size(Vec2::new(pw, pw * 0.5), Sense::hover());
        let clip = ui.painter().with_clip_rect(pr);
        self.paint_background(&clip, pr, st, c, self.dim_edit);
        ui.painter().rect_stroke(
            pr,
            CornerRadius::same(8),
            Stroke::new(1.0, c.border),
            StrokeKind::Inside,
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if widgets::primary_button(ui, c, "Sfoglia immagine...").clicked() {
                actions.push(Action::cmd("pick_wallpaper", ""));
            }
            if st.home_bg.starts_with("file:")
                && widgets::secondary_button(ui, c, "Rimuovi").clicked()
            {
                actions.push(Action::cmd("remove_wallpaper", ""));
            }
        });
        ui.add_space(8.0);
        widgets::section_label(ui, c, "PRESET");
        let n = 3;
        let gap = 8.0;
        let cell_w = (ui.available_width() - gap * (n as f32 - 1.0)) / n as f32;
        for row in BG_PRESETS.chunks(n) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (pid, name) in row {
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(cell_w, 54.0), Sense::click());
                    crate::a11y::button(&resp, &format!("Sfondo {name}"));
                    let mut fake = st.clone();
                    fake.home_bg = (*pid).to_string();
                    let clip = ui.painter().with_clip_rect(r);
                    self.paint_background(&clip, r, &fake, c, Some(0));
                    let sel = st.home_bg == *pid;
                    let t = ui
                        .ctx()
                        .animate_bool_with_time(resp.id, sel || resp.hovered(), 0.12);
                    ui.painter().rect_stroke(
                        r,
                        CornerRadius::same(8),
                        Stroke::new(
                            1.0 + 1.5 * if sel { 1.0 } else { 0.0 },
                            c.border
                                .lerp_to_gamma(c.accent, if sel { 1.0 } else { t * 0.6 }),
                        ),
                        StrokeKind::Inside,
                    );
                    let short = name.split(' ').next().unwrap_or(name);
                    let lk = if pid.is_empty() {
                        c.text
                    } else if preset(pid.trim_start_matches("preset:")).is_some_and(|p| !p.dark) {
                        Color32::from_gray(0x20)
                    } else {
                        Color32::WHITE
                    };
                    ui.painter().text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        short,
                        FontId::proportional(11.5),
                        lk,
                    );
                    if resp.on_hover_text(*name).clicked() {
                        actions.push(set("home_bg", *pid));
                    }
                }
            });
            ui.add_space(gap - 4.0);
        }
        if let Some(v) = widgets::toggle_row(
            ui,
            c,
            "newtab_blank",
            "Pagina minima",
            Some("Nuova scheda vuota, senza ricerca e siti"),
            st.newtab_blank,
        ) {
            actions.push(set("newtab_blank", v.to_string()));
        }
        ui.add_space(4.0);
        widgets::section_label(ui, c, "OSCURAMENTO SFONDO");
        let mut v = self.dim_edit.unwrap_or(u32::from(st.home_dim));
        ui.spacing_mut().slider_width = ui.available_width() - 70.0;
        let resp = ui.add(egui::Slider::new(&mut v, 0..=80).suffix("%"));
        if resp.changed() {
            self.dim_edit = Some(v);
        }
        let commit = resp.drag_stopped()
            || (resp.lost_focus() && self.dim_edit.is_some())
            || (resp.changed() && !resp.dragged() && !resp.has_focus());
        if commit && let Some(v) = self.dim_edit.take() {
            actions.push(set("home_dim", v.to_string()));
        }
        if let Some(v) = widgets::toggle_row(
            ui,
            c,
            "theme_from_wallpaper",
            "Colori del browser dalla foto",
            Some("Barre, menu e pulsanti prendono i colori dello sfondo"),
            st.theme_from_wallpaper,
        ) {
            actions.push(set("theme_from_wallpaper", v.to_string()));
        }
        ui.add_space(8.0);
        widgets::section_label(ui, c, "WIDGET");
        for (key, label, cur) in [
            ("home_show_clock", "Orologio e data", st.home_show_clock),
            ("home_show_sites", "Siti rapidi", st.home_show_sites),
            (
                "home_show_stats",
                "Statistiche compatte",
                st.home_show_stats,
            ),
        ] {
            if let Some(v) = widgets::toggle_row(ui, c, key, label, None, cur) {
                actions.push(set(key, v.to_string()));
            }
        }
    }
}

fn set(key: &str, value: impl Into<String>) -> Action {
    Action::SettingsSet {
        key: key.into(),
        value: value.into(),
    }
}

/// Colore del testo sulla Home per i test.
#[allow(dead_code)]
pub fn contrast_ok(look: &Look, c: &Colors) -> bool {
    theme::contrast(
        look.fg,
        if c.dark {
            Color32::BLACK
        } else {
            Color32::WHITE
        },
    ) > 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates() {
        // 2026-12-18 12:30 UTC e' un venerdi'
        let ms = 1_797_597_000_000;
        let (y, m, d, wd, h, mi) = civil(ms, 0);
        assert_eq!((y, m, d, h, mi), (2026, 12, 18, 12, 30));
        assert_eq!(GIORNI[wd as usize], "venerdì");
        let (_, _, d2, _, h2, _) = civil(ms, 120);
        assert_eq!((d2, h2), (18, 14));
        // 1970-01-01 giovedi'
        assert_eq!(civil(0, 0).3, 3);
    }

    #[test]
    fn site_order_puts_pinned_first() {
        let st = HomeState::default();
        let mut a = HomeSite::new("a", "https://a.it");
        let b = HomeSite::new("b", "https://b.it");
        a.pinned = false;
        let mut c2 = HomeSite::new("c", "https://c.it");
        c2.pinned = true;
        let sites = vec![a, b, c2];
        let v = st.visible_sites(&sites);
        assert_eq!(v[0].0, 2);
        assert_eq!(v[1].0, 0);
    }
}

/// Misure della Home per una larghezza: (colonna, barra di ricerca, colonne, riquadro sito).
/// Tutto resta dentro il riquadro, anche stretto (vista divisa a piu' riquadri).
fn home_columns(width: f32) -> (f32, f32, usize, f32) {
    let col_w = (width - 24.0).clamp(64.0, 820.0);
    let search_w = col_w.min(640.0);
    // due colonne finche' i riquadri dei siti restano larghi almeno 64 px, poi una
    let min_cols = if col_w >= 2.0 * 64.0 + GAP { 2 } else { 1 };
    let cols = (((col_w + GAP) / (120.0 + GAP)).floor() as usize).clamp(min_cols, 6);
    let tile_w = ((col_w - GAP * (cols as f32 - 1.0)) / cols as f32).min(132.0);
    (col_w, search_w, cols, tile_w)
}

#[cfg(test)]
mod narrow_tests {
    use super::*;

    #[test]
    fn home_fits_narrow_panes() {
        for w in [
            100.0_f32, 140.0, 182.0, 220.0, 262.0, 330.0, 480.0, 800.0, 1400.0,
        ] {
            let (_, search_w, cols, tile_w) = home_columns(w);
            let grid = cols as f32 * tile_w + (cols as f32 - 1.0) * GAP;
            assert!(search_w <= w - 24.0 + 0.5, "ricerca {search_w} in {w}");
            assert!(grid <= w - 24.0 + 0.5, "siti {grid} in {w}");
            assert!(tile_w >= 64.0, "riquadri troppo piccoli a {w}: {tile_w}");
        }
    }
}
