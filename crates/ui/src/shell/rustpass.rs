//! Riquadro delle password di RustPass, ancorato alla chiave o al pulsante delle estensioni. Ha lo stile "Blu
//! celeste" di RustPass, chiaro o scuro come Chrust, e solo cio' che serve per inserire una voce.

use super::popups::{Pop, ellipsize};
use super::{Shell, ShellOutput};
use crate::actions::Action;
use crate::glyphs::{self, Glyph};
use crate::rustpass::{Card, CardKind, Login, Panel, Status};
use egui::{
    Align2, Color32, CornerRadius, FontId, Key, Rect, Sense, Stroke, StrokeKind, TextEdit, Ui,
    Vec2, pos2,
};

const WIDTH: f32 = 316.0;
const PAD: f32 = 10.0;
const ROW: f32 = 46.0;
/// Righe visibili prima di scorrere.
const ROWS: f32 = 5.0;
/// Riquadro accanto al campo: titolo dell'elenco e avviso su una riga.
const HEAD: f32 = 32.0;
const LINE: f32 = 44.0;

struct Look {
    accent: Color32,
    /// Fondo della schermata chiusa.
    panel: Color32,
    /// Fondo dell'elenco.
    side: Color32,
    field: Color32,
    ring: Color32,
    text: Color32,
    dim: Color32,
    link: Color32,
    line: Color32,
    edge: Color32,
    warn: (Color32, Color32),
    dark: bool,
}

impl Look {
    fn new(dark: bool) -> Self {
        let rgb = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
        if dark {
            Self {
                accent: rgb(0x1072dc),
                panel: rgb(0x122033),
                side: rgb(0x0c1826),
                field: rgb(0x0c1826),
                ring: rgb(0x7cbcff),
                text: rgb(0xeaf3fc),
                dim: rgb(0x9db4cb),
                link: rgb(0x7cbcff),
                line: rgb(0x26405c),
                edge: rgb(0x26405c),
                warn: (rgb(0x3a2d10), rgb(0xf3cd7a)),
                dark,
            }
        } else {
            Self {
                accent: rgb(0x1072dc),
                panel: rgb(0xffffff),
                side: rgb(0xe1f0ff),
                field: rgb(0xffffff),
                ring: rgb(0x0a5fbe),
                text: rgb(0x0b1f36),
                dim: rgb(0x47607a),
                link: rgb(0x0a5fbe),
                line: rgb(0xbad8f5),
                edge: rgb(0x8db8e2),
                warn: (rgb(0xfff0cc), rgb(0x6b4500)),
                dark,
            }
        }
    }
}

fn cmd(name: &str, arg: &str) -> Action {
    Action::Cmd {
        name: name.into(),
        arg: arg.into(),
    }
}

/// Scegliere una voce: di questo sito si inserisce, di un altro si apre il suo.
fn choose(item: &Login, safe: bool) -> Option<Action> {
    match (item.here, safe, item.host.is_empty()) {
        (true, true, _) => Some(cmd("rustpass_fill", &item.id)),
        (false, _, false) => Some(cmd("rustpass_site", &item.host)),
        _ => None,
    }
}

impl Shell {
    pub fn rustpass_open(&self) -> bool {
        self.pop == Pop::RustPass
    }

    /// Apre il riquadro sotto il pulsante gia' scelto come ancora: la chiave o le estensioni.
    pub fn open_rustpass(&mut self, out: &mut Vec<Action>) {
        self.pop = Pop::RustPass;
        self.rustpass = Panel {
            fresh: true,
            ..Panel::default()
        };
        out.push(cmd("rustpass_open", ""));
    }

