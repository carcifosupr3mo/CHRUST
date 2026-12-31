//! Striscia workspace, barra di navigazione unificata, sidebar a gruppi e cornici dei pannelli.

use super::popups::{Pop, menu_row, menu_row_dot};
use super::{AppBar, Shell, ShellOutput, host_letter, pane_rects, split_span};
use crate::actions::Action;
use crate::glyphs::{self, Glyph};
use crate::model::{Model, NativePage, SplitDir, TabId, TabLayout, TabModel, TabState};
use crate::theme::Palette as Colors;
use egui::{
    Align2, Color32, CornerRadius, FontId, Key, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
    pos2,
};

pub(super) const WS_STRIP_H: f32 = 38.0;
pub(super) const TOOLBAR_H: f32 = 44.0;
pub(super) const SIDEBAR_W: f32 = 228.0;
pub(super) const RIGHT_W: f32 = 272.0;
/// Larghezza del pannello di Claude: una chat ha bisogno di piu' spazio.
pub(super) const CLAUDE_W: f32 = 360.0;
pub(super) const RIGHT_COLLAPSED_W: f32 = 36.0;
const PANE_HEADER_H: f32 = 34.0;
const PANE_PAD: f32 = 7.0;
const PANE_RADIUS: u8 = 10;

pub(super) fn ws_strip_fill(c: &Colors) -> Color32 {
    if c.dark {
        Color32::from_rgb(0x0D, 0x10, 0x17)
    } else {
        Color32::from_rgb(0xDE, 0xE4, 0xF0)
    }
}

/// Sfondo della toolbar e della scheda attiva in stile Chrome.
/// Colore del testo di un gruppo leggibile sul tema: piu' chiaro sullo scuro, piu' scuro sul
/// chiaro.
pub(super) fn group_fg(rgb: [u8; 3], dark: bool) -> Color32 {
    let mix = |v: u8, to: f32, k: f32| (f32::from(v) + (to - f32::from(v)) * k).round() as u8;
    let (to, k) = if dark { (255.0, 0.45) } else { (0.0, 0.55) };
    Color32::from_rgb(mix(rgb[0], to, k), mix(rgb[1], to, k), mix(rgb[2], to, k))
}

fn saved_count(model: &Model, group: &str) -> usize {
    model
        .saved_groups
        .get(&(model.active_ws.clone(), group.to_string()))
        .map_or(0, Vec::len)
}

fn closed_group_tip(model: &Model, group: &str) -> String {
    let n = saved_count(model, group);
    let what = if n == 1 { "sito" } else { "siti" };
    format!("Gruppo {group}: salvato, {n} {what}\nClic: riapri · Tasto destro: opzioni")
}

fn closed_group_menu(ui: &mut egui::Ui, group: &str, c: &Colors, out: &mut ShellOutput) {
    ui.set_min_width(210.0);
    if menu_row(ui, Some(Glyph::Folder), "Apri gruppo", "", false, c) {
        out.actions.push(Action::OpenGroup(group.to_string()));
        ui.close();
    }
    if menu_row(
        ui,
        Some(Glyph::Trash),
        "Elimina gruppo salvato",
        "",
        true,
        c,
    ) {
        out.actions.push(Action::ForgetGroup(group.to_string()));
        ui.close();
    }
}

fn group_chip_width(ui: &egui::Ui, group: &str, font: &FontId) -> f32 {
    let galley = ui
        .painter()
        .layout_no_wrap(group.to_uppercase(), font.clone(), Color32::WHITE);
    (galley.size().x + 18.0).clamp(28.0, 140.0)
}

pub(super) fn chrome_fill(c: &Colors) -> Color32 {
    c.surface
}

/// Id fisso del campo URL (indipendente dall'ordine dei widget).
pub(super) fn url_id() -> egui::Id {
    egui::Id::NULL.with("chrust_url_bar")
}

/// Imposta il cursore (o la selezione `from..to`) di un TextEdit.
pub(super) fn set_cursor(ctx: &egui::Context, id: egui::Id, from: usize, to: Option<usize>) {
    use egui::text::{CCursor, CCursorRange};
    if let Some(mut state) = egui::TextEdit::load_state(ctx, id) {
        let range = match to {
            Some(t) => CCursorRange::two(CCursor::new(from), CCursor::new(t)),
            None => CCursorRange::one(CCursor::new(from)),
        };
        state.cursor.set_char_range(Some(range));
        state.store(ctx, id);
    }
}

fn hash(s: &str) -> u32 {
    s.bytes()
        .fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619))
}

/// Colore del badge dominio (stile favicon) derivato dall'host.
fn badge_color(seed: &str) -> Color32 {
    let low = seed.to_ascii_lowercase();
    if low.contains("youtube") {
        return Color32::from_rgb(0xE1, 0x1D, 0x48);
    }
    if low.contains("github") {
        return Color32::from_rgb(0x24, 0x29, 0x2F);
    }
    const COLORS: [(u8, u8, u8); 7] = [
        (0x24, 0x29, 0x2F),
        (0x4F, 0x46, 0xE5),
        (0x16, 0xA3, 0x4A),
        (0x25, 0x63, 0xEB),
        (0x0D, 0x94, 0x88),
        (0x7C, 0x3A, 0xED),
        (0x47, 0x55, 0x69),
    ];
    let (r, g, b) = COLORS[(hash(seed) % COLORS.len() as u32) as usize];
    Color32::from_rgb(r, g, b)
}

/// Badge dominio: quadrato arrotondato colorato con l'iniziale (o icona per le pagine native).
fn favicon(p: &egui::Painter, rect: Rect, t: &TabModel, c: &Colors, dim: f32) {
    if t.is_native() {
        p.rect_filled(rect, CornerRadius::same(5), c.surface_hover);
        let g = match t.native_page() {
            Some(NativePage::NewTab) => Glyph::Plus,
            Some(NativePage::History) => Glyph::History,
            Some(NativePage::Downloads) => Glyph::Download,
            Some(NativePage::Bookmarks) => Glyph::Bookmarks,
            Some(NativePage::Passwords) => Glyph::Key,
            Some(NativePage::Settings) => Glyph::Gear,
            Some(NativePage::Reader) => Glyph::Book,
            Some(NativePage::Tool(t)) => glyphs::tool_glyph(t),
            _ => Glyph::Sparkle,
        };
        glyphs::draw(p, rect.shrink(2.0), c.text_dim, g);
        return;
    }
    let host = t
        .url
        .split("://")
        .nth(1)
        .unwrap_or(&t.url)
        .trim_start_matches("www.")
        .split(['/', ':'])
        .next()
        .unwrap_or("");
    let local = host.is_empty()
        || host == "localhost"
        || host.chars().next().is_some_and(|ch| ch.is_ascii_digit());
    let seed = if local && !t.title.is_empty() {
        t.title.as_str()
    } else {
        host
    };
    let letter = if local {
        t.display_title()
            .chars()
            .find(|ch| ch.is_alphabetic())
            .map(|ch| ch.to_uppercase().to_string())
            .unwrap_or_else(|| host_letter(t))
    } else {
        host_letter(t)
    };
    p.rect_filled(
        rect,
        CornerRadius::same(5),
        badge_color(seed).gamma_multiply(dim),
    );
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        letter,
        FontId::proportional(10.5),
        Color32::WHITE,
    );
}

/// Avatar circolare con iniziali.
pub(crate) fn avatar(p: &egui::Painter, center: egui::Pos2, radius: f32, name: &str) {
    let col = badge_color(&format!("{name}avatar"));
    p.circle_filled(center, radius, col);
    let initials: String = name
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(2)
        .filter_map(|w| w.chars().next())
        .flat_map(|ch| ch.to_uppercase())
        .collect();
    p.text(
        center,
        Align2::CENTER_CENTER,
        if initials.is_empty() {
            "?".into()
        } else {
            initials
        },
        FontId::proportional((radius * 0.82).max(9.0)),
        Color32::WHITE,
    );
}

