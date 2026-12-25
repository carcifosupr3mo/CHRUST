//! Pannello di Claude, al posto dell'assistente (`intestazione-pannello.png`,
//! `popup-assistente-ia.png`): conversazione, richieste di conferma, siti consentiti e telefono.

use crate::actions::Action;
use crate::glyphs::{self, Glyph};
use crate::theme::Palette as Colors;
use crate::widgets;
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align2, Color32, CornerRadius, FontId, Key, Modifiers, Rect, RichText, Sense, Stroke, TextEdit,
    Vec2, pos2,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    You,
    Claude,
    /// Che cosa sta facendo nel browser.
    Step,
    Error,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Ready {
    #[default]
    Checking,
    Missing,
    Login,
    Yes,
}

/// Domanda di Chrust alla persona, a cui Claude non puo' rispondere.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ask {
    pub title: String,
    pub detail: String,
    pub yes: String,
    /// Seconda risposta affermativa, che vale anche in futuro.
    pub always: Option<String>,
}

#[derive(Debug, Default)]
pub struct ClaudeState {
    pub ready: Ready,
    pub messages: Vec<(Who, String)>,
    /// Risposta che sta arrivando.
    pub draft: String,
    pub busy: bool,
    pub ask: Option<Ask>,
    /// Il telefono e' collegato.
    pub phone: bool,
    /// Alias del modello; vuoto = quello dell'account.
    pub model: String,
    /// Siti consentiti: (sito, per sempre).
    pub sites: Vec<(String, bool)>,
    pub input: String,
    pub show_options: bool,
    /// L'app Claude e il Claude Code di tutti i giorni comandano Chrust.
    pub apps_on: bool,
    pub apps_busy: bool,
    /// Programmi di Claude trovati sul PC: (nome, collegato oppure perche' no).
    pub apps: Vec<(String, Result<bool, String>)>,
}

const MODELS: [(&str, &str); 4] = [
    ("haiku", "Haiku"),
    ("sonnet", "Sonnet"),
    ("opus", "Opus"),
    ("", "Account"),
];
/// Richieste pronte del mockup.
const QUICK: [(Glyph, &str); 4] = [
    (Glyph::Doc, "Riassumi questa pagina"),
    (Glyph::Globe, "Traduci la pagina"),
    (Glyph::Search, "Spiega il testo selezionato"),
    (Glyph::Code, "Analizza il codice"),
];

/// Grassetto e codice; il resto del Markdown resta testo. Nessun collegamento cliccabile:
/// l'indirizzo potrebbe venire da una pagina.
fn rich(text: &str, color: Color32, strong: Color32, width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let font = |mono: bool| {
        if mono {
            FontId::monospace(12.5)
        } else {
            FontId::proportional(13.0)
        }
    };
    let mut fenced = false;
    for (i, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if i > 0 {
            job.append("\n", 0.0, TextFormat::simple(font(false), color));
        }
        if fenced {
            job.append(line, 0.0, TextFormat::simple(font(true), color));
            continue;
        }
        let title = line.trim_start_matches('#');
        let heading = title.len() < line.len() && title.starts_with(' ');
        let line = if heading { title.trim_start() } else { line };
        for (n, part) in line.split("**").enumerate() {
            let bold = heading || n % 2 == 1;
            for (m, bit) in part.split('`').enumerate() {
                let col = if bold { strong } else { color };
                job.append(bit, 0.0, TextFormat::simple(font(m % 2 == 1), col));
            }
        }
    }
    job
}

