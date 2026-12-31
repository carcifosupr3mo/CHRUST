//! Impostazioni, "Scorciatoie da tastiera": elenco, ricerca e modifica di una combinazione.
//!
//! In modifica i tasti si vedono mentre si premono. Una combinazione che non puo' funzionare viene
//! rifiutata dicendo perche'; una gia' usata si prende solo dopo averlo confermato.

use crate::actions::Action;
use crate::glyphs::{self, Glyph};
use crate::shortcuts::{self, SHORTCUTS, Taken};
use crate::theme::Palette as Colors;
use crate::widgets;
use common::settings::Settings;
use egui::{Align, Align2, CornerRadius, FontId, Key, Layout, Modifiers, RichText, Sense, Vec2};

#[derive(Default)]
pub struct Editor {
    search: String,
    edit: Option<Edit>,
    /// Ultimo passaggio in cui l'elenco era a schermo: cambiando pagina la modifica finisce.
    drawn: u64,
}

struct Edit {
    id: &'static str,
    /// Perche' l'ultima combinazione non va bene.
    error: String,
    /// Combinazione scelta ma gia' di un'altra azione: serve la conferma.
    clash: Option<(String, Taken)>,
}

fn set(id: &str, keys: &str) -> Action {
    Action::SettingsSet {
        key: format!("shortcut:{id}"),
        value: keys.into(),
    }
}

/// Toglie la combinazione a chi la usa ora, se e' la sua principale, e la da' a `id`.
fn take(st: &Settings, id: &str, keys: &str, from: &Taken, actions: &mut Vec<Action>) {
    if SHORTCUTS.iter().any(|s| s.0 == from.id)
        && shortcuts::parse_binding(&shortcuts::effective_binding(st, &from.id))
            == shortcuts::parse_binding(keys)
    {
        actions.push(set(&from.id, ""));
    }
    actions.push(set(id, keys));
}

/// Tasto premuto in questo passaggio, con i suoi modificatori. Ctrl+C, X e V arrivano gia' tradotti.
fn pressed(i: &egui::InputState) -> Option<(Modifiers, Key)> {
    i.events.iter().find_map(|e| match e {
        egui::Event::Key {
            key,
            pressed: true,
            repeat: false,
            modifiers,
            ..
        } if !shortcuts::is_modifier(*key) => Some((*modifiers, *key)),
        egui::Event::Copy => Some((Modifiers::COMMAND, Key::C)),
        egui::Event::Cut => Some((Modifiers::COMMAND, Key::X)),
        egui::Event::Paste(_) | egui::Event::PasteImage(_) => Some((Modifiers::COMMAND, Key::V)),
        _ => None,
    })
}

/// Un tasto disegnato come un tasto. Da destra a sinistra: l'ultimo va aggiunto per primo.
fn caps(ui: &mut egui::Ui, c: &Colors, keys: &[String], accent: bool) {
    let old = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 4.0);
    for k in keys.iter().rev() {
        let font = FontId::proportional(12.0);
        let col = if accent { c.accent } else { c.text };
        let g = ui
            .painter()
            .layout_no_wrap(k.clone(), font.clone(), col)
            .size();
        let size = Vec2::new((g.x + 14.0).max(26.0), 24.0);
        let (r, _) = ui.allocate_exact_size(size, Sense::hover());
        let fill = if accent {
            c.accent.gamma_multiply(0.16)
        } else {
            c.surface_hover
        };
        let p = ui.painter();
        p.rect(
            r,
            CornerRadius::same(6),
            fill,
            egui::Stroke::new(1.0, c.border),
            egui::StrokeKind::Inside,
        );
        p.text(r.center(), Align2::CENTER_CENTER, k, font, col);
    }
    ui.spacing_mut().item_spacing.x = old;
}

impl Editor {
    /// Si sta scegliendo una combinazione: le scorciatoie sono sospese.
    pub fn capturing(&self, ctx: &egui::Context) -> bool {
        self.edit.is_some() && self.drawn + 1 >= ctx.cumulative_pass_nr()
    }

