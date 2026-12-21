//! Pannello laterale destro "Google & Assistente" (Ctrl+B).

use super::{AccountState, GoogleState, GoogleView, Section, calendar, gmail};
use crate::actions::Action;
use crate::glyphs::{self, Glyph};
use crate::theme::Palette as Colors;
use egui::{
    Align2, CornerRadius, FontId, Key, Rect, RichText, Sense, Stroke, StrokeKind, TextEdit, Vec2,
    pos2,
};

/// Dati della scheda attiva usati dalla pillola di stato e dalle azioni rapide.
pub struct PanelCtx {
    pub blocked: u32,
    pub secure: bool,
    pub dark_label: &'static str,
}

/// Comandi del pannello destro gestiti dalla shell.
#[derive(Debug, Clone, PartialEq)]
pub enum PanelCmd {
    Search(String),
    Collapse,
    Close,
    FindInPage,
}

impl GoogleState {
    /// Header, ricerca, card (Google Hub, Azioni rapide, Appunti rapidi) e pillola di stato.
    pub fn assistant_panel(
        &mut self,
        ui: &mut egui::Ui,
        v: &GoogleView,
        c: &Colors,
        pc: &PanelCtx,
        actions: &mut Vec<Action>,
        assistant: &mut dyn FnMut(&mut egui::Ui, &mut Vec<Action>),
    ) -> Option<PanelCmd> {
        let mut cmd = None;
        let full = ui.max_rect();
        let footer = Rect::from_min_max(pos2(full.left(), full.bottom() - 30.0), full.max);

        // -- intestazione ------------------------------------------------------------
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
            "Google & Assistente",
            FontId::proportional(14.5),
            c.text,
        );
        let b = |i: f32| {
            Rect::from_center_size(
                pos2(hr.right() - 12.0 - 26.0 * i, hr.center().y),
                Vec2::splat(24.0),
            )
        };
        if glyphs::button(
            ui,
            b(0.0),
            "rp_close",
            Glyph::Close,
            c.text_dim,
            c.surface_hover,
            None,
            "Chiudi (Ctrl+B)",
        ) {
            cmd = Some(PanelCmd::Close);
        }
        if glyphs::button(
            ui,
            b(1.0),
            "rp_collapse",
            Glyph::CollapseRight,
            c.text_dim,
            c.surface_hover,
            None,
            "Comprimi il pannello",
        ) {
            cmd = Some(PanelCmd::Collapse);
        }
        ui.add_space(6.0);

