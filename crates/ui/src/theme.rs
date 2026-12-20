use crate::model::ThemeMode;
use egui::{Color32, CornerRadius, Shadow, Stroke};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub bg: Color32,
    pub surface: Color32,
    pub surface_hover: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub accent: Color32,
    pub border: Color32,
    pub tab_active: Color32,
    pub tab_inactive: Color32,
    pub dark: bool,
}

pub const LIGHT: Palette = Palette {
    bg: Color32::from_rgb(0xF4, 0xF5, 0xF7),
    surface: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    surface_hover: Color32::from_rgb(0xE6, 0xEA, 0xF2),
    text: Color32::from_rgb(0x18, 0x1C, 0x24),
    text_dim: Color32::from_rgb(0x5F, 0x67, 0x75),
    accent: Color32::from_rgb(0x22, 0x59, 0xDE),
    border: Color32::from_rgb(0xDF, 0xE3, 0xEA),
    tab_active: Color32::from_rgb(0xE6, 0xEA, 0xF2),
    tab_inactive: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    dark: false,
};

pub const DARK: Palette = Palette {
    bg: Color32::from_rgb(0x12, 0x15, 0x1C),
    surface: Color32::from_rgb(0x18, 0x1C, 0x24),
    surface_hover: Color32::from_rgb(0x23, 0x2A, 0x38),
    text: Color32::from_rgb(0xE6, 0xEA, 0xF2),
    text_dim: Color32::from_rgb(0x8B, 0x94, 0xA5),
    accent: Color32::from_rgb(0x60, 0xA5, 0xFA),
    border: Color32::from_rgb(0x2A, 0x31, 0x40),
    tab_active: Color32::from_rgb(0x23, 0x2A, 0x38),
    tab_inactive: Color32::from_rgb(0x1E, 0x23, 0x2D),
    dark: true,
};

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Preset completi: (id, nome).
pub const PRESETS: [(&str, &str); 6] = [
    ("chrust-light", "Chrust Chiaro"),
    ("chrust-dark", "Chrust Scuro"),
    ("nord", "Ardesia Nord"),
    ("oled", "Notte OLED"),
    ("sand", "Sabbia Chiaro"),
    ("custom", "Personalizzato"),
];

/// Palette di un preset; `custom` non ne ha una propria.
pub fn preset(id: &str) -> Option<Palette> {
    Some(match id {
        "chrust-light" => LIGHT,
        "chrust-dark" => DARK,
        "nord" => Palette {
            bg: rgb(0x2B2F3A),
            surface: rgb(0x343A47),
            surface_hover: rgb(0x414959),
            text: rgb(0xE5E9F0),
            text_dim: rgb(0xB8C0CE),
            accent: rgb(0x88C0D0),
            border: rgb(0x4A5265),
            tab_active: rgb(0x414959),
            tab_inactive: rgb(0x2F3541),
            dark: true,
        },
        "oled" => Palette {
            bg: rgb(0x000000),
            surface: rgb(0x0B0B0D),
            surface_hover: rgb(0x1A1B20),
            text: rgb(0xF1F3F7),
            text_dim: rgb(0x8A8F9C),
            accent: rgb(0x7CB7FF),
            border: rgb(0x23252B),
            tab_active: rgb(0x1A1B20),
            tab_inactive: rgb(0x101114),
            dark: true,
        },
        "sand" => Palette {
            bg: rgb(0xF3EEE4),
            surface: rgb(0xFFFCF6),
            surface_hover: rgb(0xEBE3D3),
            text: rgb(0x2B2620),
            text_dim: rgb(0x6A6055),
            accent: rgb(0xA0480A),
            border: rgb(0xE0D6C3),
            tab_active: rgb(0xEBE3D3),
            tab_inactive: rgb(0xFFFCF6),
            dark: false,
        },
        _ => return None,
    })
}

pub fn hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

pub fn parse_hex(s: &str) -> Option<Color32> {
    let s = s.trim().strip_prefix('#')?;
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

pub fn field_label(key: &str) -> &'static str {
    match key {
        "bg" => "Cornice",
        "surface" => "Barre e pannelli",
        "surface_hover" => "Hover",
        "text" => "Testo",
        "text_dim" => "Testo secondario",
        "accent" => "Accento",
        "border" => "Bordi",
        "tab_active" => "Riga selezionata",
        "tab_inactive" => "Campi e barra URL",
        _ => "Colore",
    }
}

