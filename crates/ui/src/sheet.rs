//! Pagine native descritte dall'app come elenco di schede (`Sheet`) e disegnate qui.
//!
//! L'app fornisce i dati e riceve comandi (`Action`); lo stato dei campi resta in `SheetState`.
//! Tutte le pagine degli strumenti hanno cosi' lo stesso aspetto e gli stessi controlli.

use crate::actions::Action;
use crate::model::Tool;
use crate::theme::Palette as Colors;
use crate::widgets;
use egui::{Color32, Key, Rect, RichText, Sense, TextureHandle, Vec2, pos2};
use std::collections::HashMap;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sheet {
    pub intro: String,
    pub cards: Vec<Card>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Card {
    pub title: String,
    pub text: String,
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Plain,
    Dim,
    Good,
    Warn,
    Bad,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Text(String),
    Note(String),
    Separator,
    Row(Row),
    /// Interruttore: manda `Cmd { name: cmd, arg: "true" | "false" }`.
    Toggle {
        cmd: String,
        label: String,
        hint: String,
        on: bool,
    },
    Field(Field),
    Choice {
        id: String,
        label: String,
        options: Vec<(String, String)>,
        value: String,
    },
    /// Casella di spunta di un modulo (valore "true" o "false").
    Check {
        id: String,
        label: String,
        on: bool,
    },
    Buttons(Vec<Button>),
    /// Cursore da 0 a 100: a ogni spostamento manda `Cmd { name: cmd, arg: "arg\tvalore" }`.
    Slider {
        cmd: String,
        arg: String,
        label: String,
        value: u8,
    },
    /// Parti visibili solo se il campo `id` della pagina ha uno di questi valori.
    If {
        id: String,
        is: Vec<String>,
        parts: Vec<Part>,
    },
    /// Immagine registrata dall'app in `Shell::sheet_images`.
    Image {
        key: String,
        height: f32,
    },
    Lines(Vec<(Tone, String)>),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Field {
    pub id: String,
    pub label: String,
    pub hint: String,
    pub value: String,
    /// Piu' di una riga: campo a righe multiple.
    pub lines: usize,
    pub secret: bool,
    /// Comando inviato a ogni modifica (ricerche dal vivo): l'argomento e' il testo.
    pub live: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    pub label: String,
    pub hint: String,
    pub color: Option<[u8; 3]>,
    pub badge: Option<(Tone, String)>,
    /// Clic sul testo.
    pub open: Option<Action>,
    pub buttons: Vec<Button>,
    /// Immagine piccola a sinistra (chiave di `Shell::sheet_images`).
    pub image: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Button {
    pub label: String,
    pub action: Action,
    pub primary: bool,
    /// Il comando riceve un oggetto JSON con i campi della pagina e `arg` (l'argomento originale).
    pub form: bool,
    /// Domanda da confermare prima di agire.
    pub confirm: Option<String>,
}

impl Button {
    pub fn cmd(label: &str, name: &str, arg: impl Into<String>) -> Self {
        Self::act(label, Action::cmd(name, arg))
    }

    pub fn act(label: &str, action: Action) -> Self {
        Self {
            label: label.into(),
            action,
            primary: false,
            form: false,
            confirm: None,
        }
    }

    pub fn primary(mut self) -> Self {
        self.primary = true;
        self
    }

    pub fn form(mut self) -> Self {
        self.form = true;
        self
    }

    pub fn confirm(mut self, question: &str) -> Self {
        self.confirm = Some(question.into());
        self
    }
}

impl Card {
    pub fn new(title: &str, text: &str) -> Self {
        Self {
            title: title.into(),
            text: text.into(),
            parts: Vec::new(),
        }
    }

    pub fn with(mut self, part: Part) -> Self {
        self.parts.push(part);
        self
    }

    pub fn row(self, row: Row) -> Self {
        self.with(Part::Row(row))
    }

    pub fn field(self, id: &str, label: &str, hint: &str, value: &str) -> Self {
        self.with(Part::Field(Field {
            id: id.into(),
            label: label.into(),
            hint: hint.into(),
            value: value.into(),
            ..Default::default()
        }))
    }

    /// Raccoglie le parti di `card` e le mostra solo se il campo `id` vale uno di `is`.
    pub fn only_if(self, id: &str, is: &[&str], card: Card) -> Self {
        self.with(Part::If {
            id: id.into(),
            is: is.iter().map(|s| (*s).to_string()).collect(),
            parts: card.parts,
        })
    }

    pub fn toggle(self, cmd: &str, label: &str, hint: &str, on: bool) -> Self {
        self.with(Part::Toggle {
            cmd: cmd.into(),
            label: label.into(),
            hint: hint.into(),
            on,
        })
    }

    pub fn buttons(self, list: Vec<Button>) -> Self {
        self.with(Part::Buttons(list))
    }
}

impl Row {
    pub fn new(label: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            hint: hint.into(),
            ..Default::default()
        }
    }

    pub fn badge(mut self, tone: Tone, text: &str) -> Self {
        self.badge = Some((tone, text.into()));
        self
    }

    pub fn button(mut self, b: Button) -> Self {
        self.buttons.push(b);
        self
    }

    pub fn open(mut self, action: Action) -> Self {
        self.open = Some(action);
        self
    }
}

type FieldKey = (Tool, String);

#[derive(Default)]
pub struct SheetState {
    values: HashMap<FieldKey, String>,
    /// Ultimo valore ricevuto dall'app: se cambia, sostituisce quello nel campo.
    given: HashMap<FieldKey, String>,
    /// Campi password: si svuotano appena il modulo parte.
    secrets: std::collections::HashSet<FieldKey>,
    confirm: Option<(Tool, String)>,
}

fn tone_color(t: Tone, c: &Colors) -> Color32 {
    match t {
        Tone::Plain => c.text,
        Tone::Dim => c.text_dim,
        Tone::Good => c.ok(),
        Tone::Warn => c.warning(),
        Tone::Bad => c.danger(),
    }
}

impl SheetState {
    fn value(&mut self, tool: Tool, id: &str, given: &str) -> &mut String {
        let key = (tool, id.to_string());
        if self.given.get(&key).map(String::as_str) != Some(given) {
            self.given.insert(key.clone(), given.to_string());
            self.values.insert(key.clone(), given.to_string());
        }
        self.values.entry(key).or_default()
    }

    /// Selftest: scrive in un campo come farebbe l'utente.
    pub fn debug_set(&mut self, tool: Tool, id: &str, text: &str) {
        self.values.insert((tool, id.to_string()), text.to_string());
    }

    /// Campi di `tool` in JSON, piu' `arg`.
    fn form_json(&self, tool: Tool, arg: &str) -> String {
        let mut m = serde_json::Map::new();
        for ((t, id), v) in &self.values {
            if *t == tool {
                m.insert(id.clone(), serde_json::Value::String(v.clone()));
            }
        }
        m.insert("arg".into(), serde_json::Value::String(arg.into()));
        serde_json::Value::Object(m).to_string()
    }

    fn fire(&mut self, tool: Tool, b: &Button, actions: &mut Vec<Action>) {
        match &b.action {
            Action::Cmd { name, arg } if b.form => {
                actions.push(Action::cmd(name, self.form_json(tool, arg)));
                for k in self.secrets.iter().filter(|k| k.0 == tool) {
                    self.values.insert(k.clone(), String::new());
                }
            }
            a => actions.push(a.clone()),
        }
    }

    /// Pulsanti da sinistra a destra; con `reversed` l'ordine tiene conto del layout a destra.
    fn buttons(
        &mut self,
        ui: &mut egui::Ui,
        tool: Tool,
        list: &[Button],
        reversed: bool,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        let order: Vec<&Button> = if reversed {
            list.iter().rev().collect()
        } else {
            list.iter().collect()
        };
        for b in order {
            let key = format!("{}{:?}", b.label, b.action);
            let asking = self
                .confirm
                .as_ref()
                .is_some_and(|(t, k)| *t == tool && *k == key);
            if asking {
                let mut parts = [("Annulla", false), ("Conferma", true)];
                if !reversed {
                    parts.reverse();
                    if let Some(q) = &b.confirm {
                        ui.label(RichText::new(q).size(12.5).color(c.text));
                    }
                }
                for (label, go) in parts {
                    let r = if go {
                        widgets::primary_button(ui, c, label)
                    } else {
                        widgets::secondary_button(ui, c, label)
                    };
                    if r.clicked() {
                        if go {
                            self.fire(tool, b, actions);
                        }
                        self.confirm = None;
                    }
                }
                if reversed && let Some(q) = &b.confirm {
                    ui.label(RichText::new(q).size(12.0).color(c.text));
                }
                continue;
            }
            let r = if b.primary {
                widgets::primary_button(ui, c, &b.label)
            } else {
                widgets::secondary_button(ui, c, &b.label)
            };
            if r.clicked() {
                if b.confirm.is_some() {
                    self.confirm = Some((tool, key));
                } else {
                    self.fire(tool, b, actions);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn row(
        &mut self,
        ui: &mut egui::Ui,
        tool: Tool,
        row: &Row,
        images: &HashMap<String, TextureHandle>,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        ui.horizontal(|ui| {
            ui.set_min_height(34.0);
            if let Some([r, g, b]) = row.color {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                ui.painter()
                    .circle_filled(rect.center(), 5.0, Color32::from_rgb(r, g, b));
            }
            if let Some(t) = row.image.as_ref().and_then(|k| images.get(k)) {
                let size = t.resolution_vec2();
                let h = 54.0;
                let w = (h * size.x / size.y.max(1.0)).clamp(30.0, 110.0);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
                let uv = Rect::from_min_max(
                    pos2(0.0, 0.0),
                    pos2(1.0, (h * size.x / (w * size.y).max(1.0)).min(1.0)),
                );
                ui.painter().image(t.id(), rect, uv, Color32::WHITE);
            }
            let reserve = 24.0
                + 96.0 * row.buttons.len() as f32
                + 90.0 * f32::from(u8::from(row.badge.is_some()));
            let w = (ui.available_width() - reserve).max(140.0);
            ui.vertical(|ui| {
                ui.set_max_width(w);
                ui.add_space(2.0);
                let title = RichText::new(&row.label).size(13.0).color(c.text);
                if let Some(a) = &row.open {
                    let r = ui.add(egui::Label::new(title).truncate().sense(Sense::click()));
                    crate::a11y::button(&r, &row.label);
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        actions.push(a.clone());
                    }
                } else {
                    ui.add(egui::Label::new(title).wrap());
                }
                if !row.hint.is_empty() {
                    ui.add(
                        egui::Label::new(RichText::new(&row.hint).size(11.5).color(c.text_dim))
                            .wrap(),
                    );
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.buttons(ui, tool, &row.buttons, true, c, actions);
                if let Some((tone, text)) = &row.badge {
                    let col = tone_color(*tone, c);
                    widgets::badge(ui, text, col, col.gamma_multiply(0.16));
                }
            });
        });
    }

    fn field(
        &mut self,
        ui: &mut egui::Ui,
        tool: Tool,
        f: &Field,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        if !f.label.is_empty() {
            ui.label(RichText::new(&f.label).size(12.5).color(c.text));
        }
        let width = (ui.available_width() - 24.0).clamp(120.0, 620.0);
        if f.secret {
            self.secrets.insert((tool, f.id.clone()));
        }
        let text = self.value(tool, &f.id, &f.value);
        let r = if f.secret {
            widgets::password_field(ui, c, text, &f.hint, width)
        } else if f.lines > 1 {
            ui.add(
                egui::TextEdit::multiline(text)
                    .hint_text(&f.hint)
                    .desired_rows(f.lines)
                    .desired_width(width),
            )
        } else {
            widgets::text_field(ui, c, text, &f.hint, width, false)
        };
        if r.changed() && !f.live.is_empty() {
            actions.push(Action::cmd(&f.live, text.clone()));
        }
        ui.add_space(4.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn part(
        &mut self,
        ui: &mut egui::Ui,
        tool: Tool,
        part: &Part,
        images: &HashMap<String, TextureHandle>,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        match part {
            Part::Text(t) => {
                ui.add(egui::Label::new(RichText::new(t).size(13.0).color(c.text)).wrap());
            }
            Part::Note(t) => {
                ui.add(egui::Label::new(RichText::new(t).size(12.0).color(c.text_dim)).wrap());
            }
            Part::Separator => widgets::separator(ui, c),
            Part::Row(r) => self.row(ui, tool, r, images, c, actions),
            Part::Toggle {
                cmd,
                label,
                hint,
                on,
            } => {
                let hint = (!hint.is_empty()).then_some(hint.as_str());
                if let Some(x) = widgets::toggle_row(ui, c, cmd, label, hint, *on) {
                    actions.push(Action::cmd(cmd, x.to_string()));
                }
            }
            Part::Field(f) => self.field(ui, tool, f, c, actions),
            Part::Choice {
                id,
                label,
                options,
                value,
            } => {
                let current = self.value(tool, id, value);
                ui.horizontal(|ui| {
                    if !label.is_empty() {
                        ui.label(RichText::new(label).size(12.5).color(c.text));
                    }
                    let shown = options
                        .iter()
                        .find(|(v, _)| v == current)
                        .map_or("Scegli", |(_, l)| l.as_str());
                    egui::ComboBox::from_id_salt((tool, id))
                        .selected_text(shown)
                        .width(220.0)
                        .show_ui(ui, |ui| {
                            for (v, l) in options {
                                ui.selectable_value(current, v.clone(), l);
                            }
                        });
                });
            }
            Part::Check { id, label, on } => {
                let current = self.value(tool, id, if *on { "true" } else { "false" });
                let mut v = current == "true";
                if ui
                    .checkbox(&mut v, RichText::new(label).size(12.5).color(c.text))
                    .changed()
                {
                    *current = v.to_string();
                }
            }
            Part::Slider {
                cmd,
                arg,
                label,
                value,
            } => {
                // si muove qui; l'app riceve il valore quando cambia e lo rimanda quando vale
                let key = format!("{cmd}:{arg}");
                let current = self.value(tool, &key, &value.to_string());
                let mut v = current.parse::<u8>().unwrap_or(*value);
                ui.horizontal(|ui| {
                    ui.add_space(18.0);
                    ui.label(RichText::new(label).size(12.0).color(c.text_dim));
                    let s = ui.add(egui::Slider::new(&mut v, 0..=100).suffix("%"));
                    if s.changed() {
                        *current = v.to_string();
                        actions.push(Action::cmd(cmd, format!("{arg}\t{v}")));
                    }
                });
            }
            Part::If { id, is, parts } => {
                let now = self.values.get(&(tool, id.clone()));
                if now.is_some_and(|v| is.contains(v)) {
                    for p in parts {
                        self.part(ui, tool, p, images, c, actions);
                    }
                }
            }
            Part::Buttons(list) => {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| self.buttons(ui, tool, list, false, c, actions));
            }
            Part::Image { key, height } => {
                if let Some(t) = images.get(key) {
                    let size = t.resolution_vec2();
                    let w = (height * size.x / size.y.max(1.0)).min(ui.available_width());
                    let (rect, _) = ui.allocate_exact_size(
                        Vec2::new(w, w * size.y / size.x.max(1.0)),
                        Sense::hover(),
                    );
                    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                    ui.painter().image(t.id(), rect, uv, Color32::WHITE);
                }
            }
            Part::Lines(lines) => {
                for (tone, t) in lines {
                    ui.add(
                        egui::Label::new(RichText::new(t).size(12.0).color(tone_color(*tone, c)))
                            .wrap(),
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        tool: Tool,
        sheet: &Sheet,
        images: &HashMap<String, TextureHandle>,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        ui.painter().rect_filled(rect, 0.0, c.bg);
        let w = (rect.width() - 32.0).clamp(120.0, 900.0);
        let x = rect.left() + ((rect.width() - w) / 2.0).max(12.0);
        let col = Rect::from_min_max(pos2(x, rect.top() + 4.0), pos2(x + w, rect.bottom() - 6.0));
        let mut ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("sheet", tool))
                .max_rect(col)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        ui.set_clip_rect(col.intersect(ui.clip_rect()));
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.confirm = None;
        }
        egui::ScrollArea::vertical()
            .id_salt(("sheet_scroll", tool))
            .auto_shrink(false)
            .show(&mut ui, |ui| {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(tool.title())
                        .size(20.0)
                        .strong()
                        .color(c.text),
                );
                if !sheet.intro.is_empty() {
                    ui.add(
                        egui::Label::new(RichText::new(&sheet.intro).size(12.5).color(c.text_dim))
                            .wrap(),
                    );
                }
                ui.add_space(10.0);
                for card in &sheet.cards {
                    widgets::card(ui, c, |ui| {
                        if !card.title.is_empty() {
                            let text = (!card.text.is_empty()).then_some(card.text.as_str());
                            widgets::card_title(ui, c, &card.title, text);
                        }
                        for p in &card.parts {
                            self.part(ui, tool, p, images, c, actions);
                        }
                    });
                }
                ui.add_space(16.0);
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_values_replace_the_field_only_when_they_change() {
        let mut s = SheetState::default();
        *s.value(Tool::Timeline, "nome", "uno") = "scritto".into();
        assert_eq!(s.value(Tool::Timeline, "nome", "uno"), "scritto");
        assert_eq!(s.value(Tool::Timeline, "nome", "due"), "due");
        // stesso id in un'altra pagina: un altro campo
        assert_eq!(s.value(Tool::Memory, "nome", ""), "");
    }

    #[test]
    fn form_buttons_carry_the_fields_of_their_page() {
        let mut s = SheetState::default();
        s.debug_set(Tool::Timeline, "q", "ciao \"mondo\"");
        s.debug_set(Tool::Memory, "altro", "x");
        let mut out = Vec::new();
        s.fire(
            Tool::Timeline,
            &Button::cmd("Cerca", "cerca", "7").form(),
            &mut out,
        );
        let Action::Cmd { name, arg } = &out[0] else {
            panic!("{out:?}");
        };
        let v: serde_json::Value = serde_json::from_str(arg).unwrap();
        assert_eq!(name, "cerca");
        assert_eq!(v["q"], "ciao \"mondo\"");
        assert_eq!(v["arg"], "7");
        assert!(v.get("altro").is_none());
    }
}
