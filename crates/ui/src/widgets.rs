//! Componenti condivisi (card, interruttori a pillola, segmented, pulsanti, chip, swatch):
//! stile coerente con i mockup di `ui_spec\`. Animazioni solo su transizione: a riposo
//! `animate_*` non richiede repaint.

use crate::glyphs::{self, Glyph};
use crate::theme::{self, Palette as Colors};
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Layout, Response, RichText, Sense, Stroke,
    StrokeKind, TextEdit, Ui, Vec2, pos2,
};

pub const CARD_RADIUS: u8 = 10;
pub const FADE: f32 = 0.16;

/// Card con bordo da 1 px e raggio 10 px.
pub fn card<R>(ui: &mut Ui, c: &Colors, add: impl FnOnce(&mut Ui) -> R) -> R {
    let r = egui::Frame::new()
        .fill(c.surface)
        .stroke(Stroke::new(1.0, c.border))
        .corner_radius(CornerRadius::same(CARD_RADIUS))
        .inner_margin(egui::Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        });
    ui.add_space(10.0);
    r.inner
}

pub fn card_title(ui: &mut Ui, c: &Colors, title: &str, subtitle: Option<&str>) {
    ui.label(RichText::new(title).size(14.5).strong().color(c.text));
    if let Some(s) = subtitle {
        ui.label(RichText::new(s).size(12.0).color(c.text_dim));
    }
    ui.add_space(6.0);
}

pub fn separator(ui: &mut Ui, c: &Colors) {
    ui.add_space(4.0);
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, c.border);
    ui.add_space(4.0);
}

/// Riga "etichetta + descrizione a sinistra, controllo a destra".
pub fn row(ui: &mut Ui, c: &Colors, label: &str, hint: Option<&str>, right: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - 190.0).max(160.0));
            ui.add_space(2.0);
            ui.label(RichText::new(label).size(13.0).color(c.text));
            if let Some(h) = hint {
                ui.label(RichText::new(h).size(11.5).color(c.text_dim));
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), right);
    });
}

fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t)
}

/// Interruttore a pillola animato (38 x 22 px). Restituisce true quando cambia.
pub fn switch(
    ui: &mut Ui,
    c: &Colors,
    id: impl std::hash::Hash + std::fmt::Debug,
    on: &mut bool,
) -> bool {
    let label = format!("{id:?}").trim_matches('"').to_string();
    switch_named(ui, c, id, on, &label)
}

/// Come [`switch`], con il nome letto dallo screen reader.
pub fn switch_named(
    ui: &mut Ui,
    c: &Colors,
    id: impl std::hash::Hash + std::fmt::Debug,
    on: &mut bool,
    label: &str,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(38.0, 22.0), Sense::click());
    let id = ui.make_persistent_id(id);
    let mut changed = false;
    if resp.clicked() {
        *on = !*on;
        changed = true;
    }
    crate::a11y::toggle(&resp, label, *on);
    let t = ui.ctx().animate_bool_with_time(id, *on, FADE);
    let hover = ui
        .ctx()
        .animate_bool_with_time(id.with("h"), resp.hovered(), 0.12);
    let off = if c.dark {
        Color32::from_gray(0x74)
    } else {
        Color32::from_gray(0x84)
    };
    let track = lerp(lerp(off, off.gamma_multiply(1.15), hover), c.accent, t);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(11), track);
    let r = 8.5;
    let x = egui::lerp((rect.left() + 11.0)..=(rect.right() - 11.0), t);
    p.circle_filled(pos2(x, rect.center().y), r, Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    changed
}

/// Riga con titolo/descrizione e interruttore; `Some(nuovo valore)` al clic.
pub fn toggle_row(
    ui: &mut Ui,
    c: &Colors,
    id: &str,
    label: &str,
    hint: Option<&str>,
    current: bool,
) -> Option<bool> {
    let mut v = current;
    let mut changed = false;
    row(ui, c, label, hint, |ui| {
        changed = switch_named(ui, c, id, &mut v, label);
    });
    changed.then_some(v)
}