impl ClaudeState {
    /// Disegna il pannello; true se la persona lo chiude.
    pub fn show(&mut self, ui: &mut egui::Ui, c: &Colors, out: &mut Vec<Action>) -> bool {
        let mut close = false;
        let full = ui.max_rect();
        let (hr, _) = ui.allocate_exact_size(Vec2::new(full.width(), 30.0), Sense::hover());
        glyphs::draw(
            ui.painter(),
            Rect::from_center_size(pos2(hr.left() + 12.0, hr.center().y), Vec2::splat(18.0)),
            c.accent,
            Glyph::Sparkle,
        );
        ui.painter().text(
            pos2(hr.left() + 30.0, hr.center().y),
            Align2::LEFT_CENTER,
            "Claude",
            FontId::proportional(14.5),
            c.text,
        );
        let mut button = |i: f32, id: &str, g: Glyph, on: bool, tip: &str| {
            let at = pos2(hr.right() - 12.0 - 26.0 * i, hr.center().y);
            let r = Rect::from_center_size(at, Vec2::splat(24.0));
            let col = if on { c.accent } else { c.text_dim };
            glyphs::button(ui, r, id, g, col, c.surface_hover, None, tip)
        };
        if button(0.0, "cl_close", Glyph::Close, false, "Chiudi") {
            close = true;
        }
        if button(
            1.0,
            "cl_options",
            Glyph::Gear,
            self.show_options,
            "App Claude, telefono, siti consentiti e modello",
        ) {
            self.show_options = !self.show_options;
        }
        if button(2.0, "cl_new", Glyph::Edit, false, "Nuova conversazione") {
            out.push(Action::cmd("claude_new", ""));
        }
        ui.add_space(6.0);
        // la domanda puo' venire dall'app Claude: si mostra anche se il pannello non e' pronto
        if let Some(ask) = &self.ask
            && (self.ready != Ready::Yes || self.show_options)
        {
            Self::question(ui, c, ask, out);
            ui.add_space(8.0);
        }
        if self.show_options {
            egui::ScrollArea::vertical()
                .id_salt("cl_options_scroll")
                .show(ui, |ui| self.options(ui, c, out));
            return close;
        }
        match self.ready {
            Ready::Yes => {}
            Ready::Checking => {
                ui.label(
                    RichText::new("Cerco Claude Code…")
                        .size(13.0)
                        .color(c.text_dim),
                );
                return close;
            }
            Ready::Missing => {
                Self::setup(
                    ui,
                    c,
                    out,
                    "Serve Claude Code",
                    "Chrust usa il Claude Code installato su questo PC, con il tuo account. Installalo, poi torna qui.",
                    ("Come si installa", "claude_guide"),
                );
                self.apps_card(ui, c, out);
                return close;
            }
            Ready::Login => {
                Self::setup(
                    ui,
                    c,
                    out,
                    "Accedi al tuo account",
                    "Claude in Chrust ha un accesso suo, separato dal Claude Code che usi per altro: cosi' non ne eredita strumenti e permessi. Si apre un terminale: segui le istruzioni, poi premi Ricontrolla. Chrust non vede la tua password.",
                    ("Accedi", "claude_login"),
                );
                self.apps_card(ui, c, out);
                return close;
            }
        }

        let input_h = 86.0;
        let top = ui.cursor().top();
        let foot = Rect::from_min_max(pos2(full.left(), full.bottom() - input_h), full.max);
        let ask_h = if self.ask.is_some() { 210.0 } else { 0.0 };
        let body = Rect::from_min_max(
            pos2(full.left(), top),
            pos2(full.right(), foot.top() - 8.0 - ask_h),
        );
        let mut view = ui.new_child(egui::UiBuilder::new().max_rect(body));
        egui::ScrollArea::vertical()
            .id_salt("cl_scroll")
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(&mut view, |ui| self.conversation(ui, c, out));
        if let Some(ask) = &self.ask {
            let r = Rect::from_min_max(
                pos2(full.left(), body.bottom() + 4.0),
                pos2(full.right(), foot.top() - 4.0),
            );
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(r));
            Self::question(&mut ui, c, ask, out);
        }
        let mut foot_ui = ui.new_child(egui::UiBuilder::new().max_rect(foot));
        self.compose(&mut foot_ui, c, out);
        close
    }

    fn setup(
        ui: &mut egui::Ui,
        c: &Colors,
        out: &mut Vec<Action>,
        title: &str,
        text: &str,
        (label, cmd): (&str, &str),
    ) {
        widgets::card(ui, c, |ui| {
            widgets::card_title(ui, c, title, None);
            ui.label(RichText::new(text).size(12.5).color(c.text_dim));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if widgets::primary_button(ui, c, label).clicked() {
                    out.push(Action::cmd(cmd, ""));
                }
                if widgets::secondary_button(ui, c, "Ricontrolla").clicked() {
                    out.push(Action::cmd("claude_check", ""));
                }
            });
        });
    }

    fn conversation(&self, ui: &mut egui::Ui, c: &Colors, out: &mut Vec<Action>) {
        ui.spacing_mut().item_spacing.y = 8.0;
        if self.messages.is_empty() && !self.busy {
            ui.label(
                RichText::new("Chiedi a Claude di leggere e usare i siti aperti. Un sito nuovo e ogni invio li confermi tu.")
                    .size(12.5)
                    .color(c.text_dim),
            );
            ui.add_space(4.0);
            for (g, text) in QUICK {
                if crate::shell::popups::menu_row(ui, Some(g), text, "", false, c) {
                    out.push(Action::cmd("claude_send", text));
                }
            }
            return;
        }
        for (who, text) in &self.messages {
            Self::message(ui, c, *who, text);
        }
        if !self.draft.is_empty() {
            Self::message(ui, c, Who::Claude, &self.draft);
        } else if self.busy && self.ask.is_none() {
            ui.label(
                RichText::new("Claude sta lavorando…")
                    .size(12.0)
                    .color(c.text_dim),
            );
        }
    }

    fn message(ui: &mut egui::Ui, c: &Colors, who: Who, text: &str) {
        let w = ui.available_width();
        match who {
            Who::You => {
                ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                    egui::Frame::new()
                        .fill(c.surface_hover)
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(10, 7))
                        .show(ui, |ui| {
                            ui.set_max_width(w * 0.86);
                            ui.label(RichText::new(text).size(13.0).color(c.text));
                        });
                });
            }
            Who::Claude => {
                let job = rich(text, c.text, c.accent, w);
                ui.add(egui::Label::new(job).selectable(true));
            }
            Who::Step => {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                    glyphs::draw(ui.painter(), r, c.text_dim, Glyph::ChevronRight);
                    ui.add(
                        egui::Label::new(RichText::new(text).size(12.0).color(c.text_dim))
                            .truncate(),
                    );
                });
            }
            Who::Error => {
                egui::Frame::new()
                    .stroke(Stroke::new(1.0, c.danger()))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(text).size(12.5).color(c.text));
                    });
            }
        }
    }

    fn question(ui: &mut egui::Ui, c: &Colors, ask: &Ask, out: &mut Vec<Action>) {
        egui::Frame::new()
            .fill(c.surface)
            .stroke(Stroke::new(1.5, c.accent))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(&ask.title).size(13.5).strong().color(c.text));
                // il testo puo' essere lungo (cio' che Claude vuole scrivere o spedire): scorre,
                // e i pulsanti restano sempre visibili
                egui::ScrollArea::vertical()
                    .id_salt("cl_ask_scroll")
                    .max_height(96.0)
                    .show(ui, |ui| {
                        ui.label(RichText::new(&ask.detail).size(12.0).color(c.text_dim));
                    });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if widgets::primary_button(ui, c, &ask.yes).clicked() {
                        out.push(Action::cmd("agent_yes", ""));
                    }
                    if let Some(always) = &ask.always
                        && widgets::secondary_button(ui, c, always).clicked()
                    {
                        out.push(Action::cmd("agent_yes", "always"));
                    }
                    if widgets::secondary_button(ui, c, "No").clicked() {
                        out.push(Action::cmd("agent_no", ""));
                    }
                });
            });
    }

    fn compose(&mut self, ui: &mut egui::Ui, c: &Colors, out: &mut Vec<Action>) {
        egui::Frame::new()
            .fill(c.surface)
            .stroke(Stroke::new(1.0, c.border))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let id = ui.make_persistent_id("cl_input");
                // Invio manda, Maiusc+Invio va a capo
                let enter = ui.memory(|m| m.has_focus(id))
                    && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
                egui::ScrollArea::vertical()
                    .id_salt("cl_input_scroll")
                    .max_height(40.0)
                    .show(ui, |ui| {
                        ui.add(
                            TextEdit::multiline(&mut self.input)
                                .id(id)
                                .frame(egui::Frame::NONE)
                                .hint_text("Chiedi qualcosa…")
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        );
                    });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.busy {
                        if widgets::secondary_button(ui, c, "Ferma").clicked() {
                            out.push(Action::cmd("claude_stop", ""));
                        }
                    } else {
                        let send = widgets::primary_button(ui, c, "Invia").clicked();
                        if (send || enter) && !self.input.trim().is_empty() {
                            let text = std::mem::take(&mut self.input);
                            out.push(Action::cmd("claude_send", text));
                        }
                    }
                    if self.phone {
                        ui.label(
                            RichText::new("Telefono collegato")
                                .size(11.5)
                                .color(c.accent),
                        );
                    }
                });
            });
    }

    /// Comandare Chrust dall'app Claude, da Claude Code nel terminale e in VS Code.
    fn apps_card(&self, ui: &mut egui::Ui, c: &Colors, out: &mut Vec<Action>) {
        widgets::card(ui, c, |ui| {
            widgets::card_title(ui, c, "Comanda da Claude", None);
            let text = if self.apps_on {
                "Scrivi a Claude, per esempio: \"apri in Chrust il sito…\". Se Chrust e' chiuso si apre da solo. Siti nuovi e invii li confermi qui."
            } else {
                "Usa Chrust dall'app Claude e da Claude Code, nel terminale o in VS Code. Siti nuovi e invii li confermi sempre qui."
            };
            ui.label(RichText::new(text).size(12.5).color(c.text_dim));
            for (name, state) in self.apps.iter().filter(|_| self.apps_on) {
                let (text, col) = match state {
                    Ok(true) => (format!("{name}: collegato"), c.accent),
                    Ok(false) => (format!("{name}: non collegato"), c.text_dim),
                    Err(e) => (format!("{name}: {e}"), c.danger()),
                };
                ui.label(RichText::new(text).size(12.5).color(col));
            }
            if self.apps_on && self.apps.iter().any(|(_, s)| *s == Ok(true)) {
                ui.label(
                    RichText::new("La prima volta chiudi del tutto e riapri l'app Claude, e comincia una sessione nuova in Claude Code.")
                        .size(12.0)
                        .color(c.text_dim),
                );
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if self.apps_busy {
                    ui.label(RichText::new("Un momento…").size(12.5).color(c.text_dim));
                    return;
                }
                let done = !self.apps.is_empty() && self.apps.iter().all(|(_, s)| *s == Ok(true));
                if !self.apps_on || !done {
                    let label = if self.apps_on { "Riprova" } else { "Collega" };
                    if widgets::primary_button(ui, c, label).clicked() {
                        out.push(Action::cmd("claude_apps", "on"));
                    }
                }
                if self.apps_on && widgets::secondary_button(ui, c, "Scollega").clicked() {
                    out.push(Action::cmd("claude_apps", "off"));
                }
            });
        });
    }

    fn options(&self, ui: &mut egui::Ui, c: &Colors, out: &mut Vec<Action>) {
        self.apps_card(ui, c, out);
        if self.ready == Ready::Yes {
            self.own_options(ui, c, out);
        }
        self.sites_card(ui, c, out);
    }

    /// Cio' che riguarda il Claude Code del pannello.
    fn own_options(&self, ui: &mut egui::Ui, c: &Colors, out: &mut Vec<Action>) {
        widgets::card(ui, c, |ui| {
            widgets::card_title(ui, c, "Comanda dal telefono", None);
            let text = if self.phone {
                "Collegato. Nell'app Claude del telefono apri Code e scegli la sessione \"Chrust\". Le conferme arrivano sul telefono. Il PC deve restare acceso, con Chrust e il terminale aperti."
            } else {
                "Si apre un terminale con Claude Code e Remote Control. La prima volta chiede se fidarti della cartella di Chrust: scrivi y. Poi sul telefono apri l'app Claude, sezione Code, sessione \"Chrust\"."
            };
            ui.label(RichText::new(text).size(12.5).color(c.text_dim));
            ui.add_space(8.0);
            if self.phone {
                if widgets::secondary_button(ui, c, "Scollega il telefono").clicked() {
                    out.push(Action::cmd("claude_phone_stop", ""));
                }
            } else if widgets::primary_button(ui, c, "Collega il telefono").clicked() {
                out.push(Action::cmd("claude_phone", ""));
            }
        });
        widgets::card(ui, c, |ui| {
            widgets::card_title(ui, c, "Modello", None);
            ui.horizontal_wrapped(|ui| {
                for (id, name) in MODELS {
                    let on = self.model == id;
                    let clicked = if on {
                        widgets::primary_button(ui, c, name).clicked()
                    } else {
                        widgets::secondary_button(ui, c, name).clicked()
                    };
                    if clicked && !on {
                        out.push(Action::cmd("claude_model", id));
                    }
                }
            });
            ui.label(
                RichText::new("Per il pannello. Haiku consuma meno del tuo piano, Opus di piu'.")
                    .size(12.0)
                    .color(c.text_dim),
            );
        });
    }

    fn sites_card(&self, ui: &mut egui::Ui, c: &Colors, out: &mut Vec<Action>) {
        widgets::card(ui, c, |ui| {
            widgets::card_title(ui, c, "Siti consentiti", None);
            if self.sites.is_empty() {
                ui.label(
                    RichText::new("Nessuno: Claude chiede la prima volta che gli serve un sito.")
                        .size(12.5)
                        .color(c.text_dim),
                );
            }
            for (site, always) in &self.sites {
                let label = if *always {
                    site.clone()
                } else {
                    format!("{site} (fino alla chiusura)")
                };
                if widgets::chip(ui, c, &label) {
                    out.push(Action::cmd("agent_forget", site.clone()));
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::rich;
    use egui::Color32;

    #[test]
    fn markdown_marks_disappear_and_links_stay_text() {
        let j = rich(
            "# Titolo\nUn **punto** e `codice`\n```\na**b\n```\n[qui](https://x.y)",
            Color32::WHITE,
            Color32::RED,
            300.0,
        );
        assert_eq!(
            j.text,
            "Titolo\nUn punto e codice\na**b\n[qui](https://x.y)"
        );
    }
}