    pub(super) fn rustpass_popover(
        &mut self,
        ui: &mut Ui,
        dark: bool,
        out: &mut ShellOutput,
    ) -> Rect {
        let pos = self.pop_pos(ui, WIDTH, true);
        let l = Look::new(dark);
        let panel = &mut self.rustpass;
        let mut act = None;
        let mut rect = Rect::NOTHING;
        egui::Area::new(ui.scope_id().with("rustpass_pop"))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .fixed_pos(pos)
            .show(ui.ctx(), |ui| {
                let ready = panel.status == Status::Ready;
                let shown = egui::Frame::new()
                    .fill(if ready { l.side } else { l.panel })
                    .stroke(Stroke::new(1.0, l.edge))
                    .corner_radius(CornerRadius::same(12))
                    .shadow(egui::Shadow {
                        offset: [0, 6],
                        blur: 20,
                        spread: 0,
                        color: Color32::from_black_alpha(if l.dark { 130 } else { 50 }),
                    })
                    .show(ui, |ui| {
                        ui.set_width(WIDTH);
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        if ready {
                            list(ui, &l, panel, &mut act);
                        } else {
                            closed(ui, &l, panel.status, &mut act);
                        }
                    });
                rect = shown.response.rect;
            });
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.close_popovers();
        }
        out.actions.extend(act);
        rect
    }

    /// Accanto al campo di accesso: quale voce usare, o perche' RustPass non risponde. Non prende
    /// la tastiera e non copre il resto della pagina.
    pub(super) fn rustpass_card_ui(
        &mut self,
        ctx: &egui::Context,
        dark: bool,
        out: &mut ShellOutput,
    ) {
        let Some(card) = &self.rustpass_card else {
            return;
        };
        let l = Look::new(dark);
        let height = match &card.kind {
            CardKind::Choose(items) => HEAD + ROW * (items.len() as f32).min(ROWS) + 6.0,
            CardKind::Status(_) => LINE,
        };
        let screen = ctx.content_rect().shrink(6.0);
        let below = card.at.bottom() + 6.0;
        let y = if below + height > screen.bottom() {
            card.at.top() - 6.0 - height
        } else {
            below
        };
        let x = card.at.left().min(screen.right() - WIDTH);
        let mut act = None;
        egui::Area::new(egui::Id::unique("rustpass_card"))
            .order(egui::Order::Middle)
            .fade_in(false)
            .fixed_pos(pos2(x.max(screen.left()), y.max(screen.top())))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(l.side)
                    .stroke(Stroke::new(1.0, l.edge))
                    .corner_radius(CornerRadius::same(10))
                    .show(ui, |ui| {
                        ui.set_width(WIDTH);
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        match &card.kind {
                            CardKind::Choose(items) => pick(ui, &l, card, items, &mut act),
                            CardKind::Status(s) => line(ui, &l, *s, &mut act),
                        }
                    });
            });
        out.actions.extend(act);
    }
}

/// Croce in fondo alla riga `r`.
fn close(ui: &mut Ui, l: &Look, r: Rect, act: &mut Option<Action>) {
    let x = Rect::from_center_size(pos2(r.right() - 20.0, r.center().y), Vec2::splat(24.0));
    let resp = ui.interact(x, ui.scope_id().with("rustpass_x"), Sense::click());
    crate::a11y::button(&resp, "Chiudi");
    let color = if resp.hovered() { l.text } else { l.dim };
    let icon = Rect::from_center_size(x.center(), Vec2::splat(12.0));
    glyphs::draw(ui.painter(), icon, color, Glyph::Close);
    if resp.clicked() {
        *act = Some(cmd("rustpass_card_x", ""));
    }
}

fn pick(ui: &mut Ui, l: &Look, card: &Card, items: &[Login], act: &mut Option<Action>) {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(WIDTH, HEAD), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, "Quale accesso usare?"));
    let font = FontId::proportional(12.0);
    let p = ui.painter();
    let text = ellipsize(
        p,
        &format!("Quale accesso per {}?", card.site),
        &font,
        WIDTH - 60.0,
    );
    let at = pos2(r.left() + 20.0, r.center().y);
    p.text(at, Align2::LEFT_CENTER, text, font, l.dim);
    close(ui, l, r, act);
    egui::ScrollArea::vertical()
        .max_height(ROW * ROWS)
        .show(ui, |ui| {
            for item in items {
                let next = Rect::from_min_size(ui.cursor().min, Vec2::new(WIDTH, ROW));
                let over = ui.rect_contains_pointer(next);
                if row(ui, l, item, true, over).clicked() {
                    *act = Some(cmd("rustpass_pick", &item.id));
                }
            }
        });
    ui.add_space(6.0);
}

