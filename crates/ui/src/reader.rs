//! Modalita' lettura: il testo di una pagina, disegnato da Chrust, con carattere, larghezza ed
//! evidenziazioni. Il testo e' un unico campo in sola lettura: si seleziona e si copia.

use crate::actions::Action;
use crate::theme::Palette as Colors;
use common::settings::Settings;
use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::{Color32, FontFamily, FontId, Key, Rect, RichText, Stroke, Vec2, pos2};
use std::ops::Range;

/// Nome della famiglia con le grazie, registrata dall'app se Windows ha il carattere.
pub const SERIF: &str = "lettura";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Doc {
    pub uid: String,
    pub title: String,
    pub url: String,
    pub host: String,
    /// Quando e' stata salvata; vuoto = pagina aperta adesso, non salvata.
    pub saved: String,
    /// Paragrafi separati da una riga vuota.
    pub text: String,
    /// Tipo di ogni paragrafo: `1` `2` `3` titoli, `p`, `l` elenco, `q` citazione, `c` codice.
    pub kinds: String,
    /// Evidenziazioni: intervalli di caratteri, ordinati e disgiunti.
    pub marks: Vec<(usize, usize)>,
    /// Esiste la copia completa della pagina.
    pub copy: bool,
}

impl Doc {
    fn is_saved(&self) -> bool {
        !self.saved.is_empty()
    }
}

#[derive(Debug, Default)]
pub struct ReaderState {
    /// Ultima selezione non vuota: resta valida anche quando si preme un pulsante.
    selected: Option<(String, Range<usize>)>,
    /// Porta in vista questa posizione (risultato di una ricerca).
    pub find: Option<String>,
}

/// Aggiunge o toglie un intervallo, mantenendo l'elenco ordinato e disgiunto.
pub fn mark(marks: &[(usize, usize)], range: Range<usize>, on: bool) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let (mut a, mut b) = (range.start, range.end);
    if a >= b {
        return marks.to_vec();
    }
    for &(s, e) in marks {
        if e < a || s > b || (!on && (e == a || s == b)) {
            out.push((s, e));
        } else if on {
            (a, b) = (a.min(s), b.max(e));
        } else {
            if s < a {
                out.push((s, a));
            }
            if e > b {
                out.push((b, e));
            }
        }
    }
    if on {
        out.push((a, b));
    }
    out.sort_unstable();
    out
}

fn font(st: &Settings, size: f32, serif: bool) -> FontId {
    let family = match st.reader_font.as_str() {
        "serif" if serif => FontFamily::Name(SERIF.into()),
        "mono" => FontFamily::Monospace,
        _ => FontFamily::Proportional,
    };
    FontId::new(size, family)
}

/// Aspetto del testo: un formato per paragrafo, interrotto dalle evidenziazioni.
fn job(doc: &Doc, st: &Settings, c: &Colors, serif: bool, width: f32) -> LayoutJob {
    let base = f32::from(st.reader_size.clamp(12, 32));
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let yellow = if c.dark {
        Color32::from_rgb(0x5C, 0x4A, 0x0A)
    } else {
        Color32::from_rgb(0xFF, 0xF0, 0x9C)
    };
    let mut at = 0usize; // posizione in caratteri
    let mut marks = doc.marks.iter().copied().peekable();
    let last = doc.text.split("\n\n").count().saturating_sub(1);
    for (i, p) in doc.text.split("\n\n").enumerate() {
        let kind = doc.kinds.as_bytes().get(i).copied().unwrap_or(b'p');
        let (size, color) = match kind {
            b'1' => (base * 1.6, c.text),
            b'2' => (base * 1.35, c.text),
            b'3' => (base * 1.15, c.text),
            b'q' => (base, c.text_dim),
            _ => (base, c.text),
        };
        let id = if kind == b'c' {
            FontId::monospace(base * 0.9)
        } else {
            font(st, size, serif)
        };
        let fmt = |mark: bool| TextFormat {
            font_id: id.clone(),
            color,
            background: if mark { yellow } else { Color32::TRANSPARENT },
            line_height: Some(
                size * if matches!(kind, b'1'..=b'3') {
                    1.3
                } else {
                    1.6
                },
            ),
            italics: kind == b'q',
            ..Default::default()
        };
        let len = p.chars().count();
        let end = at + len;
        let mut from = at;
        let byte = |n: usize| p.char_indices().nth(n - at).map_or(p.len(), |(b, _)| b);
        while let Some(&(s, e)) = marks.peek() {
            if s >= end {
                break;
            }
            let (s, stop) = (s.max(from), e.min(end));
            if s > from {
                job.append(&p[byte(from)..byte(s)], 0.0, fmt(false));
            }
            if stop > s {
                job.append(&p[byte(s)..byte(stop)], 0.0, fmt(true));
                from = stop;
            }
            if e > end {
                break;
            }
            marks.next();
        }
        if from < end {
            job.append(&p[byte(from)..], 0.0, fmt(false));
        }
        if i < last {
            job.append(
                "\n\n",
                0.0,
                TextFormat {
                    font_id: FontId::proportional(base * 0.5),
                    line_height: Some(base * 0.8),
                    ..Default::default()
                },
            );
        }
        at = end + 2;
    }
    job
}