/// Controllo segmentato; restituisce il valore scelto se diverso dall'attuale.
/// Se le voci non stanno su una riga vanno a capo su piu' pillole.
pub fn segmented(
    ui: &mut Ui,
    c: &Colors,
    id: &str,
    options: &[(&str, &str)],
    current: &str,
) -> Option<String> {
    let mut chosen = None;
    let font = FontId::proportional(12.5);
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, l)| {
            ui.painter()
                .layout_no_wrap(l.to_string(), font.clone(), c.text)
                .size()
                .x
                + 22.0
        })
        .collect();
    let avail = ui.available_width().max(80.0);
    // suddivisione greedy in righe
    let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
    let mut used = 6.0;
    for (i, w) in widths.iter().enumerate() {
        if used + w > avail && !rows.last().is_some_and(Vec::is_empty) {
            rows.push(Vec::new());
            used = 6.0;
        }
        used += w;
        if let Some(r) = rows.last_mut() {
            r.push(i);
        }
    }
    for (ri, row) in rows.iter().enumerate() {
        let total: f32 = row.iter().map(|&i| widths[i]).sum::<f32>() + 6.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(total.min(avail), 28.0), Sense::hover());
        if ri + 1 < rows.len() {
            ui.add_space(4.0);
        }
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), c.surface_hover);
        let mut x = rect.left() + 3.0;
        for &i in row {
            let (value, label) = options[i];
            let w = widths[i];
            let r = egui::Rect::from_min_size(pos2(x, rect.top() + 3.0), Vec2::new(w, 22.0));
            let resp = ui.interact(r, ui.make_persistent_id((id, value)), Sense::click());
            let sel = value == current;
            crate::a11y::choice(&resp, label, sel);
            let t = ui.ctx().animate_bool_with_time(resp.id, sel, FADE);
            let hv =
                ui.ctx()
                    .animate_bool_with_time(resp.id.with("h"), resp.hovered() && !sel, 0.12);
            if t > 0.0 {
                ui.painter()
                    .rect_filled(r, CornerRadius::same(6), c.surface.gamma_multiply(t));
                ui.painter().rect_stroke(
                    r,
                    CornerRadius::same(6),
                    Stroke::new(1.0, c.border.gamma_multiply(t)),
                    StrokeKind::Inside,
                );
            } else if hv > 0.0 {
                ui.painter().rect_filled(
                    r,
                    CornerRadius::same(6),
                    c.border.gamma_multiply(0.5 * hv),
                );
            }
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                label,
                font.clone(),
                lerp(c.text_dim, c.text, t),
            );
            if resp.clicked() && !sel {
                chosen = Some(value.to_string());
            }
            x += w;
        }
    }
    chosen
}

fn button_inner(ui: &mut Ui, c: &Colors, text: &str, primary: bool, min_w: f32) -> Response {
    let font = FontId::proportional(13.0);
    let g = ui
        .painter()
        .layout_no_wrap(text.to_string(), font.clone(), c.text);
    let w = (g.size().x + 26.0).max(min_w);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
    let hv = ui
        .ctx()
        .animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let (fill, stroke, fg) = if primary {
        (
            lerp(c.accent, c.accent.gamma_multiply(0.85), hv),
            Stroke::NONE,
            if theme::contrast(Color32::WHITE, c.accent) >= 2.5 {
                Color32::WHITE
            } else {
                Color32::BLACK
            },
        )
    } else {
        (
            lerp(c.surface, c.surface_hover, hv),
            Stroke::new(1.0, lerp(c.border, c.text_dim, hv * 0.6)),
            c.text,
        )
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), fill);
    if stroke != Stroke::NONE {
        p.rect_stroke(rect, CornerRadius::same(8), stroke, StrokeKind::Inside);
    }
    p.text(rect.center(), Align2::CENTER_CENTER, text, font, fg);
    crate::a11y::button(&resp, text);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn primary_button(ui: &mut Ui, c: &Colors, text: &str) -> Response {
    button_inner(ui, c, text, true, 0.0)
}

pub fn secondary_button(ui: &mut Ui, c: &Colors, text: &str) -> Response {
    button_inner(ui, c, text, false, 0.0)
}

/// Campo di testo spazioso con bordo che si evidenzia in focus.
pub fn text_field(
    ui: &mut Ui,
    c: &Colors,
    text: &mut String,
    hint: &str,
    width: f32,
    mono: bool,
) -> Response {
    // Il monospace e' Consolas (vedi winstyle::install_fonts).
    let font = if mono {
        FontId::monospace(13.0)
    } else {
        FontId::proportional(13.0)
    };
    field_inner(ui, c, text, hint, width, font, false)
}

/// Campo password (testo mascherato), stesso stile di `text_field`.
pub fn password_field(
    ui: &mut Ui,
    c: &Colors,
    text: &mut String,
    hint: &str,
    width: f32,
) -> Response {
    field_inner(ui, c, text, hint, width, FontId::proportional(13.0), true)
}

fn field_inner(
    ui: &mut Ui,
    c: &Colors,
    text: &mut String,
    hint: &str,
    width: f32,
    font: FontId,
    password: bool,
) -> Response {
    let id = ui.next_auto_id();
    let focused = ui.memory(|m| m.has_focus(id.with("te")));
    let frame = egui::Frame::new()
        .fill(c.tab_inactive)
        .stroke(Stroke::new(
            if focused { 1.5 } else { 1.0 },
            if focused { c.accent } else { c.border },
        ))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 5));
    frame
        .show(ui, |ui| {
            ui.add_sized(
                Vec2::new((width - 22.0).max(24.0), 20.0),
                TextEdit::singleline(text)
                    .password(password)
                    .id(id.with("te"))
                    .frame(egui::Frame::NONE)
                    .align(egui::Align2::LEFT_CENTER)
                    .hint_text(hint)
                    .font(font),
            )
        })
        .inner
}