fn line(ui: &mut Ui, l: &Look, status: Status, act: &mut Option<Action>) {
    let (text, button) = match status {
        Status::Locked => ("RustPass è bloccato", Some("Sblocca")),
        Status::Consent => ("Chrust non è autorizzato", Some("Autorizza")),
        _ => ("RustPass è chiuso: avvialo", None),
    };
    let (r, resp) = ui.allocate_exact_size(Vec2::new(WIDTH, LINE), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    let p = ui.painter();
    let icon = Rect::from_center_size(pos2(r.left() + 22.0, r.center().y), Vec2::splat(15.0));
    glyphs::draw(p, icon, l.link, Glyph::Key);
    let at = pos2(r.left() + 38.0, r.center().y);
    let font = FontId::proportional(13.0);
    p.text(at, Align2::LEFT_CENTER, text, font.clone(), l.text);
    close(ui, l, r, act);
    let Some(button) = button else {
        return;
    };
    let g = ui
        .painter()
        .layout_no_wrap(button.to_string(), font, Color32::WHITE);
    let size = Vec2::new(g.size().x + 22.0, 28.0);
    let b = Rect::from_min_size(
        pos2(r.right() - 38.0 - size.x, r.center().y - size.y / 2.0),
        size,
    );
    let resp = ui.interact(b, ui.scope_id().with("rustpass_vai"), Sense::click());
    crate::a11y::button(&resp, button);
    let fill = if resp.hovered() {
        l.accent.gamma_multiply(0.88)
    } else {
        l.accent
    };
    let p = ui.painter();
    p.rect_filled(b, CornerRadius::same(8), fill);
    p.galley(b.center() - g.size() / 2.0, g, Color32::WHITE);
    if resp.clicked() {
        *act = Some(cmd("rustpass_card_app", ""));
    }
}

/// Voci pronte: cerca, scegli, fatto.
fn list(ui: &mut Ui, l: &Look, panel: &mut Panel, act: &mut Option<Action>) {
    ui.add_space(PAD);
    search(ui, l, panel, act);
    ui.add_space(8.0);

    let searching = !panel.query.trim().is_empty();
    if !searching && !panel.site.is_empty() && !panel.items.is_empty() {
        let (r, _) = ui.allocate_exact_size(Vec2::new(WIDTH, 20.0), Sense::hover());
        let font = FontId::proportional(11.5);
        let p = ui.painter();
        let site = ellipsize(p, &panel.site, &font, WIDTH - 40.0);
        let at = pos2(r.left() + 20.0, r.center().y);
        p.text(at, Align2::LEFT_CENTER, site, font, l.dim);
    }
    if panel.items.is_empty() {
        let (title, hint) = if panel.total == 0 {
            ("Il vault è vuoto", "Aggiungi la prima voce in RustPass.")
        } else if searching {
            ("Nessuna voce trovata", "Prova con meno lettere.")
        } else if panel.site.is_empty() {
            (
                "Nessun sito aperto",
                "Cerca una voce per aprire il suo sito.",
            )
        } else {
            (
                "Nessuna password per questo sito",
                "Cercala tra le altre, oppure aggiungila in RustPass.",
            )
        };
        ui.add_space(6.0);
        paragraph(ui, title, 14.0, l.text);
        ui.add_space(3.0);
        paragraph(ui, hint, 12.0, l.dim);
        ui.add_space(8.0);
    }

    let n = panel.items.len();
    ui.input(|i| {
        if i.key_pressed(Key::ArrowDown) {
            panel.sel += 1;
        }
        if i.key_pressed(Key::ArrowUp) {
            panel.sel = panel.sel.saturating_sub(1);
        }
    });
    panel.sel = panel.sel.min(n.saturating_sub(1));
    egui::ScrollArea::vertical()
        .max_height(ROW * ROWS)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (i, item) in panel.items.iter().enumerate() {
                let resp = row(ui, l, item, panel.safe, i == panel.sel);
                // il puntatore fermo non deve togliere la scelta fatta con le frecce
                if resp.hovered() && ui.input(|i| i.pointer.is_moving()) {
                    panel.sel = i;
                }
                if resp.clicked() {
                    *act = choose(item, panel.safe);
                }
            }
        });

    if !panel.items.is_empty() && !panel.safe && !panel.site.is_empty() {
        notice(
            ui,
            l,
            "Connessione non protetta: qui le password non si inseriscono.",
        );
    }
    if !panel.note.is_empty() {
        notice(ui, l, &panel.note);
    }
    footer(ui, l, act);
}