impl Shell {
    /// Riduci, ingrandisci e chiudi, in alto a destra. Restituisce il loro bordo sinistro.
    fn window_controls(&self, ui: &mut egui::Ui, c: &Colors) -> f32 {
        let rect = ui.max_rect();
        let ctx = ui.ctx().clone();
        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));

        // Controlli finestra nativi in alto a destra (Minimize, Maximize/Restore, Close)
        let btn_w = 46.0;
        let win_left = (rect.right() - btn_w * 3.0).max(rect.left() + 120.0);
        let min_r = Rect::from_min_max(
            pos2(win_left, rect.top()),
            pos2(win_left + btn_w, rect.bottom()),
        );
        let max_r = Rect::from_min_max(
            pos2(win_left + btn_w, rect.top()),
            pos2(win_left + btn_w * 2.0, rect.bottom()),
        );
        let cls_r = Rect::from_min_max(
            pos2(win_left + btn_w * 2.0, rect.top()),
            pos2(rect.right(), rect.bottom()),
        );

        let min_resp = ui.interact(min_r, ui.scope_id().with("win_min"), Sense::click());
        crate::a11y::button(&min_resp, "Riduci a icona");
        if min_resp.hovered() {
            ui.painter().rect_filled(min_r, 0, c.surface_hover);
        }
        ui.painter().line_segment(
            [
                pos2(min_r.center().x - 5.0, min_r.center().y),
                pos2(min_r.center().x + 5.0, min_r.center().y),
            ],
            Stroke::new(1.2, c.text),
        );
        if min_resp.on_hover_text("Riduci a icona").clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }

        let max_resp = ui.interact(max_r, ui.scope_id().with("win_max"), Sense::click());
        crate::a11y::button(&max_resp, "Ingrandisci o ripristina");
        if max_resp.hovered() {
            ui.painter().rect_filled(max_r, 0, c.surface_hover);
        }
        if is_max {
            let b1 = Rect::from_center_size(
                pos2(max_r.center().x - 1.0, max_r.center().y + 1.0),
                Vec2::splat(8.0),
            );
            let b2 = Rect::from_center_size(
                pos2(max_r.center().x + 1.5, max_r.center().y - 1.5),
                Vec2::splat(8.0),
            );
            ui.painter()
                .rect_stroke(b2, 0, Stroke::new(1.1, c.text), StrokeKind::Inside);
            ui.painter().rect_filled(
                b1,
                0,
                if max_resp.hovered() {
                    c.surface_hover
                } else {
                    ws_strip_fill(c)
                },
            );
            ui.painter()
                .rect_stroke(b1, 0, Stroke::new(1.1, c.text), StrokeKind::Inside);
        } else {
            let b = Rect::from_center_size(max_r.center(), Vec2::splat(9.5));
            ui.painter()
                .rect_stroke(b, 0, Stroke::new(1.2, c.text), StrokeKind::Inside);
        }
        if max_resp
            .on_hover_text(if is_max { "Ripristina" } else { "Ingrandisci" })
            .clicked()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
        }

        let cls_resp = ui.interact(cls_r, ui.scope_id().with("win_cls"), Sense::click());
        crate::a11y::button(&cls_resp, "Chiudi");
        let cls_fg = if cls_resp.hovered() {
            ui.painter()
                .rect_filled(cls_r, 0, Color32::from_rgb(0xE8, 0x11, 0x23));
            Color32::WHITE
        } else {
            c.text
        };
        let cc = cls_r.center();
        ui.painter().line_segment(
            [pos2(cc.x - 4.8, cc.y - 4.8), pos2(cc.x + 4.8, cc.y + 4.8)],
            Stroke::new(1.3, cls_fg),
        );
        ui.painter().line_segment(
            [pos2(cc.x + 4.8, cc.y - 4.8), pos2(cc.x - 4.8, cc.y + 4.8)],
            Stroke::new(1.3, cls_fg),
        );
        if cls_resp.on_hover_text("Chiudi").clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        win_left
    }

    /// Zona libera della barra in alto: trascina la finestra, doppio clic la ingrandisce.
    fn drag_zone(ui: &egui::Ui, zone: Rect, out: &mut ShellOutput) {
        if zone.width() < 4.0 {
            return;
        }
        out.caption.push(zone);
        let r = ui.interact(
            zone,
            ui.scope_id().with("app_drag"),
            Sense::click_and_drag(),
        );
        if r.double_clicked() {
            let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
        } else if r.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
    }

    /// Finestra di un sito usato come app: nome, indirizzo vero sempre in vista, controlli.
    pub(super) fn app_strip(
        &self,
        ui: &mut egui::Ui,
        app: &AppBar,
        c: &Colors,
        out: &mut ShellOutput,
    ) {
        let rect = ui.max_rect();
        let right = self.window_controls(ui, c);
        let cy = rect.center().y;
        let mut x = rect.left() + 8.0;
        let mut tool = |ui: &mut egui::Ui, g: Option<Glyph>, on: bool, tip: &str, a: Action| {
            let r = Rect::from_center_size(pos2(x + 14.0, cy), Vec2::splat(28.0));
            x += 30.0;
            let sense = if on { Sense::click() } else { Sense::hover() };
            let resp = ui.interact(r, ui.scope_id().with(tip), sense);
            crate::a11y::button(&resp, tip);
            if on && resp.hovered() {
                ui.painter()
                    .rect_filled(r, CornerRadius::same(7), c.surface_hover);
            }
            let col = if on {
                c.text
            } else {
                c.text_dim.gamma_multiply(0.45)
            };
            match g {
                Some(g) => {
                    let at = Rect::from_center_size(r.center(), Vec2::splat(15.0));
                    glyphs::draw(ui.painter(), at, col, g);
                }
                None => crate::icons::arrow_left(ui.painter(), r, col),
            }
            if resp.on_hover_text(tip).clicked() {
                out.actions.push(a);
            }
        };
        tool(ui, None, app.can_back, "Indietro", Action::Back);
        if app.loading {
            tool(ui, Some(Glyph::Close), true, "Interrompi", Action::Stop);
        } else {
            tool(
                ui,
                Some(Glyph::Reload),
                true,
                "Ricarica",
                Action::Reload { hard: false },
            );
        }
        let open = Action::cmd("app_in_browser", "");
        tool(
            ui,
            Some(Glyph::Globe),
            true,
            "Apri questa pagina in Chrust",
            open,
        );
        x += 6.0;
        let left = x;
        let font = |s: f32| FontId::proportional(s);
        if app.outside {
            let label = format!("Torna a {}", app.name);
            let g = ui
                .painter()
                .layout_no_wrap(label.clone(), font(12.0), Color32::WHITE);
            let w = (g.size().x + 20.0).min(180.0);
            let b = Rect::from_min_size(pos2(x, cy - 12.0), Vec2::new(w, 24.0));
            let resp = ui.interact(b, ui.scope_id().with("app_home"), Sense::click());
            crate::a11y::button(&resp, &label);
            ui.painter().rect_filled(b, CornerRadius::same(7), c.accent);
            ui.painter().with_clip_rect(b).galley(
                pos2(b.left() + 10.0, cy - g.size().y / 2.0),
                g,
                Color32::WHITE,
            );
            if resp.clicked() {
                out.actions.push(Action::cmd("app_home", ""));
            }
            x = b.right() + 10.0;
        }
        // l'indirizzo vero viene prima del nome: il nome l'ha scelto l'utente, non lo garantisce
        let (mark, col) = if app.host.is_empty() {
            (String::new(), c.text_dim)
        } else if app.outside {
            (format!("Sito esterno: {}", app.host), c.warning())
        } else if app.secure {
            (app.host.clone(), c.text)
        } else {
            (format!("Non sicuro: {}", app.host), c.warning())
        };
        let host = ui.painter().layout_no_wrap(mark, font(12.5), col);
        let host_w = host.size().x;
        let clip = Rect::from_min_max(pos2(x, rect.top()), pos2(right - 8.0, rect.bottom()));
        let painter = ui.painter().with_clip_rect(clip);
        if host_w > clip.width() {
            // si vede sempre la fine dell'host: e' il dominio che conta
            let at = pos2(clip.right() - host_w, cy - host.size().y / 2.0);
            painter.galley(at, host, col);
        } else {
            painter.galley(pos2(x, cy - host.size().y / 2.0), host, col);
            painter.text(
                pos2(x + host_w + 10.0, cy),
                Align2::LEFT_CENTER,
                &app.name,
                font(12.5),
                c.text_dim,
            );
        }
        let from = if app.outside { x } else { left };
        let zone = Rect::from_min_max(pos2(from, rect.top()), pos2(right, rect.bottom()));
        Self::drag_zone(ui, zone, out);
    }

    // ---------------------------------------------------------------------------------
    // Barra superiore unificata stile Chrome (~38 px): Workspace + Schede + Controlli finestra
    // ---------------------------------------------------------------------------------
    pub(super) fn workspace_strip(
        &mut self,
        ui: &mut egui::Ui,
        model: &mut Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) {
        let rect = ui.max_rect();
        let ctx = ui.ctx().clone();
        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let win_left = self.window_controls(ui, c);

        // 2. Pulsante compatto Workspace a sinistra (come il pulsante ▾ di Chrome in alto a sinistra)
        let mut x = rect.left() + 8.0;
        let horizontal = model.layout == TabLayout::Horizontal;
        if self.settings.st.show_ws_strip {
            let ws_name = model
                .active_workspace()
                .map_or("Workspace".to_string(), |w| w.name.clone());
            let chip = if horizontal {
                Rect::from_center_size(pos2(x + 14.0, rect.center().y + 1.0), Vec2::splat(28.0))
            } else {
                let g = ui.painter().layout_no_wrap(
                    ws_name.clone(),
                    FontId::proportional(12.5),
                    c.text,
                );
                let w = (28.0 + g.size().x + 24.0).min(200.0);
                Rect::from_min_size(pos2(x, rect.center().y - 13.0), Vec2::new(w, 26.0))
            };
            let resp = ui.interact(chip, ui.scope_id().with("ws_chip"), Sense::click());
            crate::a11y::button(&resp, "Spazio di lavoro");
            let chip_fill = if resp.hovered() || self.pop == Pop::Workspace {
                c.surface_hover
            } else if c.dark {
                Color32::from_rgb(0x19, 0x1F, 0x2B)
            } else {
                Color32::from_rgb(0xCD, 0xD5, 0xE5)
            };
            ui.painter()
                .rect_filled(chip, CornerRadius::same(8), chip_fill);
            let (ws_glyph, ws_col) =
                model
                    .active_workspace()
                    .map_or((Glyph::Briefcase, c.text), |w| {
                        (
                            glyphs::workspace_glyph(&w.icon),
                            Color32::from_rgb(w.color[0], w.color[1], w.color[2]),
                        )
                    });
            if horizontal {
                glyphs::draw(
                    ui.painter(),
                    Rect::from_center_size(chip.center(), Vec2::splat(14.0)),
                    ws_col,
                    Glyph::ChevronDown,
                );
            } else {
                glyphs::draw(
                    ui.painter(),
                    Rect::from_center_size(
                        pos2(chip.left() + 14.0, chip.center().y),
                        Vec2::splat(15.0),
                    ),
                    ws_col,
                    ws_glyph,
                );
                let shown = super::popups::ellipsize(
                    ui.painter(),
                    &ws_name,
                    &FontId::proportional(12.5),
                    chip.width() - 48.0,
                );
                ui.painter().text(
                    pos2(chip.left() + 27.0, chip.center().y),
                    Align2::LEFT_CENTER,
                    shown,
                    FontId::proportional(12.5),
                    c.text,
                );
                glyphs::draw(
                    ui.painter(),
                    Rect::from_center_size(
                        pos2(chip.right() - 12.0, chip.center().y),
                        Vec2::splat(12.0),
                    ),
                    c.text_dim,
                    Glyph::ChevronDown,
                );
            }
            let tip = format!("Workspace: {ws_name}\nClic: cambia · Tasto destro: opzioni");
            let resp = resp.on_hover_text(tip);
            if resp.clicked() {
                self.toggle_pop(Pop::Workspace, chip);
            }
            let active_id = model.active_ws.clone();
            self.workspace_context_menu(&resp, &active_id, chip, model, c, out);
            x = chip.right() + 6.0;

            if !horizontal {
                let plus =
                    Rect::from_center_size(pos2(x + 12.0, rect.center().y), Vec2::splat(24.0));
                if glyphs::button(
                    ui,
                    plus,
                    "ws_plus",
                    Glyph::Plus,
                    c.text_dim,
                    c.surface_hover,
                    None,
                    "Nuovo Workspace (Ctrl+Alt+n)",
                ) {
                    out.actions.push(Action::NewWorkspace);
                }
                x = plus.right() + 6.0;
            }
        }

        // 3. Schede stile Chrome integrate direttamente nella top bar (quando Horizontal)
        if horizontal {
            self.tab_rects.clear();
            // gruppi compressi: resta visibile solo la chip (e la scheda attiva, se e' li')
            let ids: Vec<TabId> = model
                .tabs
                .iter()
                .filter(|t| {
                    t.group.is_empty()
                        || t.id == model.active
                        || !self.collapsed_groups.contains(&t.group)
                })
                .map(|t| t.id)
                .collect();
            let chip_font = FontId::proportional(11.5);
            let groups: Vec<String> = model
                .group_names()
                .into_iter()
                .filter(|g| !g.is_empty())
                .chain(model.closed_groups())
                .collect();
            let chips_total: f32 = groups
                .iter()
                .map(|g| group_chip_width(ui, g, &chip_font) + 4.0)
                .sum();
            let n = ids.len().max(1) as f32;
            let max_tabs_right = (win_left - 84.0).max(x + 72.0);
            let avail = (max_tabs_right - x - chips_total).max(72.0);
            let w = ((avail - (n - 1.0).max(0.0) * 2.0) / n).clamp(64.0, 215.0);
            let mut prev_group = String::new();
            for g in &groups {
                // chip per i gruppi compressi o chiusi (nessuna scheda visibile)
                if !model
                    .tabs
                    .iter()
                    .any(|t| &t.group == g && ids.contains(&t.id))
                {
                    x = self.group_chip(ui, g, x, rect, &chip_font, model, c, out);
                }
            }
            for (idx, id) in ids.iter().copied().enumerate() {
                let Some(t) = model.tab(id).cloned() else {
                    continue;
                };
                if x + 48.0 > max_tabs_right {
                    break;
                }
                if !t.group.is_empty() && t.group != prev_group {
                    x = self.group_chip(ui, &t.group, x, rect, &chip_font, model, c, out);
                }
                prev_group = t.group.clone();
                let tw = w.min(max_tabs_right - x);
                let r = Rect::from_min_max(pos2(x, rect.top() + 6.0), pos2(x + tw, rect.bottom()));
                self.tab_row(ui, r, &t, true, model, c, out);
                if !t.group.is_empty() {
                    // linea colorata sotto le schede del gruppo, come in Chrome
                    let col = group_fg(model.group_color(&t.group), c.dark);
                    ui.painter().line_segment(
                        [
                            pos2(r.left() + 2.0, r.bottom() - 1.5),
                            pos2(r.right() + 2.0, r.bottom() - 1.5),
                        ],
                        Stroke::new(2.5, col),
                    );
                }
                self.tab_rects.push((id, r));
                let next_active = ids.get(idx + 1).is_some_and(|&nx| nx == model.active);
                if id != model.active && !next_active && idx + 1 < ids.len() {
                    ui.painter().line_segment(
                        [
                            pos2(r.right() + 1.0, r.center().y - 7.0),
                            pos2(r.right() + 1.0, r.center().y + 7.0),
                        ],
                        Stroke::new(1.0, c.border),
                    );
                }
                x += tw + 2.0;
            }
            let plus =
                Rect::from_center_size(pos2(x + 15.0, rect.center().y + 2.0), Vec2::splat(26.0));
            if glyphs::button(
                ui,
                plus,
                "strip_plus",
                Glyph::Plus,
                c.text_dim,
                c.surface_hover,
                None,
                "Nuova scheda (Ctrl+T)",
            ) {
                out.actions.push(Action::NewTab);
            }
            x = plus.right() + 4.0;
        }

        // 4. Spazio libero trascinabile della barra superiore (drag finestra + doppio clic ingrandisci)
        if x < win_left {
            let drag_rect = Rect::from_min_max(pos2(x, rect.top()), pos2(win_left, rect.bottom()));
            out.caption.push(drag_rect);
            let dresp = ui.interact(
                drag_rect,
                ui.scope_id().with("titlebar_drag"),
                Sense::click_and_drag(),
            );
            if dresp.double_clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
            } else if dresp.drag_started_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            self.toolbar_context_menu(&dresp, model, c, out);
        }
    }

    /// Chip del gruppo nella barra in alto: clic comprime/espande, tasto destro apre il menu.
    /// Restituisce la x dopo la chip.
    #[allow(clippy::too_many_arguments)]
    fn group_chip(
        &mut self,
        ui: &mut egui::Ui,
        group: &str,
        x: f32,
        bar: Rect,
        font: &FontId,
        model: &mut Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) -> f32 {
        let label = group.to_uppercase();
        let w = group_chip_width(ui, group, font);
        let cy = bar.top() + 6.0 + (bar.height() - 6.0) / 2.0;
        let r = Rect::from_min_size(pos2(x + 2.0, cy - 11.0), Vec2::new(w, 22.0));
        let resp = ui.interact(r, ui.scope_id().with(("group_chip", group)), Sense::click());
        let n = model.tabs.iter().filter(|t| t.group == group).count();
        let closed = n == 0;
        let collapsed = closed || self.collapsed_groups.contains(group);
        let base = model.group_color(group);
        let fg = group_fg(base, c.dark);
        let bg = Color32::from_rgb(base[0], base[1], base[2]).gamma_multiply(if c.dark {
            0.30
        } else {
            0.16
        });
        // chiuso (solo salvato): contorno senza riempimento
        if !closed {
            ui.painter().rect_filled(r, CornerRadius::same(6), bg);
        }
        if resp.hovered() || collapsed {
            ui.painter().rect_stroke(
                r,
                CornerRadius::same(6),
                Stroke::new(1.2, fg),
                StrokeKind::Inside,
            );
        }
        let shown = super::popups::ellipsize(ui.painter(), &label, font, w - 14.0);
        ui.painter()
            .text(r.center(), Align2::CENTER_CENTER, shown, font.clone(), fg);
        let tip = if closed {
            closed_group_tip(model, group)
        } else {
            format!(
                "Gruppo {group} ({n} schede)\nClic: {} · Tasto destro: opzioni",
                if collapsed { "espandi" } else { "comprimi" }
            )
        };
        let resp = resp.on_hover_text(tip);
        resp.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::Button,
                true,
                !collapsed,
                format!("Gruppo {group}"),
            )
        });
        if closed {
            if resp.clicked() {
                out.actions.push(Action::OpenGroup(group.to_string()));
            }
            resp.context_menu(|ui| closed_group_menu(ui, group, c, out));
            return r.right() + 4.0;
        }
        if resp.clicked() {
            if collapsed {
                self.collapsed_groups.remove(group);
            } else {
                self.collapsed_groups.insert(group.to_string());
            }
            // gruppi compressi: fanno parte della sessione salvata
            out.actions.push(Action::SaveSession);
        }
        if resp.secondary_clicked() {
            self.group_edit = group.to_string();
        }
        resp.context_menu(|ui| self.group_menu(ui, group, collapsed, model, c, out));
        r.right() + 4.0
    }

    pub(super) fn toggle_pop(&mut self, pop: Pop, anchor: Rect) {
        if self.pop == pop {
            self.pop = Pop::None;
        } else {
            self.close_popovers();
            self.pop = pop;
            self.pop_anchor = anchor;
        }
        // il campo URL cede il focus: il clic successivo sui pulsanti funziona subito
        self.release_url_focus = true;
    }

    // ---------------------------------------------------------------------------------
    // Barra di navigazione unificata (~40 px)
    // ---------------------------------------------------------------------------------
    pub(super) fn toolbar(
        &mut self,
        ui: &mut egui::Ui,
        model: &mut Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) {
        let active = model.active_tab().cloned();
        if let Some(t) = &active {
            let key = (t.id, t.url.clone());
            // mentre si scrive il testo e' della persona. Ma se la scheda e' un'altra, o la
            // pagina ha cambiato indirizzo senza che lei toccasse nulla, la barra non deve
            // restare su un indirizzo che non e' quello della pagina (con il suo lucchetto)
            let stale = t.id != self.last_synced.0 || !self.url_dirty;
            if key != self.last_synced && (!self.url_editing || stale) {
                self.url_text = if t.native_page() == Some(NativePage::NewTab) {
                    String::new()
                } else if self.url_editing {
                    crate::safe_text::display_url(&t.url)
                } else {
                    crate::safe_text::short_url(&t.url)
                };
                self.url_dirty = false;
                self.last_synced = key;
            }
        }
        let rect = ui.max_rect();
        let cy = rect.center().y;
        let btn = |x: f32| Rect::from_center_size(pos2(x, cy), Vec2::splat(30.0));
        let (fg, hv) = (c.text_dim, c.surface_hover);
        let st = self.settings.st.clone();
        // Sfondo della barra: menu tasto destro per personalizzare i pulsanti.
        let bar_resp = ui.interact(rect, ui.scope_id().with("toolbar_bg"), Sense::click());
        self.toolbar_context_menu(&bar_resp, model, c, out);

        // -- sinistra: indietro, avanti, ricarica, home, griglia (sidebar) ----------------
        let x = rect.left() + 12.0 + 15.0;
        let mut left_end = x;
        let can_back = active.as_ref().is_some_and(TabModel::can_back);
        let can_fwd = active.as_ref().is_some_and(TabModel::can_forward);
        let mut next = |ui: &mut egui::Ui,
                        id: &str,
                        tip: &str,
                        draw: &dyn Fn(&egui::Painter, Rect, Color32),
                        active: bool,
                        enabled: bool|
         -> bool {
            let r = btn(left_end);
            left_end += 32.0;
            let sense = if enabled {
                Sense::click()
            } else {
                Sense::hover()
            };
            let resp = ui.interact(r, ui.scope_id().with(("nav", id)), sense);
            crate::a11y::button(&resp, tip);
            if active {
                ui.painter()
                    .rect_filled(r, CornerRadius::same(7), c.surface_hover);
            } else if enabled && resp.hovered() {
                ui.painter().rect_filled(r, CornerRadius::same(7), hv);
            }
            let icon_col = if enabled {
                c.text_dim
            } else {
                c.text_dim.gamma_multiply(0.35)
            };
            draw(ui.painter(), r, icon_col);
            resp.on_hover_text(tip).clicked() && enabled
        };
        if next(
            ui,
            "back",
            "Indietro (Alt+←)",
            &crate::icons::arrow_left,
            false,
            can_back,
        ) {
            out.actions.push(Action::Back);
        }
        if next(
            ui,
            "fwd",
            "Avanti (Alt+→)",
            &crate::icons::arrow_right,
            false,
            can_fwd,
        ) {
            out.actions.push(Action::Forward);
        }
        let loading = active.as_ref().is_some_and(|t| t.loading);
        if loading {
            if next(
                ui,
                "stop",
                "Interrompi caricamento",
                &|p, r, col| crate::icons::close_x(p, r, col, 4.6),
                false,
                true,
            ) {
                out.actions.push(Action::Stop);
            }
        } else if next(
            ui,
            "reload",
            "Ricarica pagina (Ctrl+R)",
            &crate::icons::reload,
            false,
            true,
        ) {
            out.actions.push(Action::Reload { hard: false });
        }
        if model.ui_cfg.show_home_button
            && next(
                ui,
                "home",
                "Pagina iniziale",
                &crate::icons::home,
                false,
                true,
            )
        {
            out.actions.push(Action::Home);
        }
        if st.tb_sidebar
            && next(
                ui,
                "grid",
                "Mostra/nascondi la barra laterale",
                &|p, r, col| glyphs::draw(p, r, col, Glyph::Grid),
                model.layout == TabLayout::Vertical,
                true,
            )
        {
            out.actions.push(Action::ToggleLayout);
            out.actions.push(Action::SaveUiPrefs);
        }
        if next(
            ui,
            "newtab_tb",
            "Nuova scheda (Ctrl+T)",
            &|p, r, col| glyphs::draw(p, r, col, Glyph::Plus),
            false,
            true,
        ) {
            out.actions.push(Action::NewTab);
        }
        let left_end = left_end + 8.0;

        // -- destra: split, userscript, impostazioni, avatar, pillola pannello, menu -------
        let mut rx = rect.right() - 12.0;
        let kebab = Rect::from_center_size(pos2(rx - 14.0, cy), Vec2::new(28.0, 30.0));
        rx -= 32.0;
        let label = st.assistant_label.trim().to_string();
        let pill_w = if label.is_empty() {
            32.0
        } else {
            let g = ui
                .painter()
                .layout_no_wrap(label.clone(), FontId::proportional(12.5), c.text);
            (g.size().x + 44.0).clamp(60.0, 200.0)
        };
        let pill = st.tb_assistant.then(|| {
            let r = Rect::from_center_size(pos2(rx - pill_w / 2.0, cy), Vec2::new(pill_w, 28.0));
            rx -= pill_w + 8.0;
            r
        });
        let avatar_c = st.tb_avatar.then(|| {
            let p = pos2(rx - 14.0, cy);
            rx -= 34.0;
            p
        });
        let gear = st.tb_settings.then(|| {
            let r = btn(rx - 15.0);
            rx -= 32.0;
            r
        });
        let key = st.tb_rustpass.then(|| {
            let r = btn(rx - 15.0);
            rx -= 32.0;
            r
        });
        let puzzle = st.tb_userscript.then(|| {
            let r = btn(rx - 15.0);
            rx -= 32.0;
            r
        });
        let split_b = st.tb_split.then(|| {
            let r = btn(rx - 15.0);
            rx -= 32.0;
            r
        });
        // download di questa sessione: pulsante con la barra di avanzamento
        let dl_b = (!self.dl_rows.is_empty()).then(|| {
            let r = btn(rx - 15.0);
            rx -= 32.0;
            r
        });
        let ram_badge = model.ui_cfg.show_ram_badge.then(|| {
            let txt = if self.res.total_mb > 1.0 {
                format!("{:.0} MB", self.res.total_mb)
            } else {
                "RAM".to_string()
            };
            let g = ui
                .painter()
                .layout_no_wrap(txt, FontId::proportional(11.5), c.text_dim);
            let w = g.size().x + 20.0;
            let r = Rect::from_center_size(pos2(rx - w / 2.0, cy), Vec2::new(w, 22.0));
            rx -= w + 6.0;
            (r, g)
        });
        let right_start = rx - 30.0;

        if let Some(dl_b) = dl_b {
            use super::DlState;
            let running: Vec<(u64, Option<u64>)> = self
                .dl_rows
                .iter()
                .filter(|d| d.state == DlState::Running)
                .map(|d| (d.received, d.total))
                .collect();
            let failed = self
                .dl_rows
                .last()
                .is_some_and(|d| d.state == DlState::Failed);
            let tint = if !running.is_empty() {
                c.accent
            } else if failed {
                c.danger()
            } else {
                fg
            };
            if glyphs::button(
                ui,
                dl_b,
                "downloads",
                Glyph::Download,
                tint,
                hv,
                (self.pop == Pop::Downloads).then_some(c.surface_hover),
                "Download",
            ) {
                self.toggle_pop(Pop::Downloads, dl_b);
            }
            if !running.is_empty() {
                let (got, total) = running.iter().fold((0u64, 0u64), |(g, t), (r, tot)| {
                    (g + r, t + tot.unwrap_or(0))
                });
                let bar = Rect::from_center_size(
                    pos2(dl_b.center().x, dl_b.bottom() - 2.0),
                    Vec2::new(20.0, 3.0),
                );
                let p = ui.painter();
                p.rect_filled(bar, 1.5, c.surface_hover);
                let fill = if total > 0 {
                    let f = (got as f64 / total as f64).clamp(0.0, 1.0) as f32;
                    Rect::from_min_size(bar.min, Vec2::new(bar.width() * f, bar.height()))
                } else {
                    let t = (ui.input(|i| i.time) * 0.8).fract() as f32;
                    Rect::from_min_size(
                        pos2(bar.left() + bar.width() * 0.6 * t, bar.top()),
                        Vec2::new(bar.width() * 0.4, bar.height()),
                    )
                };
                p.rect_filled(fill, 1.5, c.accent);
            }
            if std::mem::take(&mut self.dl_autopen) && self.pop == Pop::None {
                self.pop = Pop::Downloads;
                self.pop_anchor = dl_b;
            }
        }
        if let Some(split_b) = split_b
            && glyphs::button(
                ui,
                split_b,
                "split",
                Glyph::Split,
                fg,
                hv,
                (model.split.is_some()).then_some(c.surface_hover),
                "Vista divisa (Ctrl+Maiusc+S)",
            )
        {
            out.actions.push(Action::ToggleSplit);
        }
        self.ext_btn_rect = puzzle.unwrap_or(Rect::NOTHING);
        if let Some(puzzle) = puzzle
            && glyphs::button(
                ui,
                puzzle,
                "ext",
                Glyph::Puzzle,
                fg,
                hv,
                (self.pop == Pop::Ext || self.pop == Pop::RustPass && self.pop_anchor == puzzle)
                    .then_some(c.surface_hover),
                "Estensioni, userscript e filtri",
            )
        {
            if self.pop == Pop::RustPass {
                self.close_popovers();
            } else {
                self.toggle_pop(Pop::Ext, puzzle);
            }
        }
        // chiave: le password di RustPass per questo sito, oppure come installarlo
        self.key_btn_rect = key.unwrap_or(Rect::NOTHING);
        if let Some(key) = key {
            let ready = self
                .extensions
                .iter()
                .any(|e| e.1 == crate::rustpass::ExtOpen::Passwords);
            let open = self.pop == Pop::RustPass;
            if glyphs::button(
                ui,
                key,
                "rustpass",
                Glyph::Key,
                fg,
                hv,
                (open && self.pop_anchor == key).then_some(c.surface_hover),
                if ready {
                    "Password di RustPass"
                } else {
                    "Installa RustPass o importa le password"
                },
            ) {
                self.close_popovers();
                if !ready {
                    out.actions.push(Action::cmd("pw_setup", ""));
                } else if !open {
                    self.pop_anchor = key;
                    self.release_url_focus = true;
                    self.open_rustpass(&mut out.actions);
                }
            }
        }
        if let Some(gear) = gear
            && glyphs::button(
                ui,
                gear,
                "settings",
                Glyph::Gear,
                fg,
                hv,
                None,
                "Impostazioni (Ctrl+,)",
            )
        {
            out.actions.push(Action::OpenPage(NativePage::Settings));
        }
        if let Some((r, g)) = ram_badge {
            let resp = ui.interact(r, ui.scope_id().with("ram_badge"), Sense::click());
            crate::a11y::button(&resp, "Memoria");
            ui.painter().rect_filled(
                r,
                CornerRadius::same(11),
                if resp.hovered() {
                    c.surface_hover
                } else {
                    c.surface
                },
            );
            ui.painter().rect_stroke(
                r,
                CornerRadius::same(11),
                Stroke::new(1.0, c.border),
                StrokeKind::Inside,
            );
            ui.painter()
                .galley(pos2(r.left() + 10.0, cy - g.size().y / 2.0), g, c.text_dim);
            if resp
                .on_hover_text("RAM usata: apri il monitor risorse")
                .clicked()
            {
                out.actions.push(Action::OpenMonitor);
            }
        }
        // avatar account Google
        if let Some(avatar_c) = avatar_c {
            let av_rect = Rect::from_center_size(avatar_c, Vec2::splat(28.0));
            let av_resp = ui.interact(av_rect, ui.scope_id().with("avatar"), Sense::click());
            crate::a11y::button(&av_resp, "Profilo");
            let acct = self.account_name(model);
            super::chrome::avatar(ui.painter(), avatar_c, 12.0, &acct);
            if av_resp.on_hover_text(format!("Profilo: {acct}")).clicked() {
                self.toggle_pop(Pop::Profile, av_rect);
            }
        }
        // pillola pannello laterale destro (`pulsante-assistente.png`: Sparkle a sinistra + etichetta)
        if let Some(pill) = pill {
            let pill_resp = ui.interact(pill, ui.scope_id().with("panel_pill"), Sense::click());
            crate::a11y::button(&pill_resp, "Claude");
            {
                let p = ui.painter();
                let on = self.claude_shown();
                p.rect_filled(
                    pill,
                    CornerRadius::same(9),
                    if on {
                        if c.dark {
                            Color32::from_rgb(0x22, 0x29, 0x38)
                        } else {
                            Color32::from_rgb(0xEC, 0xF2, 0xFF)
                        }
                    } else if pill_resp.hovered() {
                        c.surface_hover
                    } else {
                        c.surface
                    },
                );
                p.rect_stroke(
                    pill,
                    CornerRadius::same(9),
                    Stroke::new(
                        1.0,
                        if on {
                            c.accent.gamma_multiply(0.55)
                        } else {
                            c.border
                        },
                    ),
                    StrokeKind::Inside,
                );
                let icon_x = if label.is_empty() {
                    pill.center().x
                } else {
                    pill.left() + 17.0
                };
                glyphs::draw(
                    p,
                    Rect::from_center_size(pos2(icon_x, cy), Vec2::splat(14.0)),
                    c.accent,
                    Glyph::Sparkle,
                );
                if !label.is_empty() {
                    let max_w = pill.width() - 38.0;
                    let shown =
                        super::popups::ellipsize(p, &label, &FontId::proportional(12.5), max_w);
                    p.text(
                        pos2(pill.left() + 31.0, cy),
                        Align2::LEFT_CENTER,
                        shown,
                        FontId::proportional(12.5),
                        c.text,
                    );
                }
            }
            if pill_resp
                .on_hover_text("Claude legge e usa i siti aperti (Ctrl+Maiusc+A)")
                .clicked()
            {
                out.actions.push(Action::cmd("claude_toggle", ""));
            }
        }
        // menu principale
        self.menu_btn_rect = kebab;
        let k_resp = ui.interact(kebab, ui.scope_id().with("kebab"), Sense::click());
        crate::a11y::button(&k_resp, "Menu principale");
        if self.pop == Pop::Menu || k_resp.hovered() {
            ui.painter()
                .rect_filled(kebab, CornerRadius::same(7), c.surface_hover);
        }
        crate::icons::kebab(ui.painter(), kebab, c.text_dim);
        if k_resp.on_hover_text("Menu principale").clicked() {
            self.toggle_pop(Pop::Menu, kebab);
        }

        // -- centro: barra URL (~52% della larghezza) -------------------------------------
        let avail_l = left_end;
        let avail_r = right_start;
        let want = (rect.width() * 0.52).max(280.0);
        let w = want.min((avail_r - avail_l).max(200.0));
        let mut x0 = rect.center().x - w / 2.0;
        x0 = x0.clamp(avail_l, (avail_r - w).max(avail_l));
        let omni = Rect::from_min_size(pos2(x0, cy - 17.0), Vec2::new(w, 34.0));
        self.omnibox_rect = omni;
        // Tutta la pillola e' cliccabile: registrata PRIMA delle icone (che hanno la precedenza).
        let pill_resp = ui.interact(omni, ui.scope_id().with("omni_pill"), Sense::click());
        crate::a11y::button(&pill_resp, "Barra degli indirizzi");
        let rad = 13;
        let omni_fill = if c.dark { c.tab_inactive } else { c.surface };
        ui.painter()
            .rect_filled(omni, CornerRadius::same(rad), omni_fill);
        ui.painter().rect_stroke(
            omni,
            CornerRadius::same(rad),
            Stroke::new(
                if self.url_editing { 1.5 } else { 1.0 },
                if self.url_editing { c.accent } else { c.border },
            ),
            StrokeKind::Inside,
        );
        let secure = active.as_ref().is_some_and(|t| self.tab_secure(t));
        let bad_cert = active.as_ref().is_some_and(|t| self.bad_cert(&t.url));
        let (blocked, shield_off) = active
            .as_ref()
            .map_or((0, false), |t| (t.blocked, t.shield_off));
        // anche una copia salvata: niente lucchetto, non c'e' nessuna connessione
        let native = active
            .as_ref()
            .is_some_and(|t| t.is_native() || t.url.starts_with("chrust://"));
        // lente per le pagine native / durante la modifica, lucchetto altrimenti
        let lead = Rect::from_center_size(pos2(omni.left() + 17.0, cy), Vec2::splat(18.0));
        if native || (self.url_editing && !secure) {
            glyphs::draw(ui.painter(), lead, c.text_dim, Glyph::Search);
        } else if secure {
            crate::icons::lock(ui.painter(), lead, c.text_dim);
        } else {
            // connessione in chiaro o certificato non valido: mai il lucchetto chiuso
            crate::icons::lock_open(ui.painter(), lead, c.warning());
        }

        // icone a destra dentro la barra: scudo verde, pillola tracker, split rapido, stella
        let mut ix = omni.right() - 8.0;
        let star_r = Rect::from_center_size(pos2(ix - 11.0, cy), Vec2::splat(24.0));
        if st.tb_star {
            ix -= 26.0;
        }
        let split_r = Rect::from_center_size(pos2(ix - 11.0, cy), Vec2::splat(24.0));
        if st.tb_assistant {
            ix -= 26.0;
        }
        let pill_txt = if shield_off {
            "off".to_string()
        } else {
            blocked.to_string()
        };
        let pill_w2 = 34.0 + pill_txt.len() as f32 * 6.5;
        let tpill = Rect::from_center_size(pos2(ix - pill_w2 / 2.0, cy), Vec2::new(pill_w2, 20.0));
        self.shield_btn_rect = tpill;
        if st.tb_shield {
            ix -= pill_w2 + 6.0;
        }
        let sec_r = Rect::from_center_size(pos2(ix - 11.0, cy), Vec2::splat(24.0));
        ix -= 28.0;
        let key_r = Rect::from_center_size(pos2(ix - 11.0, cy), Vec2::splat(24.0));
        let has_fill = !self.fill_options.is_empty();
        if has_fill {
            ix -= 28.0;
        }

        let ok = c.ok();
        if has_fill
            && glyphs::button(
                ui,
                key_r,
                "omni_fill",
                Glyph::Key,
                c.accent,
                c.surface_hover,
                None,
                "Compila le credenziali salvate",
            )
        {
            if let [(id, _)] = self.fill_options.as_slice() {
                out.actions.push(Action::VaultFillWith(id.clone()));
            } else {
                self.fill_picker_open = !self.fill_picker_open;
            }
        }
        if !native {
            let sresp = ui.interact(sec_r, ui.scope_id().with("sec_btn"), Sense::click());
            crate::a11y::button(&sresp, "Informazioni sul sito");
            if sresp.hovered() {
                ui.painter()
                    .rect_filled(sec_r, CornerRadius::same(6), c.surface_hover);
            }
            glyphs::draw(
                ui.painter(),
                sec_r,
                if secure { ok } else { c.text_dim },
                Glyph::ShieldCheck,
            );
            if sresp
                .on_hover_text(if secure {
                    "Connessione protetta"
                } else if bad_cert {
                    "Certificato del sito non valido"
                } else {
                    "Connessione non cifrata"
                })
                .clicked()
            {
                self.toggle_pop(Pop::Site, sec_r);
            }
        }
        if st.tb_shield {
            let (bg, fgc) = if shield_off {
                (c.surface_hover, c.text_dim)
            } else {
                c.badge()
            };
            let resp = ui.interact(tpill, ui.scope_id().with("trk_pill"), Sense::click());
            crate::a11y::button(&resp, "Tracker bloccati");
            ui.painter().rect_filled(
                tpill,
                CornerRadius::same(10),
                if resp.hovered() {
                    bg.gamma_multiply(0.85)
                } else {
                    bg
                },
            );
            glyphs::draw(
                ui.painter(),
                Rect::from_center_size(pos2(tpill.left() + 12.0, cy), Vec2::splat(13.0)),
                fgc,
                Glyph::ShieldOutline,
            );
            ui.painter().text(
                pos2(tpill.right() - 9.0, cy),
                Align2::RIGHT_CENTER,
                pill_txt,
                FontId::proportional(11.5),
                fgc,
            );
            if resp
                .on_hover_text("Tracker e annunci bloccati: clic per gestire il sito")
                .clicked()
            {
                self.toggle_pop(Pop::Tracker, tpill);
            }
        }
        if st.tb_assistant
            && glyphs::button(
                ui,
                split_r,
                "omni_spark",
                Glyph::Sparkle,
                c.accent,
                c.surface_hover,
                None,
                "Claude (Ctrl+Maiusc+A)",
            )
        {
            out.actions.push(Action::cmd("claude_toggle", ""));
        }
        let starred = active.as_ref().is_some_and(|t| {
            self.data
                .bookmarks
                .iter()
                .any(|b| b.url.as_deref() == Some(t.url.as_str()))
        });
        if st.tb_star
            && glyphs::button(
                ui,
                star_r,
                "omni_star",
                Glyph::Star,
                if starred { c.accent } else { c.text_dim },
                c.surface_hover,
                None,
                "Aggiungi ai segnalibri (Ctrl+D)",
            )
        {
            out.actions.push(Action::BookmarkToggle);
        }
        if starred && st.tb_star {
            // riempimento leggero della stella
            ui.painter()
                .circle_filled(star_r.center(), 3.0, c.accent.gamma_multiply(0.8));
        }

        // campo di testo dell'URL
        let text_left = omni.left() + 32.0;
        let text_right = (if native {
            omni.right() - 8.0
        } else {
            ix + 26.0
        })
        .max(text_left + 40.0);
        let text_rect = Rect::from_min_max(
            pos2(text_left, cy - 10.0),
            pos2(
                text_right.min(sec_r.left() - 4.0).max(text_left + 40.0),
                cy + 10.0,
            ),
        );
        let mut text_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("urlbar_ui")
                .max_rect(text_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let ctx = ui.ctx().clone();
        let id = url_id();
        let was_editing = self.url_editing;
        let now = ctx.input(|i| i.time);
        if pill_resp.clicked() && !was_editing {
            ctx.memory_mut(|m| m.request_focus(id));
        }
        let force_select = self.focus_url;
        if self.focus_url {
            ctx.memory_mut(|m| m.request_focus(id));
            self.focus_url = false;
            self.refocus_next = true;
        }
        // suggerimenti sul testo digitato; frecce/Tab consumati PRIMA del TextEdit
        let engine = self.settings.st.search_engine.clone();
        self.sugs = if self.sugg.open {
            let tabs: Vec<(TabId, String, String)> = model
                .tabs
                .iter()
                .map(|t| (t.id, t.title.clone(), t.url.clone()))
                .collect();
            let live: &[String] = if !self.live_for.is_empty()
                && self.sugg.typed.trim().starts_with(&self.live_for)
            {
                &self.live
            } else {
                &[]
            };
            crate::suggest::build(
                &self.sugg.typed,
                &crate::suggest::Sources {
                    tabs: &tabs,
                    bookmarks: &self.data.bookmarks,
                    history: &self.data.history,
                    live,
                    engine: &engine,
                    engine_custom: &self.settings.st.search_custom,
                },
            )
        } else {
            Vec::new()
        };
        let mut fill_cursor_end = false;
        if was_editing {
            let kr = self.sugg.keys(&ctx, &self.sugs);
            if let Some(f) = kr.fill {
                self.url_text = f;
                self.url_dirty = true;
                fill_cursor_end = true;
            }
        }
        let resp = text_ui.add_sized(
            text_rect.size(),
            egui::TextEdit::singleline(&mut self.url_text)
                .id(id)
                .frame(egui::Frame::NONE)
                .hint_text(if st.url_placeholder.trim().is_empty() {
                    "Cerca o digita un indirizzo"
                } else {
                    st.url_placeholder.trim()
                })
                .font(FontId::proportional(13.0))
                .margin(egui::Margin::symmetric(2, 1))
                .desired_width(text_rect.width()),
        );
        let has_focus = resp.has_focus();
        let gained = has_focus && !was_editing;
        if gained && let Some(t) = &active {
            // da ferma la barra accorcia un host lunghissimo: per modificarlo torna intero
            let full = crate::safe_text::display_url(&t.url);
            if self.url_text == crate::safe_text::short_url(&t.url) && self.url_text != full {
                self.url_text = full;
            }
        }
        if gained || force_select {
            // Solo al primo ingresso in focus: seleziona tutto. Nei frame successivi il
            // cursore NON viene toccato (clic, doppio clic, trascinamento, Ctrl+A...).
            set_cursor(&ctx, id, 0, Some(self.url_text.chars().count()));
        } else if fill_cursor_end {
            let n = self.url_text.chars().count();
            set_cursor(&ctx, id, n, None);
        }
        if resp.changed() {
            self.url_dirty = true;
            self.sugg.edited(now, &self.url_text);
        }
        if was_editing && !has_focus && !self.url_dirty {
            // nulla e' stato scritto: la barra torna alla forma da ferma
            self.last_synced = (0, String::new());
        }
        let active_url = active.as_ref().map(|t| t.url.clone()).unwrap_or_default();
        let omni_ctx_menu = |ui: &mut egui::Ui,
                             url_text: &mut String,
                             focus_url: &mut bool,
                             sugg: &mut crate::suggest::SuggUi,
                             out: &mut ShellOutput| {
            ui.set_width(210.0);
            let copy_src = if url_text.is_empty() {
                active_url.clone()
            } else {
                url_text.clone()
            };
            if !url_text.is_empty() && menu_row(ui, Some(Glyph::Copy), "Taglia", "Ctrl+X", false, c)
            {
                out.actions.push(Action::CopyText(std::mem::take(url_text)));
                sugg.close();
                *focus_url = true;
                ui.close();
            }
            if !copy_src.is_empty() && menu_row(ui, Some(Glyph::Copy), "Copia", "Ctrl+C", false, c)
            {
                out.actions.push(Action::CopyText(copy_src));
                ui.close();
            }
            if menu_row(ui, Some(Glyph::Plus), "Incolla", "Ctrl+V", false, c) {
                out.actions.push(Action::ClipboardPaste {
                    home: false,
                    go: false,
                });
                ui.close();
            }
            if menu_row(ui, Some(Glyph::Search), "Incolla e vai", "", false, c) {
                out.actions.push(Action::ClipboardPaste {
                    home: false,
                    go: true,
                });
                ui.close();
            }
            if !url_text.is_empty() {
                ui.separator();
                if menu_row(ui, None, "Seleziona tutto", "Ctrl+A", false, c) {
                    *focus_url = true;
                    ui.close();
                }
            }
        };
        resp.context_menu(|ui| {
            omni_ctx_menu(
                ui,
                &mut self.url_text,
                &mut self.focus_url,
                &mut self.sugg,
                out,
            );
        });
        pill_resp.context_menu(|ui| {
            omni_ctx_menu(
                ui,
                &mut self.url_text,
                &mut self.focus_url,
                &mut self.sugg,
                out,
            );
        });
        self.url_editing = has_focus;
        if gained {
            self.close_popovers();
            self.refocus_next = true;
        }
        if !has_focus && self.sugg.open && !self.sugg_debug {
            // Il clic su una riga del dropdown fa perdere il focus al campo: resta aperto
            // finche' il puntatore e' sul dropdown.
            let over = ctx
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|p| self.sugg.rect.expand(2.0).contains(p));
            if !over {
                self.sugg.close();
            }
        }
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if enter {
            let (ctrl, shift, alt) =
                ui.input(|i| (i.modifiers.command, i.modifiers.shift, i.modifiers.alt));
            let new_tab = ctrl || alt;
            match self.sugg.selected.and_then(|i| self.sugs.get(i)).cloned() {
                Some(s) => {
                    if let crate::suggest::SugKind::Tab(tab) = s.kind
                        && !new_tab
                    {
                        out.actions.push(Action::Activate(tab));
                    } else {
                        out.actions.push(Action::Navigate {
                            input: s.target,
                            new_tab,
                            split: shift,
                        });
                    }
                }
                None => out.actions.push(Action::Navigate {
                    input: self.url_text.clone(),
                    new_tab,
                    split: shift,
                }),
            }
            self.url_editing = false;
            self.sugg.close();
            self.last_synced = (0, String::new());
        }
        if has_focus && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.url_editing = false;
            self.sugg.close();
            self.last_synced = (0, String::new());
            resp.surrender_focus();
        }
        if let Some(q) = self.sugg.pump(&ctx, self.settings.st.suggest_google) {
            out.actions.push(Action::SuggestFetch(q));
        }
    }

    /// Menu tasto destro sulla barra: mostra/nasconde i singoli pulsanti.
    fn toolbar_context_menu(
        &mut self,
        resp: &egui::Response,
        model: &mut Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) {
        let st = self.settings.st.clone();
        let set = |key: &str, now: bool, out: &mut ShellOutput| {
            out.actions.push(Action::SettingsSet {
                key: key.to_string(),
                value: (!now).to_string(),
            });
        };
        let popup = self.ctx_popup(resp, "toolbar");
        popup.show(|ui| {
            ui.set_width(264.0);
            ui.label(
                RichText::new("PULSANTI DELLA BARRA")
                    .size(10.5)
                    .color(c.text_dim),
            );
            let mut home = model.ui_cfg.show_home_button;
            if super::popups::menu_switch_row(ui, "Home", &mut home, c) {
                model.ui_cfg.show_home_button = home;
                out.actions.push(Action::SaveUiPrefs);
            }
            let rows: [(&str, &str, bool); 8] = [
                (
                    "Mostra/nascondi barra laterale",
                    "tb_sidebar",
                    st.tb_sidebar,
                ),
                ("Badge scudo AdBlock", "tb_shield", st.tb_shield),
                ("Stella segnalibro", "tb_star", st.tb_star),
                ("Vista divisa", "tb_split", st.tb_split),
                ("Userscript", "tb_userscript", st.tb_userscript),
                ("Password di RustPass", "tb_rustpass", st.tb_rustpass),
                ("Impostazioni", "tb_settings", st.tb_settings),
                ("Avatar profilo", "tb_avatar", st.tb_avatar),
            ];
            for (label, key, on) in rows {
                let mut v = on;
                if super::popups::menu_switch_row(ui, label, &mut v, c) {
                    set(key, on, out);
                }
            }
            let mut v = st.tb_assistant;
            if super::popups::menu_switch_row(ui, "Pulsante Claude", &mut v, c) {
                set("tb_assistant", st.tb_assistant, out);
            }
            let mut ram = model.ui_cfg.show_ram_badge;
            if super::popups::menu_switch_row(ui, "Badge RAM", &mut ram, c) {
                model.ui_cfg.show_ram_badge = ram;
                out.actions.push(Action::SaveUiPrefs);
            }
            let mut bar = model.bookmarks_bar;
            if super::popups::menu_switch_row(ui, "Barra dei preferiti", &mut bar, c) {
                out.actions.push(Action::ToggleBookmarksBar);
            }
            let mut v = st.show_ws_strip;
            if super::popups::menu_switch_row(ui, "Striscia Workspace in alto", &mut v, c) {
                set("show_ws_strip", st.show_ws_strip, out);
            }
            super::popups::separator(ui, c);
            if menu_row(
                ui,
                Some(Glyph::Edit),
                "Personalizza scritte e barra...",
                "",
                false,
                c,
            ) {
                self.settings_state.debug_select("look", 0.0);
                out.actions.push(Action::OpenPage(NativePage::Settings));
                ui.close();
            }
        });
    }

    /// Nome dell'account mostrato nell'avatar: Google collegato oppure il workspace.
    pub(super) fn account_name(&self, model: &Model) -> String {
        let label = self.google.account_label();
        if !label.is_empty() {
            return label;
        }
        model
            .active_workspace()
            .map_or("Profilo".to_string(), |w| w.name.clone())
    }

    // ---------------------------------------------------------------------------------
    // Sidebar sinistra: gruppi collassabili + footer fisso
    // ---------------------------------------------------------------------------------
    pub(super) fn sidebar_tabs(
        &mut self,
        ui: &mut egui::Ui,
        model: &mut Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) {
        let full = ui.max_rect();
        let footer_h = 98.0;
        let list_rect = Rect::from_min_max(full.min, pos2(full.right(), full.bottom() - footer_h));
        self.tab_rects.clear();
        let mut list = ui.new_child(egui::UiBuilder::new().max_rect(list_rect));
        egui::ScrollArea::vertical()
            .id_salt("sb_scroll")
            .auto_shrink([false, false])
            .show(&mut list, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for group in model.group_names() {
                    self.group_header(ui, &group, model, c, out);
                    if self.collapsed_groups.contains(&group) {
                        continue;
                    }
                    let ids: Vec<TabId> = model
                        .tabs
                        .iter()
                        .filter(|t| t.group == group)
                        .map(|t| t.id)
                        .collect();
                    for id in ids {
                        let Some(idx) = model.index_of(id) else {
                            continue;
                        };
                        let t = model.tabs[idx].clone();
                        let (r, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 32.0),
                            Sense::hover(),
                        );
                        self.tab_row(ui, r, &t, false, model, c, out);
                        self.tab_rects.push((id, r));
                    }
                    ui.add_space(6.0);
                }
                // gruppi salvati senza schede aperte: un clic le riapre
                for group in model.closed_groups() {
                    self.group_header(ui, &group, model, c, out);
                    ui.add_space(6.0);
                }
                let (r, resp) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::click());
                crate::a11y::button(&resp, "Nuova scheda");
                if resp.hovered() {
                    ui.painter()
                        .rect_filled(r, CornerRadius::same(7), c.surface_hover);
                }
                glyphs::draw(
                    ui.painter(),
                    Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), Vec2::splat(16.0)),
                    c.text_dim,
                    Glyph::Plus,
                );
                ui.painter().text(
                    pos2(r.left() + 34.0, r.center().y),
                    Align2::LEFT_CENTER,
                    "Nuova scheda",
                    FontId::proportional(13.0),
                    c.text_dim,
                );
                if resp.clicked() {
                    out.actions.push(Action::NewTab);
                }
            });

        // -- footer fisso: RAM + profilo ---------------------------------------------------
        let foot = Rect::from_min_max(pos2(full.left(), full.bottom() - footer_h + 8.0), full.max);
        let hibernated = model
            .tabs
            .iter()
            .filter(|t| t.state == TabState::Hibernated)
            .count()
            + model.parked.values().map(|p| p.tabs.len()).sum::<usize>();
        let card = Rect::from_min_size(foot.min, Vec2::new(foot.width(), 40.0));
        let resp = ui.interact(card, ui.scope_id().with("ram_card"), Sense::click());
        crate::a11y::button(&resp, "Memoria e schede ibernate");
        {
            let p = ui.painter();
            p.rect_filled(
                card,
                CornerRadius::same(10),
                if resp.hovered() {
                    c.surface_hover
                } else {
                    c.surface
                },
            );
            p.rect_stroke(
                card,
                CornerRadius::same(10),
                Stroke::new(1.0, c.border),
                StrokeKind::Inside,
            );
            glyphs::draw(
                p,
                Rect::from_center_size(
                    pos2(card.left() + 17.0, card.center().y),
                    Vec2::splat(16.0),
                ),
                c.text_dim,
                Glyph::DriveTray,
            );
            let mb = if self.res.total_mb > 1.0 {
                format!("{:.0} MB", self.res.total_mb)
            } else {
                "—".to_string()
            };
            let txt_clip = Rect::from_min_max(
                pos2(card.left() + 31.0, card.top()),
                pos2(card.right() - 32.0, card.bottom()),
            );
            let galley = p.layout_no_wrap(
                format!("RAM: {mb} · {hibernated} Ibernate"),
                FontId::proportional(11.4),
                c.text_dim,
            );
            p.with_clip_rect(txt_clip).galley(
                pos2(txt_clip.left(), card.center().y - galley.size().y / 2.0),
                galley,
                c.text_dim,
            );
            let rc = pos2(card.right() - 17.0, card.center().y);
            p.circle_stroke(rc, 7.5, Stroke::new(2.3, c.border));
            let frac = if self.res.cap_mb > 0 {
                (self.res.total_mb / self.res.cap_mb as f64).clamp(0.08, 1.0) as f32
            } else {
                0.28
            };
            let ring_col = if c.dark {
                Color32::from_rgb(0x38, 0xBD, 0xF8)
            } else {
                Color32::from_rgb(0x0E, 0xA5, 0xE9)
            };
            let steps = 24;
            let pts: Vec<egui::Pos2> = (0..=steps)
                .map(|i| {
                    let a = -std::f32::consts::FRAC_PI_2
                        + std::f32::consts::TAU * frac * (i as f32 / steps as f32);
                    pos2(rc.x + 7.5 * a.cos(), rc.y + 7.5 * a.sin())
                })
                .collect();
            p.add(egui::Shape::line(pts, Stroke::new(2.3, ring_col)));
        }
        let resp = resp.on_hover_text(
            "Risparmio memoria: clic per popup rapido, tasto destro per Monitor risorse",
        );
        if resp.clicked() {
            self.toggle_pop(Pop::Memory, card);
        }
        resp.context_menu(|ui| {
            ui.set_min_width(210.0);
            if menu_row(
                ui,
                Some(Glyph::Chip),
                "Apri Monitor risorse",
                "Maiusc+Esc",
                false,
                c,
            ) {
                self.monitor_open = true;
                ui.close();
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
                ui.close();
            }
        });

        let prof = Rect::from_min_size(
            pos2(foot.left(), card.bottom() + 8.0),
            Vec2::new(foot.width(), 34.0),
        );
        let presp = ui.interact(prof, ui.scope_id().with("profile_row"), Sense::click());
        crate::a11y::button(&presp, "Account");
        if presp.hovered() {
            ui.painter()
                .rect_filled(prof, CornerRadius::same(8), c.surface_hover);
        }
        let name = self.account_name(model);
        super::chrome::avatar(
            ui.painter(),
            pos2(prof.left() + 18.0, prof.center().y),
            12.0,
            &name,
        );
        let shown = {
            let mut cs = name.chars();
            match cs.next() {
                Some(f) => f.to_uppercase().collect::<String>() + cs.as_str(),
                None => String::new(),
            }
        };
        let shown = super::popups::ellipsize(
            ui.painter(),
            &shown,
            &FontId::proportional(13.0),
            prof.width() - 46.0,
        );
        ui.painter().text(
            pos2(prof.left() + 38.0, prof.center().y),
            Align2::LEFT_CENTER,
            shown,
            FontId::proportional(13.0),
            c.text,
        );
        if presp
            .on_hover_text("Account Google e sincronizzazione")
            .clicked()
        {
            out.actions.push(Action::OpenPage(NativePage::Google));
        }
    }

    fn group_header(
        &mut self,
        ui: &mut egui::Ui,
        group: &str,
        model: &mut Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) {
        let label = if group.is_empty() { "Schede" } else { group };
        let open = model.tabs.iter().filter(|t| t.group == group).count();
        let closed = open == 0;
        let collapsed = closed || self.collapsed_groups.contains(group);
        let (r, resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
        resp.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::Button,
                true,
                !collapsed,
                format!("Gruppo {label}"),
            )
        });
        if resp.hovered() {
            ui.painter().rect_filled(
                r,
                CornerRadius::same(6),
                c.surface_hover.gamma_multiply(0.6),
            );
        }
        glyphs::draw(
            ui.painter(),
            Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), Vec2::splat(12.0)),
            c.text_dim,
            if collapsed {
                Glyph::ChevronRight
            } else {
                Glyph::ChevronDown
            },
        );
        let label_col = if group.is_empty() {
            c.text_dim
        } else {
            group_fg(model.group_color(group), c.dark)
        };
        ui.painter().text(
            pos2(r.left() + 28.0, r.center().y),
            Align2::LEFT_CENTER,
            label.to_uppercase(),
            FontId::proportional(11.5),
            if closed {
                label_col.gamma_multiply(0.75)
            } else {
                label_col
            },
        );
        if collapsed {
            // quante schede ci sono dentro (`gruppo-compresso.png`)
            let n = if closed {
                saved_count(model, group)
            } else {
                open
            };
            let pill =
                Rect::from_center_size(pos2(r.right() - 20.0, r.center().y), Vec2::new(24.0, 18.0));
            ui.painter()
                .rect_filled(pill, CornerRadius::same(9), c.surface_hover);
            ui.painter().text(
                pill.center(),
                Align2::CENTER_CENTER,
                n.to_string(),
                FontId::proportional(11.0),
                c.text_dim,
            );
        }
        if closed {
            let resp = resp.on_hover_text(closed_group_tip(model, group));
            if resp.clicked() {
                out.actions.push(Action::OpenGroup(group.to_string()));
            }
            resp.context_menu(|ui| closed_group_menu(ui, group, c, out));
            return;
        }
        if resp.clicked() {
            if collapsed {
                self.collapsed_groups.remove(group);
            } else {
                self.collapsed_groups.insert(group.to_string());
            }
            // gruppi compressi: fanno parte della sessione salvata
            out.actions.push(Action::SaveSession);
        }
        if resp.secondary_clicked() {
            self.group_edit = group.to_string();
        }
        resp.context_menu(|ui| self.group_menu(ui, group, collapsed, model, c, out));
    }

    /// Menu di un gruppo (intestazione nella barra laterale o chip nella barra in alto).
    fn group_menu(
        &mut self,
        ui: &mut egui::Ui,
        group: &str,
        collapsed: bool,
        model: &mut Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) {
        ui.set_min_width(210.0);
        if menu_row(
            ui,
            Some(Glyph::Plus),
            "Nuova scheda nel gruppo",
            "",
            false,
            c,
        ) {
            let max_id = model.tabs.iter().map(|t| t.id).max().unwrap_or(0);
            self.new_tab_group = Some((group.to_string(), max_id));
            out.actions.push(Action::NewTab);
            ui.close();
        }
        if menu_row(
            ui,
            Some(if collapsed {
                Glyph::ChevronDown
            } else {
                Glyph::ChevronRight
            }),
            if collapsed {
                "Espandi gruppo"
            } else {
                "Comprimi gruppo"
            },
            "",
            false,
            c,
        ) {
            if collapsed {
                self.collapsed_groups.remove(group);
            } else {
                self.collapsed_groups.insert(group.to_string());
            }
            // gruppi compressi: fanno parte della sessione salvata
            out.actions.push(Action::SaveSession);
            ui.close();
        }
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new("Rinomina gruppo")
                .size(11.0)
                .color(c.text_dim),
        );
        let te = ui.add(
            egui::TextEdit::singleline(&mut self.group_edit)
                .id_salt("group_rename")
                .desired_width(190.0),
        );
        if te.lost_focus()
            && ui.input(|i| i.key_pressed(Key::Enter))
            && !self.group_edit.trim().is_empty()
        {
            out.actions.push(Action::RenameGroup {
                from: group.to_string(),
                to: self.group_edit.trim().to_string(),
            });
            ui.close();
        }
        if !group.is_empty() {
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Colore").size(11.0).color(c.text_dim));
            let current = model.group_color_index(group);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                for (i, (name, rgb)) in crate::model::GROUP_COLORS.iter().enumerate() {
                    let (r, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
                    let col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                    ui.painter().circle_filled(r.center(), 7.0, col);
                    if i == current {
                        ui.painter()
                            .circle_stroke(r.center(), 8.5, Stroke::new(1.5, c.text));
                    }
                    let resp = resp.on_hover_text(*name);
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::RadioButton,
                            true,
                            i == current,
                            *name,
                        )
                    });
                    if resp.clicked() {
                        model.group_colors.insert(group.to_string(), i as u8);
                        out.actions.push(Action::SaveSession);
                    }
                }
            });
            ui.add_space(2.0);
        }
        ui.separator();
        let named = !group.is_empty();
        if named && menu_row(ui, Some(Glyph::Folder), "Separa il gruppo", "", false, c) {
            out.actions.push(Action::RenameGroup {
                from: group.to_string(),
                to: String::new(),
            });
            ui.close();
        }
        let close = if named {
            "Chiudi gruppo (resta salvato)"
        } else {
            "Chiudi tutte le schede"
        };
        let mut close_all = menu_row(ui, Some(Glyph::Close), close, "", false, c);
        if named && menu_row(ui, Some(Glyph::Trash), "Elimina gruppo", "", true, c) {
            out.actions.push(Action::ForgetGroup(group.to_string()));
            close_all = true;
        }
        if close_all {
            for t in model.tabs.iter().filter(|t| t.group == group) {
                out.actions.push(Action::CloseTab(t.id));
            }
            ui.close();
        }
    }

    /// Riga scheda: pillola piena se attiva, badge dominio, titolo, indicatori a destra.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tab_row(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        t: &TabModel,
        horizontal: bool,
        model: &mut Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) {
        let active = t.id == model.active;
        let in_split = model.split.is_some() && model.visible_tabs().contains(&t.id);
        let rect_hovered = ui.rect_contains_pointer(rect);
        let show_close = rect_hovered || (horizontal && rect.width() >= 112.0) || active;
        let close_rect = Rect::from_center_size(
            pos2(rect.right() - 16.0, rect.center().y),
            Vec2::splat(18.0),
        );
        let tab_hit = if show_close {
            Rect::from_min_max(
                rect.min,
                pos2((close_rect.left() - 2.0).max(rect.left()), rect.bottom()),
            )
        } else {
            rect
        };
        let resp = ui.interact(
            tab_hit,
            ui.scope_id().with(("tab", t.id)),
            Sense::click_and_drag(),
        );
        crate::a11y::choice(&resp, &t.display_title(), active);
        if resp.hovered() && !active {
            out.hover_tab = Some(t.id);
        }
        let hv = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("hv"), rect_hovered && !active, 0.12);
        let p = ui.painter();
        if horizontal {
            let top_round = CornerRadius {
                nw: 10,
                ne: 10,
                sw: 0,
                se: 0,
            };
            if active {
                let fill = chrome_fill(c);
                p.rect_filled(rect, top_round, fill);
            } else if hv > 0.0 {
                p.rect_filled(
                    rect.shrink2(Vec2::new(2.0, 3.0)),
                    CornerRadius::same(8),
                    chrome_fill(c).gamma_multiply(0.55 * hv),
                );
            }
        } else {
            let radius = CornerRadius::same(7);
            if active {
                p.rect_filled(rect, radius, c.tab_active);
            } else if hv > 0.0 {
                p.rect_filled(rect, radius, c.surface_hover.gamma_multiply(0.7 * hv));
            }
        }
        let dim = match t.state {
            TabState::Active => 1.0,
            TabState::Frozen => 0.82,
            TabState::Hibernated => 0.72,
        };
        let badge =
            Rect::from_center_size(pos2(rect.left() + 17.0, rect.center().y), Vec2::splat(18.0));
        favicon(p, badge, t, c, dim);
        let identity = model.identity(&t.identity).cloned();
        if let Some(i) = &identity {
            // linea del colore dell'identita': in alto nella barra, a sinistra nella laterale
            let col = Color32::from_rgb(i.color[0], i.color[1], i.color[2]);
            let mark = if horizontal {
                Rect::from_min_size(
                    rect.min + Vec2::new(10.0, 1.0),
                    Vec2::new((rect.width() - 20.0).max(4.0), 3.0),
                )
            } else {
                Rect::from_min_size(
                    rect.min + Vec2::new(1.0, 5.0),
                    Vec2::new(3.0, (rect.height() - 10.0).max(4.0)),
                )
            };
            p.rect_filled(mark, CornerRadius::same(2), col);
        }
        if t.loading {
            p.circle_stroke(badge.center(), 11.0, Stroke::new(1.5, c.accent));
        }
        // indicatori a destra (o chiudi)
        let mut right = rect.right() - 8.0;
        if show_close {
            let cr = ui.interact(
                close_rect,
                ui.scope_id().with(("close", t.id)),
                Sense::click(),
            );
            crate::a11y::button(&cr, &format!("Chiudi {}", t.display_title()));
            if cr.hovered() {
                ui.painter()
                    .rect_filled(close_rect, CornerRadius::same(5), c.surface_hover);
            }
            glyphs::draw(
                ui.painter(),
                close_rect.shrink(2.0),
                if cr.hovered() { c.text } else { c.text_dim },
                Glyph::Close,
            );
            if cr.on_hover_text("Chiudi scheda (Ctrl+W)").clicked() {
                out.actions.push(Action::CloseTab(t.id));
            }
            right -= 22.0;
        } else {
            if t.pinned {
                glyphs::draw(
                    ui.painter(),
                    Rect::from_center_size(pos2(right - 7.0, rect.center().y), Vec2::splat(14.0)),
                    c.text_dim,
                    Glyph::Pin,
                );
                right -= 18.0;
            }
            if in_split && !horizontal {
                glyphs::draw(
                    ui.painter(),
                    Rect::from_center_size(pos2(right - 7.0, rect.center().y), Vec2::splat(14.0)),
                    c.text_dim,
                    Glyph::Split,
                );
                right -= 18.0;
            }
            if t.audio || t.muted {
                let sp =
                    Rect::from_center_size(pos2(right - 8.0, rect.center().y), Vec2::splat(16.0));
                let sr = ui.interact(sp, ui.scope_id().with(("mute", t.id)), Sense::click());
                crate::a11y::button(&sr, "Audio scheda: attiva o disattiva");
                glyphs::draw(
                    ui.painter(),
                    sp,
                    if t.muted { c.text_dim } else { c.accent },
                    if t.muted {
                        Glyph::SoundOff
                    } else {
                        Glyph::Waves
                    },
                );
                if sr
                    .on_hover_text("Audio scheda (clic per silenziare)")
                    .clicked()
                {
                    out.actions.push(Action::ToggleMute(t.id));
                }
                right -= 20.0;
            }
        }
        let text_rect = Rect::from_min_max(
            pos2(rect.left() + 33.0, rect.top()),
            pos2(right.max(rect.left() + 34.0), rect.bottom()),
        );
        let text_col = c.text.gamma_multiply(dim);
        let galley =
            ui.painter()
                .layout_no_wrap(t.display_title(), FontId::proportional(13.0), text_col);
        ui.painter().with_clip_rect(text_rect).galley(
            pos2(text_rect.left(), rect.center().y - galley.size().y / 2.0),
            galley,
            text_col,
        );

        if resp.clicked() {
            out.actions.push(Action::Activate(t.id));
        }
        if resp.middle_clicked() {
            out.actions.push(Action::CloseTab(t.id));
        }
        let state_tip = match t.state {
            TabState::Active => "",
            TabState::Frozen => " · Congelata (0% CPU)",
            TabState::Hibernated => " · Ibernata (0 MB RAM)",
        };
        let who = identity.map_or(String::new(), |i| format!("\nIdentita': {}", i.name));
        resp.clone().on_hover_text(if t.is_native() {
            format!("{}{state_tip}{who}", t.display_title())
        } else {
            let url = crate::safe_text::elide_end(&crate::safe_text::short_url(&t.url), 300);
            format!("{}\n{url}{state_tip}{who}", t.display_title())
        });
        self.tab_context_menu(&resp, t, model, c, out);

        // trascinamento: riordino e cambio gruppo; fuori dalla finestra = nuova finestra
        if resp.drag_started() {
            self.drag_from = model.index_of(t.id);
        }
        if resp.dragged()
            && let Some(p) = ui.ctx().input(|i| i.pointer.latest_pos())
        {
            self.drag_last = Some(p);
        }
        let screen = ui.ctx().content_rect();
        if resp.drag_stopped()
            && self.drag_from.is_some()
            && model.tabs.len() > 1
            && self
                .drag_last
                .take()
                .is_some_and(|p| !screen.shrink(2.0).contains(p))
        {
            self.drag_from = None;
            out.actions.push(Action::DetachTab(t.id));
        } else if resp.drag_stopped()
            && let (Some(from), Some(pt)) = (self.drag_from.take(), ui.ctx().pointer_interact_pos())
        {
            let target = self.tab_rects.iter().position(|(_, r)| {
                if horizontal {
                    pt.x < r.center().x
                } else {
                    pt.y < r.center().y
                }
            });
            let to = target
                .and_then(|i| self.tab_rects.get(i))
                .and_then(|(id, _)| model.index_of(*id))
                .unwrap_or(model.tabs.len().saturating_sub(1));
            if to != from && to < model.tabs.len() {
                if !horizontal {
                    let g = model.tabs[to].group.clone();
                    model.tabs[from].group = g;
                }
                out.actions.push(Action::MoveTab { from, to });
            }
        }
    }

    fn tab_context_menu(
        &mut self,
        resp: &egui::Response,
        t: &TabModel,
        model: &mut Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) {
        let anchor = resp.rect;
        let popup = if self.debug_menu.as_deref() == Some("tab") && t.id == model.active {
            self.ctx_popup(resp, "tab")
        } else {
            egui::Popup::context_menu(resp)
        };
        popup.show(|ui| {
            ui.set_width(248.0);
            let id = t.id;
            if menu_row(ui, Some(Glyph::Plus), "Nuova scheda sotto", "", false, c) {
                out.actions.push(Action::NewTab);
                ui.close();
            }
            if menu_row(ui, Some(Glyph::Reload), "Ricarica", "Ctrl+R", false, c) {
                out.actions.push(Action::Activate(id));
                out.actions.push(Action::Reload { hard: false });
                ui.close();
            }
            if menu_row(ui, Some(Glyph::Copy), "Duplica scheda", "", false, c) {
                out.actions.push(Action::DuplicateTab(id));
                ui.close();
            }
            if model.tabs.len() > 1
                && menu_row(
                    ui,
                    Some(Glyph::Window),
                    "Sposta in una nuova finestra",
                    "",
                    false,
                    c,
                )
            {
                out.actions.push(Action::DetachTab(id));
                ui.close();
            }
            if !t.is_native() && menu_row(ui, Some(Glyph::Copy), "Copia indirizzo", "", false, c) {
                out.actions.push(Action::CopyText(t.url.clone()));
                ui.close();
            }
            if menu_row(
                ui,
                Some(Glyph::Pin),
                if t.pinned {
                    "Sblocca scheda"
                } else {
                    "Fissa scheda"
                },
                "",
                false,
                c,
            ) {
                out.actions.push(Action::TogglePin(id));
                ui.close();
            }
            if menu_row(
                ui,
                Some(Glyph::SoundOff),
                if t.muted {
                    "Riattiva audio sito"
                } else {
                    "Silenzia sito"
                },
                "",
                false,
                c,
            ) {
                out.actions.push(Action::ToggleMute(id));
                ui.close();
            }
            super::popups::submenu_row(ui, Glyph::Folder, "Sposta nel gruppo", c, |ui| {
                ui.set_min_width(200.0);
                for g in model.group_names() {
                    let label = if g.is_empty() {
                        "Schede".to_string()
                    } else {
                        g.clone()
                    };
                    if menu_row(ui, Some(Glyph::Folder), &label, "", false, c) {
                        out.actions.push(Action::SetGroup(id, g));
                        ui.close();
                    }
                }
                ui.separator();
                if menu_row(ui, Some(Glyph::Plus), "Nuovo gruppo", "", false, c) {
                    out.actions
                        .push(Action::SetGroup(id, model.new_group_name()));
                    ui.close();
                }
            });
            if !t.is_native() {
                for (title, beside) in [("Riapri come...", false), ("Affianca come...", true)] {
                    super::popups::submenu_row(ui, Glyph::Globe, title, c, |ui| {
                        ui.set_min_width(210.0);
                        let ws = model
                            .active_workspace()
                            .map_or("Workspace".to_string(), |w| w.name.clone());
                        let mut rows = vec![(String::new(), ws, None)];
                        rows.extend(model.identities.iter().map(|i| {
                            let col = Color32::from_rgb(i.color[0], i.color[1], i.color[2]);
                            (i.id.clone(), i.name.clone(), Some(col))
                        }));
                        for (identity, name, col) in rows {
                            // la stessa identita' si puo' affiancare, non riaprire
                            if identity == t.identity && !beside {
                                continue;
                            }
                            let r = menu_row_dot(ui, col.unwrap_or(c.text_dim), &name, c);
                            if r {
                                out.actions.push(Action::ReopenAs {
                                    tab: id,
                                    identity,
                                    beside,
                                });
                                ui.close();
                            }
                        }
                        ui.separator();
                        if menu_row(
                            ui,
                            Some(Glyph::Plus),
                            "Nuova identita' temporanea",
                            "",
                            false,
                            c,
                        ) {
                            out.actions.push(Action::ReopenAs {
                                tab: id,
                                identity: "new".into(),
                                beside,
                            });
                            ui.close();
                        }
                        if menu_row(ui, Some(Glyph::Edit), "Gestisci identita'...", "", false, c) {
                            out.actions
                                .push(Action::cmd("settings_section", "Workspace"));
                            ui.close();
                        }
                    });
                }
            }
            if menu_row(ui, Some(Glyph::Edit), "Rinomina scheda...", "", false, c) {
                let cur = t.custom_title.clone();
                self.open_tab_rename(id, &cur, anchor);
                ui.close();
            }
            if menu_row(ui, Some(Glyph::Split), "Apri in vista divisa", "", false, c) {
                out.actions.push(Action::OpenInSplit(id));
                ui.close();
            }
            if !t.is_native()
                && t.state == TabState::Active
                && id != model.active
                && menu_row(ui, Some(Glyph::Snow), "Iberna scheda ora", "", false, c)
            {
                out.actions.push(Action::HibernateTab(id));
                ui.close();
            }
            if !t.is_native()
                && t.state != TabState::Active
                && menu_row(ui, Some(Glyph::Sync), "Risveglia scheda", "", false, c)
            {
                out.actions.push(Action::Activate(id));
                ui.close();
            }
            ui.separator();
            if menu_row(ui, Some(Glyph::Close), "Chiudi scheda", "Ctrl+W", false, c) {
                out.actions.push(Action::CloseTab(id));
                ui.close();
            }
            if menu_row(
                ui,
                Some(Glyph::Close),
                "Chiudi schede a destra",
                "",
                false,
                c,
            ) {
                out.actions.push(Action::CloseRight(id));
                ui.close();
            }
            if menu_row(
                ui,
                Some(Glyph::Trash),
                "Chiudi le altre schede",
                "",
                true,
                c,
            ) {
                out.actions.push(Action::CloseOthers(id));
                ui.close();
            }
        });
    }

    // ---------------------------------------------------------------------------------
    // Area centrale: pannelli incorniciati con mini-barra header (~28 px)
    // ---------------------------------------------------------------------------------
    pub(super) fn layout_panes(
        &mut self,
        ui: &mut egui::Ui,
        model: &mut Model,
        content: Rect,
        c: &Colors,
        out: &mut ShellOutput,
    ) {
        let Some(active) = model.active_tab().cloned() else {
            return;
        };
        let area = if self.fullscreen {
            content
        } else {
            content.shrink(PANE_PAD)
        };
        // (tab, card, indice del riquadro)
        let mut cards: Vec<(TabId, Rect, usize)> = Vec::new();
        model.normalize_split();
        match model.split.clone() {
            Some(s) => {
                let (panes, gaps) = pane_rects(area, s.dir, &s.sizes);
                let span = split_span(area, s.dir, s.panes());
                for (i, gap) in gaps.iter().enumerate() {
                    let id = ui.scope_id().with(("split_divider", i));
                    let resp = ui
                        .interact(gap.expand(2.0), id, Sense::drag())
                        .on_hover_cursor(if s.dir == SplitDir::Vertical {
                            egui::CursorIcon::ResizeHorizontal
                        } else {
                            egui::CursorIcon::ResizeVertical
                        });
                    if resp.hovered() || resp.dragged() {
                        ui.painter()
                            .rect_filled(gap.shrink(1.5), CornerRadius::same(2), c.accent);
                    }
                    if resp.dragged()
                        && let Some(sp) = model.split.as_mut()
                    {
                        let d = resp.drag_delta();
                        let dv = if s.dir == SplitDir::Vertical {
                            d.x
                        } else {
                            d.y
                        };
                        sp.resize(i, dv / span);
                    }
                }
                cards.push((active.id, panes[0], 0));
                for (k, id) in s.others.iter().enumerate() {
                    cards.push((*id, panes[k + 1], k + 1));
                }
            }
            None => cards.push((active.id, area, 0)),
        }
        let split_on = model.split.is_some();
        let mut rects: Vec<(TabId, Rect)> = Vec::new();
        for (id, card, pane) in cards {
            let Some(t) = model.tab(id).cloned() else {
                continue;
            };
            let focused = split_on && model.split.as_ref().is_some_and(|s| s.focus == pane);
            let body = self.pane_frame(ui, card, &t, pane, split_on, focused, model, c, out);
            if let Some(f) = self.frauds.get(&id) {
                // niente posto per la pagina: resta nascosta e non riceve tasti
                super::fraud_page(ui, body, id, f, c, out);
                continue;
            }
            rects.push((id, body));
            if let Some(image) = self.previews.get(&id) {
                // larga quanto il riquadro, allineata in alto come la pagina
                let size = image.resolution_vec2();
                let shown = (body.height() * size.x / (body.width() * size.y).max(1.0)).min(1.0);
                let rect = Rect::from_min_size(
                    body.min,
                    Vec2::new(
                        body.width(),
                        body.width() * size.y / size.x.max(1.0) * shown,
                    ),
                );
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, shown));
                ui.painter_at(body)
                    .image(image.id(), rect, uv, egui::Color32::WHITE);
            }
            if t.crashed {
                super::crash_page(ui, body, &t, c, out);
            } else if let Some(page) = t.native_page() {
                match page {
                    NativePage::NewTab => self.newtab_page(ui, body, model, c, out),
                    NativePage::Settings => {
                        let r = self.settings_state.page(
                            ui,
                            body,
                            &self.settings,
                            c,
                            model,
                            &mut self.home,
                            &self.data,
                            &self.google,
                            &mut out.actions,
                        );
                        if let Some(p) = r.preview {
                            model.custom_theme = Some(p);
                        }
                        if r.save_theme.is_some() {
                            out.theme_save = r.save_theme;
                        }
                        if r.reset_theme {
                            out.theme_reset = true;
                            model.custom_theme = None;
                        }
                        if r.prefs_changed {
                            out.actions.push(Action::SaveUiPrefs);
                        }
                    }
                    NativePage::Google => {
                        ui.painter().rect_filled(body, 0.0, c.bg);
                        let w = (body.width() - 40.0).clamp(240.0, 780.0);
                        let x = body.left() + ((body.width() - w) / 2.0).max(16.0);
                        let col = egui::Rect::from_min_max(
                            egui::pos2(x, body.top() + 4.0),
                            egui::pos2(x + w, body.bottom() - 6.0),
                        );
                        let mut child = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(col)
                                .layout(egui::Layout::top_down(egui::Align::Min)),
                        );
                        child.add_space(6.0);
                        child.label(
                            egui::RichText::new(page.title())
                                .size(21.0)
                                .strong()
                                .color(c.text),
                        );
                        child.add_space(8.0);
                        self.google_state.account_page(
                            &mut child,
                            &self.google,
                            c,
                            &mut out.actions,
                        );
                    }
                    NativePage::Reader => {
                        let doc = t
                            .url
                            .strip_prefix(crate::model::READER_URL)
                            .and_then(|u| self.readers.get(u));
                        self.reader
                            .show(ui, body, doc, &self.settings.st, c, &mut out.actions);
                    }
                    NativePage::Tool(tool) => {
                        let empty = crate::sheet::Sheet::default();
                        self.sheet_state.show(
                            ui,
                            body,
                            tool,
                            self.sheets.get(&tool).unwrap_or(&empty),
                            &self.sheet_images,
                            c,
                            &mut out.actions,
                        );
                    }
                    _ => self
                        .pages
                        .show(ui, body, page, &self.data, c, &mut out.actions),
                }
            }
        }
        out.panes = rects;
    }

    /// Disegna cornice + header del pannello e restituisce il rettangolo del contenuto.
    #[allow(clippy::too_many_arguments)]
    fn pane_frame(
        &mut self,
        ui: &mut egui::Ui,
        card: Rect,
        t: &TabModel,
        pane: usize,
        split_on: bool,
        focused: bool,
        model: &mut Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) -> Rect {
        if self.fullscreen {
            return card;
        }
        let rad = CornerRadius::same(PANE_RADIUS);
        ui.painter().rect_filled(card, rad, c.surface);
        if model.layout == TabLayout::Horizontal && !split_on {
            return card;
        }
        let header = Rect::from_min_size(card.min, Vec2::new(card.width(), PANE_HEADER_H));
        ui.painter().line_segment(
            [
                pos2(header.left() + 1.0, header.bottom()),
                pos2(header.right() - 1.0, header.bottom()),
            ],
            Stroke::new(1.0, c.border),
        );
        // clic sull'header: porta il focus a questo riquadro
        let hresp = ui.interact(
            header,
            ui.scope_id().with(("pane_head", pane)),
            Sense::click(),
        );
        if hresp.clicked()
            && let Some(sp) = model.split.as_mut()
        {
            sp.focus = pane;
        }

        // linguetta della scheda attiva con × e pulsante +
        let galley =
            ui.painter()
                .layout_no_wrap(t.display_title(), FontId::proportional(12.0), c.text);
        // riquadri stretti: meno pulsanti e linguetta piu' corta, mai sovrapposti
        let compact = split_on && header.width() < 240.0;
        let last_pane = split_on && model.split.as_ref().is_some_and(|s| s.panes() == pane + 1);
        let right_count = if !split_on {
            1.0
        } else if compact {
            1.0 + f32::from(u8::from(pane == 0)) + f32::from(u8::from(last_pane))
        } else {
            2.0 + f32::from(u8::from(last_pane))
        };
        let avail = header.width() - 8.0 - (26.0 * right_count + 6.0) - 4.0;
        let show_plus = avail >= 96.0 + 28.0;
        let chip_w = (galley.size().x + 28.0 + 24.0)
            .min(avail - if show_plus { 28.0 } else { 0.0 })
            .max(28.0);
        let chip_x = chip_w >= 70.0;
        let chip = Rect::from_min_size(
            pos2(header.left() + 8.0, header.center().y - 12.0),
            Vec2::new(chip_w, 24.0),
        );
        let p = ui.painter();
        let pill_fill = if focused || !split_on {
            c.tab_active
        } else if c.dark {
            Color32::from_rgb(0x1E, 0x23, 0x2E)
        } else {
            Color32::from_rgb(0xF1, 0xF3, 0xF7)
        };
        p.rect_filled(chip, CornerRadius::same(7), pill_fill);
        let fav =
            Rect::from_center_size(pos2(chip.left() + 14.0, chip.center().y), Vec2::splat(15.0));
        favicon(p, fav, t, c, 1.0);
        if let Some(i) = model.identity(&t.identity) {
            // affiancando due account si deve capire subito di chi e' ogni riquadro
            let col = Color32::from_rgb(i.color[0], i.color[1], i.color[2]);
            p.rect_filled(
                Rect::from_min_max(
                    pos2(header.left() + 1.0, header.top()),
                    pos2(header.right() - 1.0, header.top() + 3.0),
                ),
                CornerRadius::same(2),
                col,
            );
        }
        let tr = Rect::from_min_max(
            pos2(chip.left() + 27.0, chip.top()),
            pos2(
                chip.right() - if chip_x { 22.0 } else { 4.0 },
                chip.bottom(),
            ),
        );
        p.with_clip_rect(tr).galley(
            pos2(tr.left(), chip.center().y - galley.size().y / 2.0),
            galley,
            c.text,
        );
        let x_r = Rect::from_center_size(
            pos2(chip.right() - 12.0, chip.center().y),
            Vec2::splat(16.0),
        );
        if chip_x
            && glyphs::button(
                ui,
                x_r,
                &format!("pane_x{pane}"),
                Glyph::Close,
                c.text_dim,
                c.surface_hover,
                None,
                "Chiudi scheda",
            )
        {
            out.actions.push(Action::CloseTab(t.id));
        }
        let plus = Rect::from_center_size(
            pos2(chip.right() + 14.0, chip.center().y),
            Vec2::splat(22.0),
        );
        if show_plus
            && glyphs::button(
                ui,
                plus,
                &format!("pane_p{pane}"),
                Glyph::Plus,
                c.text_dim,
                c.surface_hover,
                None,
                "Nuova scheda",
            )
        {
            out.actions.push(Action::NewTab);
        }

        // pulsanti a destra
        let rb = |i: f32| {
            Rect::from_center_size(
                pos2(header.right() - 16.0 - 26.0 * i, header.center().y),
                Vec2::splat(24.0),
            )
        };
        if split_on {
            let r1 = rb(0.0);
            if glyphs::button(
                ui,
                r1,
                &format!("pane_c{pane}"),
                Glyph::Close,
                c.text_dim,
                c.surface_hover,
                None,
                "Chiudi questo riquadro",
            ) {
                out.actions.push(Action::ClosePane(pane));
            }
            let r2 = rb(1.0);
            if compact && pane > 0 {
                // nei riquadri stretti lo scambio resta nel menu Disposizione del primo
            } else if pane > 0 {
                if glyphs::button(
                    ui,
                    r2,
                    &format!("pane_swap{pane}"),
                    Glyph::Swap,
                    c.text_dim,
                    c.surface_hover,
                    None,
                    "Sposta al primo posto",
                ) {
                    if let Some(sp) = model.split.as_mut() {
                        sp.focus = pane;
                    }
                    out.actions.push(Action::SwapSplit);
                }
            } else if glyphs::button(
                ui,
                r2,
                "pane_layout",
                Glyph::Split,
                c.text_dim,
                c.surface_hover,
                (self.pop == Pop::Layout).then_some(c.surface_hover),
                "Disposizione della vista divisa",
            ) {
                self.toggle_pop(Pop::Layout, r2);
            }
        } else if glyphs::button(
            ui,
            rb(0.0),
            "pane_split",
            Glyph::Split,
            c.text_dim,
            c.surface_hover,
            None,
            "Dividi in due riquadri (Ctrl+Maiusc+S)",
        ) {
            out.actions.push(Action::ToggleSplit);
        }
        // l'ultimo riquadro offre di aggiungerne un altro
        if last_pane
            && glyphs::button(
                ui,
                rb(if compact && pane > 0 { 1.0 } else { 2.0 }),
                "pane_add",
                Glyph::Columns,
                c.text_dim,
                c.surface_hover,
                None,
                "Aggiungi un riquadro",
            )
        {
            out.actions.push(Action::AddSplitPane);
        }

        // bordo sottile 1 px uniforme sui riquadri (senza riquadro blu acceso attorno alla pagina)
        let _ = focused;
        ui.painter()
            .rect_stroke(card, rad, Stroke::new(1.0, c.border), StrokeKind::Inside);
        Rect::from_min_max(
            pos2(card.left() + 1.0, header.bottom() + 1.0),
            pos2(card.right() - 1.0, card.bottom() - 1.0),
        )
    }
}

#[cfg(test)]
mod group_tests {
    use super::group_fg;
    use crate::model::GROUP_COLORS;
    use crate::theme::contrast;
    use egui::Color32;

    /// Etichette dei gruppi leggibili (WCAG AA 4,5:1) sulla chip, in chiaro e in scuro.
    #[test]
    fn group_labels_meet_wcag_aa() {
        for dark in [true, false] {
            let bar: [u8; 3] = if dark {
                [0x0D, 0x10, 0x17]
            } else {
                [0xDE, 0xE4, 0xF0]
            };
            let a = if dark { 0.30 } else { 0.16 };
            for (name, rgb) in GROUP_COLORS {
                let chip = Color32::from_rgb(
                    (f32::from(bar[0]) * (1.0 - a) + f32::from(rgb[0]) * a) as u8,
                    (f32::from(bar[1]) * (1.0 - a) + f32::from(rgb[1]) * a) as u8,
                    (f32::from(bar[2]) * (1.0 - a) + f32::from(rgb[2]) * a) as u8,
                );
                let ratio = contrast(group_fg(rgb, dark), chip);
                assert!(ratio >= 4.5, "{name} dark={dark}: {ratio:.2}");
            }
        }
    }
}
