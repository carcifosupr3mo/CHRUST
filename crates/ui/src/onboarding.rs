//! Benvenuto guidato al primo avvio: importa dati, aspetto, notifiche/avvio, account Google.
//! Stile del dialogo modale di `dialogo-chiusura-finestra.png` (card 16 px, icona in cerchio
//! tinto, primario blu pieno, secondario grigio). Ogni passo e' saltabile.

use crate::actions::Action;
use crate::glyphs::{self, Glyph};
use crate::model::{Model, TabLayout, ThemeMode};
use crate::pages::ImportSource;
use crate::password_setup::{Setup, SetupView};
use crate::theme::Palette as Colors;
use crate::widgets;
use common::settings::Settings;
use egui::{Align2, Color32, CornerRadius, Rect, RichText, Sense, Stroke, Vec2, pos2};

const STEPS: usize = 6;
/// "Vuoi importare le tue password?"
const PASSWORDS: usize = 1;
const WIDTH: f32 = 560.0;

#[derive(Debug, Default)]
pub struct Onboarding {
    pub open: bool,
    step: usize,
    /// Fonti gia' importate in questa sessione (per mostrare la spunta).
    imported: Vec<String>,
    passwords: Setup,
    /// Aperto dalle Impostazioni, solo per le password.
    alone: bool,
}

/// Effetti sul tema da riportare nello `ShellOutput`.
#[derive(Debug, Default)]
pub struct OnboardingResult {
    pub theme_reset: bool,
    pub prefs_changed: bool,
}

fn set(key: &str, value: impl Into<String>) -> Action {
    Action::SettingsSet {
        key: key.into(),
        value: value.into(),
    }
}

impl Onboarding {
    pub fn step(&self) -> usize {
        self.step
    }

    /// Solo self-test: apre il benvenuto al passo indicato (`None` = chiuso).
    pub fn debug_open(&mut self, step: Option<usize>) {
        self.open = step.is_some();
        self.step = step.unwrap_or(0).min(STEPS - 1);
    }

    /// Dalle Impostazioni: solo la domanda sulle password.
    pub fn open_passwords(&mut self) {
        self.passwords = Setup::default();
        (self.open, self.alone, self.step) = (true, true, PASSWORDS);
    }

    /// Solo self-test: la domanda sulle password a un certo punto.
    pub fn debug_passwords(&mut self, in_chrust: bool, source: Option<usize>) {
        self.open_passwords();
        self.passwords.debug_choose(in_chrust, source);
    }