impl Palette {
    /// Verde di stato ("connessione protetta", "Attivo", "completato"):
    /// contrasto >= 4,5:1 su tutte le superfici dei preset.
    pub fn ok(&self) -> Color32 {
        if self.dark {
            Color32::from_rgb(0x4A, 0xDE, 0x80)
        } else {
            Color32::from_rgb(0x16, 0x65, 0x34)
        }
    }

    /// Rosso per errori e azioni distruttive.
    pub fn danger(&self) -> Color32 {
        if self.dark {
            Color32::from_rgb(0xFC, 0xA5, 0xA5)
        } else {
            Color32::from_rgb(0xB9, 0x1C, 0x1C)
        }
    }

    /// Ambra per avvisi.
    pub fn warning(&self) -> Color32 {
        if self.dark {
            Color32::from_rgb(0xFB, 0xBF, 0x24)
        } else {
            Color32::from_rgb(0x92, 0x40, 0x0E)
        }
    }

    /// (sfondo, testo) della pillola contatore AdBlock.
    pub fn badge(&self) -> (Color32, Color32) {
        let bg = if self.dark {
            Color32::from_rgb(0x3A, 0x22, 0x29)
        } else {
            Color32::from_rgb(0xFD, 0xE8, 0xE8)
        };
        (bg, self.danger())
    }

    pub fn fields_mut(&mut self) -> [(&'static str, &mut Color32); 9] {
        [
            ("bg", &mut self.bg),
            ("surface", &mut self.surface),
            ("surface_hover", &mut self.surface_hover),
            ("text", &mut self.text),
            ("text_dim", &mut self.text_dim),
            ("accent", &mut self.accent),
            ("border", &mut self.border),
            ("tab_active", &mut self.tab_active),
            ("tab_inactive", &mut self.tab_inactive),
        ]
    }

    pub fn to_toml(&self) -> String {
        let mut p = *self;
        let mut out = format!("dark = {}\n", self.dark);
        for (k, v) in p.fields_mut() {
            out.push_str(&format!("{k} = \"{}\"\n", hex(*v)));
        }
        out
    }

    /// Chiavi mancanti: valori della palette chiara o scura di base.
    pub fn from_toml(text: &str) -> Result<Palette, String> {
        let t: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
        let dark = t.get("dark").and_then(|v| v.as_bool()).unwrap_or(false);
        let mut p = if dark { DARK } else { LIGHT };
        for (k, v) in p.fields_mut() {
            if let Some(val) = t.get(k) {
                let s = val
                    .as_str()
                    .ok_or_else(|| format!("{k}: atteso un testo"))?;
                *v = parse_hex(s)
                    .ok_or_else(|| format!("{k}: colore non valido '{s}' (#RRGGBB)"))?;
            }
        }
        Ok(p)
    }

    /// Sostituisce l'accento con quello di Windows, schiarendolo o scurendolo
    /// finché ha contrasto sufficiente sulle superfici.
    pub fn with_accent(mut self, accent: Color32) -> Self {
        let toward = if self.dark {
            Color32::WHITE
        } else {
            Color32::BLACK
        };
        let mut c = accent;
        for _ in 0..20 {
            if contrast(c, self.surface) >= 4.5 && contrast(c, self.bg) >= 3.0 {
                break;
            }
            c = c.lerp_to_gamma(toward, 0.1);
        }
        self.accent = c;
        self
    }
}

pub fn palette(mode: ThemeMode, system_dark: bool) -> Palette {
    match mode {
        ThemeMode::Light => LIGHT,
        ThemeMode::Dark => DARK,
        ThemeMode::System if system_dark => DARK,
        ThemeMode::System => LIGHT,
    }
}

pub fn apply(ctx: &egui::Context, p: &Palette, radius: u8) {
    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = egui::vec2(4.0, 3.0);
    style.spacing.button_padding = egui::vec2(6.0, 2.0);
    style.spacing.window_margin = egui::Margin::same(6);
    style.spacing.interact_size.y = 22.0;
    style.spacing.scroll.floating = false;
    style.spacing.scroll.bar_width = 7.0;
    style.spacing.scroll.handle_min_length = 28.0;
    style.spacing.scroll.bar_inner_margin = 2.0;
    style.spacing.scroll.bar_outer_margin = 2.0;

    let mut v = if p.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    let r = CornerRadius::same(radius.min(16));
    v.panel_fill = p.bg;
    v.window_fill = p.surface;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = r;
    v.menu_corner_radius = r;
    v.popup_shadow = Shadow::NONE;
    v.window_shadow = Shadow::NONE;
    v.extreme_bg_color = p.bg;
    v.faint_bg_color = p.surface_hover;
    v.override_text_color = Some(p.text);
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p.accent.gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0, p.accent);