        // -- ricerca -----------------------------------------------------------------
        egui::Frame::new()
            .fill(c.tab_inactive)
            .stroke(Stroke::new(1.0, c.border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                    glyphs::draw(ui.painter(), ir, c.text_dim, Glyph::Search);
                    let r = ui.add(
                        TextEdit::singleline(&mut self.panel_query)
                            .id_salt("rp_search")
                            .frame(egui::Frame::NONE)
                            .hint_text("Cerca mail, file Drive, schede…")
                            .desired_width(f32::INFINITY),
                    );
                    if r.lost_focus()
                        && ui.input(|i| i.key_pressed(Key::Enter))
                        && !self.panel_query.trim().is_empty()
                    {
                        cmd = Some(PanelCmd::Search(std::mem::take(&mut self.panel_query)));
                    }
                });
            });
        ui.add_space(10.0);

        // -- corpo a card ---------------------------------------------------------------
        let top = ui.cursor().top();
        let mut body = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(
            pos2(full.left(), top),
            pos2(full.right(), footer.top() - 8.0),
        )));
        egui::ScrollArea::vertical()
            .id_salt("rp_scroll")
            .auto_shrink([false, false])
            .show(&mut body, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                assistant(ui, actions);
                self.hub_card(ui, v, c, actions);
                self.quick_actions_card(ui, c, pc, actions, &mut cmd);
                self.notes_card(ui, v, c, actions);
            });

        // -- pillola di stato fissa in fondo (`piede-zero-tracker.png`: stadium pill) ------
        let text = format!(
            "{}  •  {}",
            if pc.blocked == 0 {
                "Zero Tracker".to_string()
            } else {
                format!("{} tracker bloccati", pc.blocked)
            },
            if pc.secure {
                "Connessione protetta"
            } else {
                "Connessione HTTP"
            }
        );
        let pill_foot = footer.shrink2(Vec2::new(4.0, 0.0));
        let p = ui.painter();
        p.rect_filled(pill_foot, CornerRadius::same(14), c.surface);
        p.rect_stroke(
            pill_foot,
            CornerRadius::same(14),
            Stroke::new(1.0, c.border),
            StrokeKind::Inside,
        );
        p.text(
            pill_foot.center(),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(11.5),
            c.text_dim,
        );
        cmd
    }

    fn card_title(ui: &mut egui::Ui, c: &Colors, g: Glyph, title: &str) -> Rect {
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::hover());
        glyphs::draw(
            ui.painter(),
            Rect::from_center_size(pos2(r.left() + 8.0, r.center().y), Vec2::splat(16.0)),
            c.text_dim,
            g,
        );
        ui.painter().text(
            pos2(r.left() + 24.0, r.center().y),
            Align2::LEFT_CENTER,
            title,
            FontId::proportional(13.5),
            c.text,
        );
        r
    }

    fn card(ui: &mut egui::Ui, c: &Colors, add: impl FnOnce(&mut egui::Ui)) {
        egui::Frame::new()
            .fill(c.surface)
            .stroke(Stroke::new(1.0, c.border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                add(ui);
            });
    }

    /// Hub per il login Google fatto nel browser (nessun OAuth): account, mail non lette e
    /// collegamenti rapidi, anche direttamente in vista divisa.
    fn web_hub(ui: &mut egui::Ui, v: &GoogleView, c: &Colors, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            let label = v.account_label();
            let (r, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
            crate::shell::avatar(ui.painter(), r.center(), 13.0, &label);
            ui.vertical(|ui| {
                ui.label(RichText::new(&label).strong().size(12.5).color(c.text));
                if !v.account_email().is_empty() {
                    ui.label(
                        RichText::new(v.account_email())
                            .size(10.8)
                            .color(c.text_dim),
                    );
                }
            });
        });
        ui.add_space(6.0);
        match v.web_unread {
            Some(0) => {
                ui.label(
                    RichText::new("Nessuna mail non letta")
                        .size(11.8)
                        .color(c.text_dim),
                );
            }
            Some(n) => {
                ui.label(
                    RichText::new(format!("Gmail: {n} non lette"))
                        .strong()
                        .size(12.0)
                        .color(c.accent),
                );
                for (from, subject) in v.web_mail.iter().take(3) {
                    let from = from.split('<').next().unwrap_or(from).trim();
                    ui.label(
                        RichText::new(format!("{from} - {subject}"))
                            .size(11.0)
                            .color(c.text_dim),
                    )
                    .on_hover_text(subject);
                }
            }
            None => {
                ui.label(
                    RichText::new("Apri Gmail per vedere le mail non lette")
                        .size(11.5)
                        .color(c.text_dim),
                );
            }
        }
        ui.add_space(6.0);
        for (name, url) in [
            ("Gmail", "https://mail.google.com"),
            ("Calendar", "https://calendar.google.com"),
            ("Drive", "https://drive.google.com"),
            ("Meet", "https://meet.google.com"),
            ("Tasks", "https://tasks.google.com/tasks/"),
        ] {
            ui.horizontal(|ui| {
                if ui
                    .add_sized(
                        [(ui.available_width() - 62.0).max(1.0), 22.0],
                        egui::Button::new(RichText::new(name).size(12.0).color(c.text)),
                    )
                    .clicked()
                {
                    actions.push(Action::Navigate {
                        input: url.to_string(),
                        new_tab: true,
                        split: false,
                    });
                }
                if ui
                    .add_sized(
                        [56.0, 22.0],
                        egui::Button::new(RichText::new("Affianca").size(10.5)),
                    )
                    .on_hover_text("Apri in vista divisa")
                    .clicked()
                {
                    actions.push(Action::Navigate {
                        input: url.to_string(),
                        new_tab: true,
                        split: true,
                    });
                }
            });
        }
    }

    fn hub_card(
        &mut self,
        ui: &mut egui::Ui,
        v: &GoogleView,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        Self::card(ui, c, |ui| {
            Self::card_title(ui, c, Glyph::Sparkle, "Google Hub");
            ui.add_space(6.0);
            if v.state != AccountState::Connected && v.web_signed_in {
                Self::web_hub(ui, v, c, actions);
                return;
            }
            if v.state != AccountState::Connected {
                ui.label(
                    RichText::new(match v.state {
                        AccountState::Reconnect => "Sessione scaduta o revocata.",
                        AccountState::Connecting => "Autorizzazione in corso nel browser.",
                        _ => "Nessun account Google collegato.",
                    })
                    .size(12.0)
                    .color(c.text_dim),
                );
                ui.add_space(4.0);
                if ui.button("Accedi con Google").clicked() {
                    actions.push(Action::Navigate {
                        input: "https://accounts.google.com".to_string(),
                        new_tab: true,
                        split: false,
                    });
                }
                return;
            }
            // selettore compatto Gmail · Calendar · Drive · Tasks
            let items = [
                (Section::Gmail, "Gmail"),
                (Section::Calendar, "Calendar"),
                (Section::Drive, "Drive"),
                (Section::Tasks, "Tasks"),
            ];
            let (sr, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::hover());
            ui.painter().rect_filled(sr, CornerRadius::same(7), c.bg);
            let w = sr.width() / items.len() as f32;
            for (i, (s, label)) in items.iter().enumerate() {
                let cell = Rect::from_min_size(
                    pos2(sr.left() + w * i as f32, sr.top()),
                    Vec2::new(w, sr.height()),
                )
                .shrink(2.0);
                let resp = ui.interact(cell, ui.scope_id().with(("hubsel", i)), Sense::click());
                let sel = self.section == *s;
                crate::a11y::choice(&resp, label, sel);
                if sel {
                    ui.painter()
                        .rect_filled(cell, CornerRadius::same(6), c.surface);
                    ui.painter().rect_stroke(
                        cell,
                        CornerRadius::same(6),
                        Stroke::new(1.0, c.border),
                        StrokeKind::Inside,
                    );
                } else if resp.hovered() {
                    ui.painter()
                        .rect_filled(cell, CornerRadius::same(6), c.surface_hover);
                }
                let text = if *s == Section::Gmail && v.unread > 0 {
                    format!("{label} {}", v.unread)
                } else {
                    label.to_string()
                };
                ui.painter().text(
                    cell.center(),
                    Align2::CENTER_CENTER,
                    text,
                    FontId::proportional(11.0),
                    if sel { c.accent } else { c.text_dim },
                );
                if resp.clicked() {
                    self.section = *s;
                }
            }
            ui.add_space(6.0);
            if let Some(e) = &v.error {
                ui.label(RichText::new(e).size(11.5).color(c.accent));
            }
            ui.scope(|ui| {
                ui.set_max_height(220.0);
                match self.section {
                    Section::Gmail => gmail(ui, v, c, actions),
                    Section::Calendar => calendar(ui, v, c, actions),
                    Section::Drive => self.drive(ui, v, c, actions),
                    Section::Tasks => self.tasks(ui, v, actions),
                }
            });
            ui.horizontal(|ui| {
                if ui.small_button("Aggiorna").clicked() {
                    actions.push(Action::GoogleRefresh);
                }
                ui.label(RichText::new(&v.email).size(10.5).color(c.text_dim));
            });
        });
    }

    fn quick_actions_card(
        &mut self,
        ui: &mut egui::Ui,
        c: &Colors,
        pc: &PanelCtx,
        actions: &mut Vec<Action>,
        cmd: &mut Option<PanelCmd>,
    ) {
        Self::card(ui, c, |ui| {
            ui.label(
                RichText::new("Azioni rapide")
                    .size(13.5)
                    .strong()
                    .color(c.text),
            );
            ui.add_space(4.0);
            let dark = format!("Dark mode sito · {}", pc.dark_label);
            let rows: [(Glyph, &str); 4] = [
                (Glyph::Pulse, "Iberna schede inattive"),
                (Glyph::Moon, &dark),
                (Glyph::Key, "Password salvate per questo sito"),
                (Glyph::Search, "Trova nella pagina"),
            ];
            for (i, (g, label)) in rows.iter().enumerate() {
                let (r, resp) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
                crate::a11y::button(&resp, label);
                if resp.hovered() {
                    ui.painter()
                        .rect_filled(r, CornerRadius::same(6), c.surface_hover);
                }
                glyphs::draw(
                    ui.painter(),
                    Rect::from_center_size(pos2(r.left() + 12.0, r.center().y), Vec2::splat(16.0)),
                    c.text_dim,
                    *g,
                );
                ui.painter()
                    .with_clip_rect(r.shrink2(Vec2::new(2.0, 0.0)))
                    .text(
                        pos2(r.left() + 28.0, r.center().y),
                        Align2::LEFT_CENTER,
                        label,
                        FontId::proportional(12.3),
                        c.text,
                    );
                if resp.clicked() {
                    match i {
                        0 => actions.push(Action::HibernateInactive),
                        1 => actions.push(Action::CycleDarkMode),
                        2 => actions.push(Action::OpenPage(crate::model::NativePage::Passwords)),
                        _ => *cmd = Some(PanelCmd::FindInPage),
                    }
                }
            }
        });
    }

    fn notes_card(
        &mut self,
        ui: &mut egui::Ui,
        v: &GoogleView,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        if self.note_seen_revision != v.note_revision {
            self.note_text.clone_from(&v.note);
            self.note_seen_revision = v.note_revision;
        }
        Self::card(ui, c, |ui| {
            let r = Self::card_title(ui, c, Glyph::Edit, "Appunti rapidi");
            let plus =
                Rect::from_center_size(pos2(r.right() - 10.0, r.center().y), Vec2::splat(22.0));
            let mut changed = false;
            if glyphs::button(
                ui,
                plus,
                "note_plus",
                Glyph::Plus,
                c.text_dim,
                c.surface_hover,
                None,
                "Nuovo appunto",
            ) {
                if !self.note_text.is_empty() && !self.note_text.ends_with('\n') {
                    self.note_text.push('\n');
                }
                self.note_text.push_str("TODO: ");
                changed = true;
            }
            ui.add_space(4.0);
            let resp = ui.add(
                TextEdit::multiline(&mut self.note_text)
                    .id_salt("rp_notes")
                    .frame(egui::Frame::NONE)
                    .hint_text("TODO: …")
                    .desired_rows(4)
                    .font(FontId::proportional(12.5))
                    .desired_width(f32::INFINITY),
            );
            if (resp.lost_focus() || changed) && self.note_text != v.note {
                actions.push(Action::NoteSave(self.note_text.clone()));
            }
        });
    }
}