    fn finish(&mut self, actions: &mut Vec<Action>) {
        self.open = false;
        self.passwords.forget();
        if std::mem::take(&mut self.alone) {
            return;
        }
        actions.push(set("onboarded", "true"));
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        c: &Colors,
        model: &mut Model,
        st: &Settings,
        data: (&[ImportSource], &SetupView),
        actions: &mut Vec<Action>,
    ) -> OnboardingResult {
        let mut res = OnboardingResult::default();
        if !self.open {
            return res;
        }
        let screen = ctx.content_rect();
        // velo che blocca i clic sotto il dialogo
        egui::Area::new(egui::Id::NULL.with("onboarding_veil"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.set_clip_rect(screen);
                let (r, _) = ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
                ui.painter().with_clip_rect(screen).rect_filled(
                    r.union(screen),
                    CornerRadius::ZERO,
                    Color32::from_black_alpha(if c.dark { 150 } else { 90 }),
                );
            });
        egui::Area::new(egui::Id::NULL.with("onboarding_card"))
            .order(egui::Order::Tooltip)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(c.surface)
                    .stroke(Stroke::new(1.0, c.border))
                    .corner_radius(CornerRadius::same(16))
                    .shadow(egui::Shadow {
                        offset: [0, 12],
                        blur: 40,
                        spread: 0,
                        color: Color32::from_black_alpha(if c.dark { 120 } else { 40 }),
                    })
                    .inner_margin(egui::Margin::symmetric(28, 24))
                    .show(ui, |ui| {
                        ui.set_width(WIDTH);
                        self.body(ui, c, model, st, data, actions, &mut res);
                        ui.add_space(18.0);
                        self.footer(ui, c, actions);
                    });
            });
        res
    }

    fn header(ui: &mut egui::Ui, c: &Colors, glyph: Glyph, title: &str, text: &str) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(52.0), Sense::hover());
            ui.painter()
                .circle_filled(r.center(), 26.0, c.accent.gamma_multiply(0.14));
            glyphs::draw(
                ui.painter(),
                Rect::from_center_size(r.center(), Vec2::splat(24.0)),
                c.accent,
                glyph,
            );
            ui.add_space(14.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(title).size(20.0).strong().color(c.text));
                ui.add_space(2.0);
                ui.label(RichText::new(text).size(13.5).color(c.text_dim));
            });
        });
        ui.add_space(16.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn body(
        &mut self,
        ui: &mut egui::Ui,
        c: &Colors,
        model: &mut Model,
        st: &Settings,
        (sources, passwords): (&[ImportSource], &SetupView),
        actions: &mut Vec<Action>,
        res: &mut OnboardingResult,
    ) {
        match self.step {
            0 => {
                Self::header(
                    ui,
                    c,
                    Glyph::Sparkle,
                    "Benvenuto in Chrust",
                    "Veloce, leggero e con le chat sempre attive. Bastano 30 secondi per prepararlo come piace a te.",
                );
                for (g, t) in [
                    (
                        Glyph::Download,
                        "Porta password, segnalibri e cronologia dal browser di prima",
                    ),
                    (
                        Glyph::Moon,
                        "Scegli tema chiaro o scuro e la posizione delle schede",
                    ),
                    (
                        Glyph::Bolt,
                        "Notifiche di WhatsApp, Telegram e Gmail anche a finestra chiusa",
                    ),
                    (Glyph::User, "Accedi a Google come su Chrome"),
                ] {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                        glyphs::draw(ui.painter(), r, c.text_dim, g);
                        ui.add_space(6.0);
                        ui.label(RichText::new(t).size(13.0).color(c.text));
                    });
                    ui.add_space(4.0);
                }
            }
            PASSWORDS => {
                Self::header(
                    ui,
                    c,
                    Glyph::Key,
                    "Vuoi importare le tue password?",
                    "Scegli dove tenerle e da dove prenderle. Chrust non legge gli archivi degli altri browser.",
                );
                if self.passwords.show(ui, c, passwords, actions) {
                    if self.alone {
                        self.finish(actions);
                    } else {
                        self.step += 1;
                    }
                }
            }
            2 => {
                Self::header(
                    ui,
                    c,
                    Glyph::Download,
                    "Porta i tuoi dati",
                    "Segnalibri e cronologia dal browser che usi oggi. Puoi farlo anche dopo da Impostazioni.",
                );
                if sources.is_empty() {
                    ui.label(
                        RichText::new("Nessun profilo Chrome o Edge trovato su questo PC.")
                            .size(13.0)
                            .color(c.text_dim),
                    );
                }
                for s in sources {
                    let key = format!("{}|{}", s.browser, s.profile_dir);
                    let done = self.imported.contains(&key);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&s.label).size(13.5).color(c.text));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if done {
                                widgets::badge(
                                    ui,
                                    "Importato",
                                    c.ok(),
                                    c.ok().gamma_multiply(0.18),
                                );
                            } else if widgets::secondary_button(ui, c, "Importa").clicked() {
                                actions.push(Action::ImportBrowser {
                                    browser: s.browser.clone(),
                                    profile_dir: s.profile_dir.clone(),
                                    bookmarks: true,
                                    history: true,
                                });
                                self.imported.push(key.clone());
                            }
                        });
                    });
                    ui.add_space(4.0);
                }
            }
            3 => {
                Self::header(
                    ui,
                    c,
                    Glyph::Moon,
                    "Scegli l'aspetto",
                    "Lo cambi quando vuoi dal pulsante Aspetto nelle Impostazioni.",
                );
                widgets::section_label(ui, c, "TEMA");
                let cur = match model.theme {
                    ThemeMode::System => "system",
                    ThemeMode::Light => "light",
                    ThemeMode::Dark => "dark",
                };
                if let Some(v) = widgets::segmented(
                    ui,
                    c,
                    "onb_theme",
                    &[
                        ("system", "Come Windows"),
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
                    res.theme_reset = true;
                    res.prefs_changed = true;
                    actions.push(set("theme_preset", ""));
                }
                ui.add_space(12.0);
                widgets::section_label(ui, c, "SCHEDE");
                let lay = if model.layout == TabLayout::Vertical {
                    "v"
                } else {
                    "h"
                };
                if let Some(v) = widgets::segmented(
                    ui,
                    c,
                    "onb_layout",
                    &[("h", "In alto, come Chrome"), ("v", "Di lato, verticali")],
                    lay,
                ) {
                    model.layout = if v == "v" {
                        TabLayout::Vertical
                    } else {
                        TabLayout::Horizontal
                    };
                    res.prefs_changed = true;
                }
            }
            4 => {
                Self::header(
                    ui,
                    c,
                    Glyph::Bolt,
                    "Notifiche e avvio",
                    "Come un'app di messaggi: chiudi la finestra e i messaggi continuano ad arrivare.",
                );
                if let Some(x) = widgets::toggle_row(
                    ui,
                    c,
                    "onb_notifications",
                    "Notifiche di sistema",
                    Some("Messaggi di WhatsApp, Telegram, Gmail... in basso a destra"),
                    st.notifications,
                ) {
                    actions.push(set("notifications", x.to_string()));
                }
                if let Some(x) = widgets::toggle_row(
                    ui,
                    c,
                    "onb_tray",
                    "Resta attivo nell'area di notifica",
                    Some("La X nasconde la finestra; per uscire usa menu > Esci"),
                    st.close_to_tray,
                ) {
                    actions.push(set("close_to_tray", x.to_string()));
                }
                if let Some(x) = widgets::toggle_row(
                    ui,
                    c,
                    "onb_autostart",
                    "Avvia con Windows",
                    Some("Parte nascosto all'accesso, pronto per le notifiche"),
                    st.start_with_windows,
                ) {
                    actions.push(set("start_with_windows", x.to_string()));
                }
                ui.add_space(6.0);
                if widgets::secondary_button(ui, c, "Imposta come browser predefinito").clicked() {
                    actions.push(Action::cmd("set_default_browser", ""));
                }
            }
            _ => {
                Self::header(
                    ui,
                    c,
                    Glyph::User,
                    "Accedi a Google",
                    "Entra con il tuo account come su Chrome: Gmail, YouTube e Drive restano collegati. Nessuna configurazione.",
                );
                if widgets::primary_button(ui, c, "Accedi con Google").clicked() {
                    actions.push(Action::Navigate {
                        input: "https://accounts.google.com".into(),
                        new_tab: true,
                        split: false,
                    });
                    self.finish(actions);
                }
            }
        }
    }

    fn footer(&mut self, ui: &mut egui::Ui, c: &Colors, actions: &mut Vec<Action>) {
        if self.alone {
            let close = ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                widgets::secondary_button(ui, c, "Chiudi").clicked()
            });
            if close.inner || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.finish(actions);
            }
            return;
        }
        ui.horizontal(|ui| {
            // indicatore passi
            let (r, _) =
                ui.allocate_exact_size(Vec2::new(STEPS as f32 * 14.0, 28.0), Sense::hover());
            for i in 0..STEPS {
                let ctr = pos2(r.left() + 5.0 + i as f32 * 14.0, r.center().y);
                let on = i == self.step;
                ui.painter().circle_filled(
                    ctr,
                    if on { 4.0 } else { 3.0 },
                    if on { c.accent } else { c.border },
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let last = self.step + 1 >= STEPS;
                let next = if last {
                    "Inizia a navigare"
                } else if self.step == 0 {
                    "Iniziamo"
                } else {
                    "Avanti"
                };
                if widgets::primary_button(ui, c, next).clicked() {
                    if last {
                        self.finish(actions);
                    } else {
                        self.step += 1;
                        self.passwords.forget();
                    }
                }
                if self.step > 0 && widgets::secondary_button(ui, c, "Indietro").clicked() {
                    self.step -= 1;
                }
                if !last {
                    let skip = ui.add(
                        egui::Label::new(RichText::new("Salta").size(12.5).color(c.text_dim))
                            .sense(Sense::click()),
                    );
                    if skip
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.finish(actions);
                    }
                }
            });
        });
        // Invio = avanti, Esc = salta
        let (enter, esc) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::Enter),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if esc {
            self.finish(actions);
        } else if enter && !ui.ctx().egui_wants_keyboard_input() {
            if self.step + 1 >= STEPS {
                self.finish(actions);
            } else {
                self.step += 1;
            }
        }
    }
}