    v.widgets.noninteractive.bg_fill = p.surface;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.noninteractive.corner_radius = r;
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
    ] {
        w.corner_radius = r;
    }
    v.widgets.inactive.bg_fill = p.border;
    v.widgets.inactive.weak_bg_fill = p.surface_hover;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.hovered.bg_fill = p.surface_hover;
    v.widgets.hovered.weak_bg_fill = p.surface_hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.active.bg_fill = p.surface_hover;
    v.widgets.active.weak_bg_fill = p.surface_hover;
    v.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);

    use egui::{FontFamily, FontId, TextStyle};
    style.text_styles = [
        (
            TextStyle::Small,
            FontId::new(11.0, FontFamily::Proportional),
        ),
        (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
        (
            TextStyle::Button,
            FontId::new(13.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Heading,
            FontId::new(15.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Monospace,
            FontId::new(12.5, FontFamily::Monospace),
        ),
    ]
    .into();

    style.visuals = v;
    ctx.set_global_style(style);
}

pub fn contrast(a: Color32, b: Color32) -> f32 {
    fn lum(c: Color32) -> f32 {
        let f = |v: u8| {
            let s = v as f32 / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }
    let (la, lb) = (lum(a), lum(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_palettes_meet_wcag_aa() {
        for p in [LIGHT, DARK] {
            assert!(contrast(p.text, p.bg) >= 4.5);
            assert!(contrast(p.text, p.surface) >= 4.5);
            assert!(contrast(p.text_dim, p.surface) >= 4.5);
            assert!(contrast(p.accent, p.surface) >= 4.5);
        }
    }

    /// Ogni colore usato come testo, in ogni preset, ha contrasto WCAG AA
    /// (4,5:1) su ogni superficie su cui puo' comparire.
    #[test]
    fn every_preset_text_meets_wcag_aa() {
        for (id, _) in PRESETS {
            let Some(p) = preset(id) else { continue };
            let (badge_bg, badge_fg) = p.badge();
            assert!(contrast(badge_fg, badge_bg) >= 4.5, "{id} badge");
            let bgs = [
                p.bg,
                p.surface,
                p.surface_hover,
                p.tab_active,
                p.tab_inactive,
            ];
            let fgs = [
                ("text", p.text),
                ("text_dim", p.text_dim),
                ("accent", p.accent),
                ("ok", p.ok()),
                ("danger", p.danger()),
                ("warning", p.warning()),
            ];
            for (name, fg) in fgs {
                for bg in bgs {
                    let r = contrast(fg, bg);
                    assert!(r >= 4.5, "{id} {name} su {}: {r:.2}", hex(bg));
                }
            }
        }
    }

    #[test]
    fn system_accent_is_adjusted_for_contrast() {
        let pale = Color32::from_rgb(0xFF, 0xEB, 0x3B);
        let p = LIGHT.with_accent(pale);
        assert!(contrast(p.accent, p.surface) >= 4.5);
        let dark_on_dark = Color32::from_rgb(0x10, 0x10, 0x40);
        let p = DARK.with_accent(dark_on_dark);
        assert!(contrast(p.accent, p.surface) >= 4.5);
    }

    #[test]
    fn toml_roundtrip_and_errors() {
        for p in [LIGHT, DARK] {
            let back = Palette::from_toml(&p.to_toml()).unwrap();
            assert_eq!(back, p);
        }
        assert!(Palette::from_toml("bg = \"red\"").is_err());
        assert!(Palette::from_toml("dark = [[[").is_err());
        assert_eq!(Palette::from_toml("dark = true").unwrap().bg, DARK.bg);
    }

    #[test]
    fn system_follows_os() {
        assert!(palette(ThemeMode::System, true).dark);
        assert!(!palette(ThemeMode::System, false).dark);
        assert!(!palette(ThemeMode::Light, true).dark);
    }
}