fn search(ui: &mut Ui, l: &Look, panel: &mut Panel, act: &mut Option<Action>) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(WIDTH, 36.0), Sense::hover());
    let r = r.shrink2(Vec2::new(PAD, 0.0));
    let p = ui.painter();
    p.rect(
        r,
        CornerRadius::same(8),
        l.field,
        Stroke::new(1.5, l.ring),
        StrokeKind::Inside,
    );
    let icon = Rect::from_center_size(pos2(r.left() + 18.0, r.center().y), Vec2::splat(16.0));
    glyphs::draw(p, icon, l.dim, Glyph::Search);
    let hint = egui::RichText::new("Cerca").color(l.dim);
    let resp = ui.put(
        Rect::from_min_max(
            pos2(r.left() + 34.0, r.top() + 2.0),
            r.max - Vec2::new(8.0, 2.0),
        ),
        TextEdit::singleline(&mut panel.query)
            .id(egui::Id::unique("rustpass_cerca"))
            .frame(egui::Frame::NONE)
            .align(Align2::LEFT_CENTER)
            .hint_text(hint)
            .text_color(l.text)
            .font(FontId::proportional(13.5)),
    );
    if std::mem::take(&mut panel.fresh) {
        resp.request_focus();
    }
    if resp.changed() {
        panel.sel = 0;
        *act = Some(cmd("rustpass_search", ""));
    } else if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        *act = panel
            .items
            .get(panel.sel)
            .and_then(|i| choose(i, panel.safe));
        panel.fresh = true;
    }
}

fn row(ui: &mut Ui, l: &Look, item: &Login, safe: bool, selected: bool) -> egui::Response {
    let enabled = choose(item, safe).is_some();
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (full, resp) = ui.allocate_exact_size(Vec2::new(WIDTH, ROW), sense);
    let verb = if item.here { "Inserisci" } else { "Apri sito" };
    let label = format!("{verb}: {}, {}", item.title, item.user);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label));
    if selected && resp.has_focus() {
        resp.surrender_focus();
    }
    let r = full.shrink2(Vec2::new(8.0, 1.0));
    let p = ui.painter();
    let on = selected && enabled;
    if on {
        p.rect_filled(r, CornerRadius::same(8), l.accent);
    }
    let (main, sub) = if on {
        (Color32::WHITE, Color32::WHITE)
    } else if enabled {
        (l.text, l.dim)
    } else {
        (l.dim, l.dim)
    };
    let mut right = r.right() - 12.0;
    if on || (enabled && !item.here) {
        let at = pos2(right, r.center().y);
        let font = FontId::proportional(12.0);
        let color = if on { Color32::WHITE } else { l.link };
        right = p.text(at, Align2::RIGHT_CENTER, verb, font, color).left() - 8.0;
    }
    let left = r.left() + 12.0;
    let line = |y: f32, text: &str, size: f32, color| {
        let font = FontId::proportional(size);
        let text = ellipsize(p, text, &font, right - left);
        let at = pos2(left, r.center().y + y);
        p.text(at, Align2::LEFT_CENTER, text, font, color);
    };
    line(-9.0, &item.title, 14.0, main);
    let second = match (item.here, item.user.is_empty(), item.host.is_empty()) {
        (true, false, _) => item.user.clone(),
        (true, true, _) => "senza utente".into(),
        (false, _, true) => "senza sito".into(),
        (false, true, false) => item.host.clone(),
        (false, false, false) => format!("{} · {}", item.user, item.host),
    };
    line(9.0, &second, 12.0, sub);
    resp
}

fn footer(ui: &mut Ui, l: &Look, act: &mut Option<Action>) {
    ui.add_space(8.0);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(WIDTH, 38.0), Sense::click());
    crate::a11y::button(&resp, "Apri RustPass");
    let p = ui.painter();
    p.hline(r.x_range(), r.top(), Stroke::new(1.0, l.line));
    let icon = Rect::from_center_size(pos2(r.left() + 26.0, r.center().y), Vec2::splat(15.0));
    glyphs::draw(p, icon, l.link, Glyph::Key);
    let at = p.text(
        pos2(r.left() + 42.0, r.center().y),
        Align2::LEFT_CENTER,
        "Apri RustPass",
        FontId::proportional(13.0),
        l.link,
    );
    if resp.hovered() {
        p.hline(at.x_range(), at.bottom(), Stroke::new(1.0, l.link));
    }
    if resp.clicked() {
        *act = Some(cmd("rustpass_app", ""));
    }
}

/// Testo su piu' righe, con i margini dell'elenco.
fn paragraph(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    let font = FontId::proportional(size);
    let g = ui
        .painter()
        .layout(text.to_string(), font, color, WIDTH - 40.0);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(WIDTH, g.size().y), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    ui.painter().galley(r.min + Vec2::new(20.0, 0.0), g, color);
}