impl ReaderState {
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        doc: Option<&Doc>,
        st: &Settings,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        ui.painter().rect_filled(rect, 0.0, c.surface);
        let Some(doc) = doc else {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Apro il testo...",
                FontId::proportional(14.0),
                c.text_dim,
            );
            return;
        };
        let bar = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 40.0));
        if doc.url.is_empty() {
            // lettura persa: niente da salvare o riaprire
            self.selected = None;
        }
        self.bar(ui, bar, doc, st, actions);
        ui.painter().line_segment(
            [bar.left_bottom(), bar.right_bottom()],
            Stroke::new(1.0, c.border),
        );
        let body = Rect::from_min_max(pos2(rect.left(), bar.bottom()), rect.max);
        let width = f32::from(st.reader_width.clamp(400, 1400)).min(body.width() - 48.0);
        let left = body.left() + (body.width() - width) / 2.0;
        let serif = ui
            .ctx()
            .fonts(|f| f.families().contains(&FontFamily::Name(SERIF.into())));
        let mut page = ui.new_child(egui::UiBuilder::new().max_rect(body));
        page.set_clip_rect(body.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical()
            .id_salt(("lettura", &doc.uid))
            .auto_shrink([false, false])
            .show(&mut page, |ui| {
                let x = left - ui.max_rect().left();
                ui.horizontal(|ui| {
                    ui.add_space(x);
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        ui.add_space(24.0);
                        let size = f32::from(st.reader_size.clamp(12, 32));
                        ui.label(
                            RichText::new(&doc.title)
                                .font(font(st, size * 1.9, serif))
                                .color(c.text),
                        );
                        let words = doc.text.split_whitespace().count();
                        let mut under =
                            format!("{} · {} min di lettura", doc.host, words / 220 + 1);
                        if doc.is_saved() {
                            under += &format!(" · salvata il {}", doc.saved);
                        }
                        ui.label(RichText::new(under).size(12.5).color(c.text_dim));
                        ui.add_space(18.0);
                        self.text(ui, doc, st, c, serif, width);
                        ui.add_space(60.0);
                    });
                });
            });
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.selected = None;
        }
    }

    fn text(
        &mut self,
        ui: &mut egui::Ui,
        doc: &Doc,
        st: &Settings,
        c: &Colors,
        serif: bool,
        width: f32,
    ) {
        let layout = job(doc, st, c, serif, width);
        let mut layouter = |ui: &egui::Ui, _: &dyn egui::TextBuffer, _: f32| {
            ui.fonts_mut(|f| f.layout_job(layout.clone()))
        };
        let mut text: &str = &doc.text;
        let out = egui::TextEdit::multiline(&mut text)
            .id_salt(("lettura", &doc.uid))
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .desired_width(width)
            .layouter(&mut layouter)
            .show(ui);
        if let Some(r) = out.cursor_range {
            let r = r.as_sorted_char_range();
            if r.start < r.end {
                self.selected = Some((doc.uid.clone(), r.start.0..r.end.0));
            } else if out.response.clicked() {
                self.selected = None;
            }
        }
        if let Some(q) = self.find.take()
            && let Some(at) = find_text(&doc.text, &q)
        {
            let cur = CCursor::new(at);
            let place = out.galley.pos_from_cursor(cur);
            ui.scroll_to_rect(
                place.translate(out.galley_pos.to_vec2()),
                Some(egui::Align::Center),
            );
            let end = CCursor::new(at + q.chars().count());
            let mut state = out.state;
            state
                .cursor
                .set_char_range(Some(CCursorRange::two(cur, end)));
            state.store(ui.ctx(), out.response.id);
        }
    }

    fn bar(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        doc: &Doc,
        st: &Settings,
        actions: &mut Vec<Action>,
    ) {
        let selected = self
            .selected
            .as_ref()
            .filter(|(u, _)| *u == doc.uid)
            .map(|(_, r)| r.clone());
        let set = |key: &str, value: String| Action::SettingsSet {
            key: key.into(),
            value,
        };
        let mut bar = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(14.0, 6.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let ui = &mut bar;
        ui.spacing_mut().item_spacing.x = 6.0;
        let size = st.reader_size;
        if ui
            .button("A-")
            .on_hover_text("Testo piu' piccolo")
            .clicked()
        {
            actions.push(set(
                "reader_size",
                size.saturating_sub(1).max(12).to_string(),
            ));
        }
        if ui.button("A+").on_hover_text("Testo piu' grande").clicked() {
            actions.push(set("reader_size", (size + 1).min(32).to_string()));
        }
        for (id, label) in [
            ("sans", "Lineare"),
            ("serif", "Con grazie"),
            ("mono", "Fisso"),
        ] {
            if ui.selectable_label(st.reader_font == id, label).clicked() {
                actions.push(set("reader_font", id.into()));
            }
        }
        ui.separator();
        for (w, label) in [(560u16, "Stretta"), (720, "Media"), (960, "Larga")] {
            if ui.selectable_label(st.reader_width == w, label).clicked() {
                actions.push(set("reader_width", w.to_string()));
            }
        }
        ui.separator();
        let marked = selected
            .as_ref()
            .is_some_and(|r| doc.marks.iter().any(|(s, e)| *s < r.end && *e > r.start));
        let label = if marked {
            "Togli evidenziazione"
        } else {
            "Evidenzia"
        };
        let hint = if doc.is_saved() {
            "Seleziona del testo, poi premi qui"
        } else {
            "Seleziona del testo: la pagina si salva nell'archivio per conservare l'evidenziazione"
        };
        let b = ui
            .add_enabled(selected.is_some(), egui::Button::new(label))
            .on_hover_text(hint)
            .on_disabled_hover_text(hint);
        if b.clicked()
            && let Some(r) = selected
        {
            let arg = format!("{}\t{}\t{}\t{}", doc.uid, r.start, r.end, !marked);
            actions.push(Action::cmd("archive_mark", arg));
            self.selected = None;
        }
        ui.separator();
        if doc.url.is_empty() {
            return;
        }
        if !doc.is_saved() && ui.button("Salva nell'archivio").clicked() {
            actions.push(Action::cmd("archive_keep", &doc.uid));
        }
        if doc.copy && ui.button("Copia completa").clicked() {
            actions.push(Action::cmd("archive_open", &doc.uid));
        }
        let web = doc.url.starts_with("https://") || doc.url.starts_with("http://");
        if web
            && ui
                .button("Pagina originale")
                .on_hover_text(&doc.url)
                .clicked()
        {
            actions.push(Action::Navigate {
                input: doc.url.clone(),
                new_tab: true,
                split: false,
            });
        }
    }
}