    /// Solo prove: apre la modifica di un'azione, come se poi si premesse una combinazione usata.
    pub fn debug_edit(&mut self, id: &str, taken: Option<&str>) {
        self.edit = SHORTCUTS.iter().find(|s| s.0 == id).map(|s| Edit {
            clash: taken.and_then(|k| {
                Some((
                    k.to_string(),
                    shortcuts::taken(&Settings::default(), k, id)?,
                ))
            }),
            ..Self::start(s.0)
        });
    }

    fn start(id: &'static str) -> Edit {
        Edit {
            id,
            error: String::new(),
            clash: None,
        }
    }

    /// Assegna subito la combinazione, oppure chiede conferma se e' di un'altra azione.
    fn choose(&mut self, st: &Settings, id: &'static str, keys: &str, actions: &mut Vec<Action>) {
        match shortcuts::taken(st, keys, id) {
            None => {
                actions.push(set(id, keys));
                self.edit = None;
            }
            Some(t) => {
                self.edit = Some(Edit {
                    clash: Some((keys.into(), t)),
                    ..Self::start(id)
                });
            }
        }
    }

    fn capture(&mut self, ui: &egui::Ui, st: &Settings, actions: &mut Vec<Action>) {
        let Some(id) = self.edit.as_ref().map(|e| e.id) else {
            return;
        };
        let got = ui.input_mut(|i| {
            let got = pressed(i);
            // mentre si sceglie, i tasti non fanno altro
            i.events.retain(|e| {
                !matches!(
                    e,
                    egui::Event::Key { .. }
                        | egui::Event::Text(_)
                        | egui::Event::Copy
                        | egui::Event::Cut
                        | egui::Event::Paste(_)
                        | egui::Event::PasteImage(_)
                )
            });
            got
        });
        let Some((m, key)) = got else {
            return;
        };
        if key == Key::Escape && m.is_none() {
            self.edit = None;
        } else if let Some(why) = shortcuts::refused(m, key) {
            self.edit = Some(Edit {
                error: why.into(),
                ..Self::start(id)
            });
        } else {
            self.choose(st, id, &shortcuts::format_binding(m, key), actions);
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, st: &Settings, c: &Colors, a: &mut Vec<Action>) {
        if !self.capturing(ui.ctx()) && self.drawn != 0 {
            self.edit = None;
        }
        self.drawn = ui.ctx().cumulative_pass_nr();
        self.capture(ui, st, a);
        let active = shortcuts::bindings(st);
        widgets::card(ui, c, |ui| {
            ui.horizontal(|ui| {
                widgets::search_pill(ui, c, &mut self.search, "Cerca scorciatoia...", 260.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !st.shortcuts.is_empty()
                        && widgets::secondary_button(ui, c, "Ripristina tutte").clicked()
                    {
                        self.edit = None;
                        a.push(Action::cmd("shortcut_reset", ""));
                    }
                });
            });
            ui.add_space(8.0);
            let q = self.search.trim().to_lowercase();
            let mut any = false;
            for (id, label, default) in SHORTCUTS {
                let keys = shortcuts::effective_binding(st, id);
                let shown = shortcuts::key_names(&keys);
                let editing = self.edit.as_ref().is_some_and(|e| e.id == *id);
                if !editing
                    && !label.to_lowercase().contains(&q)
                    && !shown.join("+").to_lowercase().contains(&q)
                {
                    continue;
                }
                if any {
                    widgets::separator(ui, c);
                }
                any = true;
                if editing {
                    self.edit_row(ui, st, c, label, a);
                    continue;
                }
                let works = shown.is_empty() || active.iter().any(|b| b.id == *id && b.is(&keys));
                let hint = (!works)
                    .then(|| shortcuts::taken(st, &keys, id))
                    .flatten()
                    .map(|t| format!("Non attiva: questa combinazione è di «{}»", t.label));
                widgets::row(ui, c, label, hint.as_deref(), |ui| {
                    if widgets::secondary_button(ui, c, "Modifica").clicked() {
                        self.edit = Some(Self::start(id));
                    }
                    // posto sempre occupato: i tasti restano in colonna
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                    let same = shortcuts::parse_binding(&keys) == shortcuts::parse_binding(default);
                    if !same {
                        let tip = shortcuts::key_names(default).join("+");
                        let tip = format!("Rimetti {tip}");
                        let hover = c.surface_hover;
                        if glyphs::button(ui, r, id, Glyph::Reload, c.text_dim, hover, None, &tip) {
                            self.choose(st, id, default, a);
                        }
                    }
                    if shown.is_empty() {
                        ui.label(RichText::new("Nessuna").size(12.5).color(c.text_dim));
                    } else {
                        caps(ui, c, &shown, !same);
                    }
                });
            }
            if !any {
                ui.label(RichText::new("Nessuna scorciatoia trovata").color(c.text_dim));
            }
        });
    }