fn notice(ui: &mut Ui, l: &Look, text: &str) {
    ui.add_space(6.0);
    let g = ui.painter().layout(
        text.to_string(),
        FontId::proportional(12.0),
        l.warn.1,
        WIDTH - 44.0,
    );
    let size = Vec2::new(WIDTH, g.size().y + 14.0);
    let (r, resp) = ui.allocate_exact_size(size, Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    let r = r.shrink2(Vec2::new(PAD, 0.0));
    ui.painter().rect_filled(r, CornerRadius::same(8), l.warn.0);
    ui.painter()
        .galley(r.min + Vec2::new(12.0, 7.0), g, l.warn.1);
}

/// Schermata con la serratura: manca qualcosa prima di vedere le voci.
fn closed(ui: &mut Ui, l: &Look, status: Status, act: &mut Option<Action>) {
    const SIDE: f32 = 92.0;
    let (title, message, button) = match status {
        Status::Loading | Status::Ready => ("Un momento", "Chiedo a RustPass...", None),
        Status::NotRunning => (
            "RustPass è chiuso",
            "Avvialo: questo riquadro si aggiorna da solo.",
            None,
        ),
        Status::Locked => (
            "Il vault è chiuso",
            "La master password si scrive solo in RustPass.",
            Some("Sblocca"),
        ),
        Status::Consent => (
            "Autorizza Chrust",
            "Conferma in RustPass. Basta una volta, finché resta aperto.",
            Some("Autorizza"),
        ),
        Status::Outdated => (
            "RustPass va aggiornato",
            "Questa versione non sa dare le password a Chrust. Chiudila e avvia quella nuova.",
            None,
        ),
        Status::Failed => (
            "RustPass non risponde",
            "Riprova. Se continua, chiudilo e riaprilo.",
            Some("Riprova"),
        ),
    };
    let wrap = WIDTH - SIDE - 32.0;
    let layout = |text: &str, size: f32, color| {
        ui.painter()
            .layout(text.to_string(), FontId::proportional(size), color, wrap)
    };
    let (head, body) = (layout(title, 16.5, l.text), layout(message, 12.5, l.dim));
    let button_h = if button.is_some() { 44.0 } else { 0.0 };
    let content = head.size().y + 5.0 + body.size().y + button_h;
    let height = (content + 32.0).max(116.0);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(WIDTH, height), Sense::hover());
    let spoken = format!("{title}. {message}");
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &spoken));

    let p = ui.painter();
    let blue = Rect::from_min_size(r.min, Vec2::new(SIDE, height));
    let left = CornerRadius {
        nw: 11,
        sw: 11,
        ne: 0,
        se: 0,
    };
    p.rect_filled(blue, left, l.accent);
    let c = blue.center();
    p.circle_filled(c - Vec2::new(0.0, 12.0), 14.0, Color32::WHITE);
    p.add(egui::Shape::convex_polygon(
        vec![
            c + Vec2::new(-6.0, -4.0),
            c + Vec2::new(6.0, -4.0),
            c + Vec2::new(11.0, 25.0),
            c + Vec2::new(-11.0, 25.0),
        ],
        Color32::WHITE,
        Stroke::NONE,
    ));

    let x = r.left() + SIDE + 16.0;
    let mut y = r.center().y - content / 2.0;
    let step = head.size().y + 5.0;
    p.galley(pos2(x, y), head, l.text);
    y += step;
    let step = body.size().y + 12.0;
    p.galley(pos2(x, y), body, l.dim);
    y += step;

    let Some(button) = button else {
        return;
    };
    let font = FontId::proportional(13.0);
    let g = p.layout_no_wrap(button.to_string(), font, Color32::WHITE);
    let b = Rect::from_min_size(pos2(x, y), Vec2::new(g.size().x + 28.0, 32.0));
    let resp = ui.interact(b, ui.scope_id().with("rustpass_vai"), Sense::click());
    crate::a11y::button(&resp, button);
    let fill = if resp.hovered() {
        l.accent.gamma_multiply(0.88)
    } else {
        l.accent
    };
    let p = ui.painter();
    p.rect_filled(b, CornerRadius::same(8), fill);
    p.galley(b.center() - g.size() / 2.0, g, Color32::WHITE);
    if resp.clicked() {
        *act = Some(match status {
            Status::Failed => cmd("rustpass_search", ""),
            _ => cmd("rustpass_app", ""),
        });
    }
}