/// Campo di ricerca a pillola con lente.
pub fn search_pill(ui: &mut Ui, c: &Colors, text: &mut String, hint: &str, width: f32) -> Response {
    let id = ui.next_auto_id();
    let focused = ui.memory(|m| m.has_focus(id.with("sp")));
    let frame = egui::Frame::new()
        .fill(c.tab_inactive)
        .stroke(Stroke::new(
            if focused { 1.5 } else { 1.0 },
            if focused { c.accent } else { c.border },
        ))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(egui::Margin::symmetric(12, 5));
    frame
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                glyphs::draw(ui.painter(), r, c.text_dim, Glyph::Search);
                ui.add(
                    TextEdit::singleline(text)
                        .id(id.with("sp"))
                        .frame(egui::Frame::NONE)
                        .hint_text(hint)
                        .desired_width(width - 52.0),
                )
            })
            .inner
        })
        .inner
}

/// Chip con "×"; restituisce true al clic sulla x.
pub fn chip(ui: &mut Ui, c: &Colors, text: &str) -> bool {
    let font = FontId::proportional(12.0);
    let g = ui
        .painter()
        .layout_no_wrap(text.to_string(), font.clone(), c.text);
    let w = g.size().x + 34.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(12), c.surface_hover);
    ui.painter().text(
        pos2(rect.left() + 11.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        font,
        c.text,
    );
    let x = egui::Rect::from_center_size(
        pos2(rect.right() - 12.0, rect.center().y),
        Vec2::splat(18.0),
    );
    let resp = ui.interact(x, ui.make_persistent_id(("chip", text)), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(x, CornerRadius::same(9), c.border);
    }
    crate::icons::close_x(ui.painter(), x, c.text_dim, 3.5);
    crate::a11y::button(&resp, &format!("Rimuovi {text}"));
    resp.clicked()
}

/// Badge colorato di stato.
/// Un nome di file che sta in `max_w`: ripulito dai caratteri ingannevoli e accorciato al
/// centro, cosi' l'estensione vera resta visibile.
pub fn fit_file_name(p: &egui::Painter, name: &str, font: &FontId, max_w: f32) -> String {
    let name = crate::safe_text::elide_middle(&crate::safe_text::clean(name), 200);
    let width = |s: &str| {
        p.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE)
            .size()
            .x
    };
    let mut n = name.chars().count();
    let mut shown = name.clone();
    let mut w = width(&shown);
    while w > max_w && n > 8 {
        n = ((n as f32 * max_w / w) as usize).clamp(8, n - 1);
        shown = crate::safe_text::elide_middle(&name, n);
        w = width(&shown);
    }
    shown
}

pub fn badge(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    let font = FontId::proportional(11.5);
    let g = ui
        .painter()
        .layout_no_wrap(text.to_string(), font.clone(), fg);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(g.size().x + 16.0, 20.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, text, font, fg);
}

/// Swatch 28 x 22 px SEMPRE bordato (1 px `border`); il clic apre il selettore colore.
/// Restituisce true se il colore e' cambiato.
pub fn swatch(
    ui: &mut Ui,
    c: &Colors,
    id: impl std::hash::Hash + std::fmt::Debug,
    color: &mut Color32,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(28.0, 22.0), Sense::click());
    crate::a11y::button(
        &resp,
        &format!(
            "Colore {} #{:02X}{:02X}{:02X}",
            format!("{id:?}").trim_matches('"'),
            color.r(),
            color.g(),
            color.b()
        ),
    );
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(5), *color);
    p.rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0, if resp.hovered() { c.text_dim } else { c.border }),
        StrokeKind::Inside,
    );
    let pop_id = ui.make_persistent_id(("swatch_pop", id));
    // un solo selettore aperto alla volta, tracciato esplicitamente
    let key = egui::Id::NULL.with("swatch_open");
    let ctx = ui.ctx().clone();
    let mut open = ctx.data(|d| d.get_temp::<egui::Id>(key)) == Some(pop_id);
    if resp.clicked() {
        open = !open;
    }
    if !ui.is_rect_visible(rect) {
        open = false; // swatch scorso fuori vista: nessun selettore orfano
    }
    let was_open = open;
    let mut changed = false;
    egui::Popup::from_response(&resp)
        .id(pop_id)
        .open_bool(&mut open)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            changed = egui::color_picker::color_picker_color32(
                ui,
                color,
                egui::color_picker::Alpha::Opaque,
            );
        });
    if open {
        ctx.data_mut(|d| d.insert_temp(key, pop_id));
    } else if was_open || ctx.data(|d| d.get_temp::<egui::Id>(key)) == Some(pop_id) {
        ctx.data_mut(|d| d.remove::<egui::Id>(key));
    }
    changed
}

/// Etichetta di sezione piccola e maiuscola.
pub fn section_label(ui: &mut Ui, c: &Colors, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).size(11.5).strong().color(c.text_dim));
    ui.add_space(2.0);
}

/// Slider con valore, stile coerente.
pub fn slider_u32(
    ui: &mut Ui,
    value: &mut u32,
    range: std::ops::RangeInclusive<u32>,
    suffix: &str,
) -> bool {
    ui.spacing_mut().slider_width = 170.0;
    ui.add(egui::Slider::new(value, range).suffix(suffix))
        .changed()
}