    fn edit_row(
        &mut self,
        ui: &mut egui::Ui,
        st: &Settings,
        c: &Colors,
        label: &str,
        actions: &mut Vec<Action>,
    ) {
        let Some(e) = &self.edit else {
            return;
        };
        let mut close = false;
        let held = ui.input(|i| i.modifiers);
        egui::Frame::new()
            .fill(c.accent.gamma_multiply(0.08))
            .stroke(egui::Stroke::new(1.0, c.accent))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                widgets::row(ui, c, label, None, |ui| {
                    close |= widgets::secondary_button(ui, c, "Annulla").clicked();
                    if shortcuts::effective_binding(st, e.id).is_empty() {
                        // non c'e' nulla da togliere
                    } else if widgets::secondary_button(ui, c, "Togli").clicked() {
                        actions.push(set(e.id, ""));
                        close = true;
                    }
                    ui.add_space(4.0);
                    let mut keys = match &e.clash {
                        Some((keys, _)) if held.is_none() => shortcuts::key_names(keys),
                        _ => shortcuts::modifier_names(held),
                    };
                    if e.clash.is_none() || held.any() {
                        keys.push("…".into());
                    }
                    caps(ui, c, &keys, true);
                });
                ui.add_space(2.0);
                match &e.clash {
                    Some((keys, t)) => {
                        ui.horizontal_wrapped(|ui| {
                            if widgets::primary_button(ui, c, "Usa qui").clicked() {
                                take(st, e.id, keys, t, actions);
                                close = true;
                            }
                            let text = format!(
                                "È già di «{}», che la perderà. Oppure premi un'altra combinazione.",
                                t.label
                            );
                            ui.label(RichText::new(text).size(12.0).color(c.text));
                        });
                    }
                    None if !e.error.is_empty() => {
                        ui.label(RichText::new(&e.error).size(12.0).color(c.danger()));
                    }
                    None => {
                        let text = "Premi la nuova combinazione, per esempio Ctrl+Maiusc+Y. \
                                    Esc per annullare.";
                        ui.label(RichText::new(text).size(12.0).color(c.text_dim));
                    }
                }
            });
        if close {
            self.edit = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use common::settings::ShortcutDef;

    fn key(key: Key, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    /// Un passaggio con questi eventi: combinazioni salvate, come fa l'app.
    fn step(ctx: &egui::Context, ed: &mut Editor, st: &mut Settings, events: Vec<egui::Event>) {
        let mut actions = Vec::new();
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            ed.show(ui, st, &crate::theme::LIGHT, &mut actions);
        });
        out.textures_delta.clear();
        for a in actions {
            let Action::SettingsSet { key, value } = a else {
                panic!("{a:?}");
            };
            let id = key.strip_prefix("shortcut:").unwrap();
            st.shortcuts.retain(|s| s.action != id);
            st.shortcuts.push(ShortcutDef {
                action: id.into(),
                keys: value,
            });
        }
    }

    /// Premere Ctrl non chiude la scelta: prima veniva salvato "Ctrl+ControlLeft".
    #[test]
    fn holding_ctrl_waits_for_the_real_key() {
        let ctx = egui::Context::default();
        let (mut ed, mut st) = (Editor::default(), Settings::default());
        step(&ctx, &mut ed, &mut st, vec![]);
        ed.debug_edit("settings", None);
        let ctrl = Modifiers::COMMAND | Modifiers::CTRL;
        step(&ctx, &mut ed, &mut st, vec![key(Key::ControlLeft, ctrl)]);
        let both = ctrl | Modifiers::SHIFT;
        step(&ctx, &mut ed, &mut st, vec![key(Key::ShiftLeft, both)]);
        assert!(ed.capturing(&ctx) && st.shortcuts.is_empty());
        step(&ctx, &mut ed, &mut st, vec![key(Key::Y, both)]);
        assert!(!ed.capturing(&ctx));
        assert_eq!(
            shortcuts::effective_binding(&st, "settings"),
            "Ctrl+Maiusc+Y"
        );
    }

    #[test]
    fn bad_keys_are_refused_and_esc_cancels() {
        let ctx = egui::Context::default();
        let (mut ed, mut st) = (Editor::default(), Settings::default());
        step(&ctx, &mut ed, &mut st, vec![]);
        ed.debug_edit("history", None);
        for bad in [key(Key::G, Modifiers::NONE), egui::Event::Copy] {
            step(&ctx, &mut ed, &mut st, vec![bad]);
            assert!(!ed.edit.as_ref().unwrap().error.is_empty());
        }
        step(
            &ctx,
            &mut ed,
            &mut st,
            vec![key(Key::Escape, Modifiers::NONE)],
        );
        assert!(ed.edit.is_none() && st.shortcuts.is_empty());
    }

    /// Una combinazione gia' usata cambia padrone solo dopo la conferma, e l'altra resta senza.
    #[test]
    fn a_taken_combination_needs_a_yes() {
        let ctx = egui::Context::default();
        let (mut ed, mut st) = (Editor::default(), Settings::default());
        step(&ctx, &mut ed, &mut st, vec![]);
        ed.debug_edit("settings", None);
        step(
            &ctx,
            &mut ed,
            &mut st,
            vec![key(Key::H, Modifiers::COMMAND)],
        );
        assert!(st.shortcuts.is_empty());
        let (keys, from) = ed.edit.as_ref().unwrap().clash.clone().unwrap();
        assert_eq!((keys.as_str(), from.id.as_str()), ("Ctrl+H", "history"));
        let mut actions = Vec::new();
        take(&st, "settings", &keys, &from, &mut actions);
        assert_eq!(actions, [set("history", ""), set("settings", "Ctrl+H")]);
        // F5 e' un'alternativa fissa: chi la perde conserva Ctrl+R
        let from = shortcuts::taken(&st, "F5", "settings").unwrap();
        actions.clear();
        take(&st, "settings", "F5", &from, &mut actions);
        assert_eq!(actions, [set("settings", "F5")]);
    }

    /// Lasciando la pagina a meta' le scorciatoie tornano a funzionare.
    #[test]
    fn leaving_the_page_ends_the_edit() {
        let ctx = egui::Context::default();
        let (mut ed, mut st) = (Editor::default(), Settings::default());
        step(&ctx, &mut ed, &mut st, vec![]);
        ed.debug_edit("history", None);
        step(&ctx, &mut ed, &mut st, vec![]);
        assert!(ed.capturing(&ctx));
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
            out.textures_delta.clear();
        }
        assert!(!ed.capturing(&ctx));
        step(&ctx, &mut ed, &mut st, vec![]);
        assert!(ed.edit.is_none());
    }
}