/// Posizione (in caratteri) di `q` nel testo, senza badare alle maiuscole.
fn find_text(text: &str, q: &str) -> Option<usize> {
    let low = |s: &str| -> Vec<char> {
        s.chars()
            .map(|c| c.to_lowercase().next().unwrap_or(c))
            .collect()
    };
    let (t, q) = (low(text), low(q.trim()));
    if q.is_empty() {
        return None;
    }
    t.windows(q.len()).position(|w| w == q)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_merge_split_and_stay_ordered() {
        let m = mark(&[], 10..20, true);
        let m = mark(&m, 30..40, true);
        assert_eq!(m, [(10, 20), (30, 40)]);
        assert_eq!(mark(&m, 15..35, true), [(10, 40)]);
        assert_eq!(mark(&m, 20..30, true), [(10, 40)]);
        assert_eq!(mark(&m, 12..15, false), [(10, 12), (15, 20), (30, 40)]);
        assert_eq!(mark(&m, 5..50, false), []);
        assert_eq!(mark(&m, 7..7, true), m);
        assert_eq!(mark(&m, 0..5, true), [(0, 5), (10, 20), (30, 40)]);
    }

    #[test]
    fn layout_covers_exactly_the_text() {
        let doc = Doc {
            text: "Titolo è\n\nprimo paragrafo\n\n• voce".into(),
            kinds: "1pl".into(),
            // attraversa due paragrafi e tocca lettere accentate
            marks: vec![(7, 15), (27, 30)],
            ..Default::default()
        };
        let c = crate::theme::palette(crate::model::ThemeMode::Light, false);
        let j = job(&doc, &Settings::default(), &c, false, 500.0);
        assert_eq!(j.text, doc.text);
        let marked: String = j
            .sections
            .iter()
            .filter(|s| s.format.background != Color32::TRANSPARENT)
            .map(|s| &j.text[s.byte_range.start.0..s.byte_range.end.0])
            .collect();
        assert_eq!(marked, "èprimo• v");
        assert_eq!(find_text(&doc.text, "PRIMO"), Some(10));
        assert_eq!(find_text(&doc.text, "  "), None);
    }
}
