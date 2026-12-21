//! Dropdown dei suggerimenti della barra indirizzi e della Home: azione primaria, schede
//! aperte, segnalibri, cronologia, scorciatoie rapide e suggerimenti live (Google
//! Autocomplete, recuperati in background dall'app).

use crate::glyphs::{self, Glyph};
use crate::model::TabId;
use crate::omnibox;
use crate::pages::{BookmarkItem, HistoryItem};
use crate::theme::Palette as Colors;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Vec2, pos2};

pub const ROW_H: f32 = 34.0;
pub const MAX_ROWS: usize = 10;

#[derive(Debug, Clone, PartialEq)]
pub enum SugKind {
    /// "Cerca con X" / "Vai a URL".
    Primary,
    /// Scheda gia' aperta: "Passa alla scheda".
    Tab(TabId),
    Bookmark,
    History,
    Shortcut,
    Live,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sug {
    pub kind: SugKind,
    /// Testo principale.
    pub title: String,
    /// Secondario (url / host).
    pub sub: String,
    /// Cosa inserire/aprire: un URL oppure una query da risolvere.
    pub target: String,
    /// Testo da inserire con Tab.
    pub complete: String,
}

impl Sug {
    pub fn badge(&self) -> Option<&'static str> {
        match self.kind {
            SugKind::Tab(_) => Some("Passa alla scheda"),
            SugKind::Bookmark => Some("Segnalibro"),
            SugKind::Shortcut => Some("Scorciatoia"),
            _ => None,
        }
    }
}

/// Dati su cui costruire l'elenco.
pub struct Sources<'a> {
    pub tabs: &'a [(TabId, String, String)],
    pub bookmarks: &'a [BookmarkItem],
    pub history: &'a [HistoryItem],
    pub live: &'a [String],
    pub engine: &'a str,
    pub engine_custom: &'a str,
}

fn host_of(url: &str) -> &str {
    let rest = url.split("://").nth(1).unwrap_or(url);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

pub fn build(q: &str, src: &Sources) -> Vec<Sug> {
    let q = q.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<Sug> = Vec::new();
    let url = omnibox::resolve_with(q, src.engine, src.engine_custom);
    if omnibox::is_address(q) {
        out.push(Sug {
            kind: SugKind::Primary,
            title: format!("Vai a {q}"),
            sub: String::new(),
            target: url.clone(),
            complete: q.to_string(),
        });
    } else {
        let name = if src.engine == "custom" {
            "il motore personalizzato"
        } else {
            omnibox::engine_name(src.engine)
        };
        out.push(Sug {
            kind: SugKind::Primary,
            title: format!("Cerca con {name} — {q}"),
            sub: String::new(),
            target: url.clone(),
            complete: q.to_string(),
        });
    }

    let mut seen: Vec<String> = vec![url];
    let mut push = |out: &mut Vec<Sug>, s: Sug| {
        if seen.contains(&s.target) || out.len() >= MAX_ROWS {
            return;
        }
        seen.push(s.target.clone());
        out.push(s);
    };

    // schede aperte
    let mut tabs: Vec<(i32, &(TabId, String, String))> = src
        .tabs
        .iter()
        .filter(|t| t.2 != crate::model::NEWTAB_URL && t.2.starts_with("http"))
        .filter_map(|t| omnibox::fuzzy_score(q, &format!("{} {}", t.1, t.2)).map(|s| (s, t)))
        .collect();
    tabs.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, (id, title, url)) in tabs.into_iter().take(3) {
        push(
            &mut out,
            Sug {
                kind: SugKind::Tab(*id),
                title: if title.is_empty() {
                    host_of(url).into()
                } else {
                    title.clone()
                },
                sub: url.clone(),
                target: url.clone(),
                complete: url.clone(),
            },
        );
    }
    // segnalibri
    let mut bms: Vec<(i32, &BookmarkItem)> = src
        .bookmarks
        .iter()
        .filter(|b| b.url.is_some())
        .filter_map(|b| {
            omnibox::fuzzy_score(
                q,
                &format!("{} {}", b.title, b.url.as_deref().unwrap_or("")),
            )
            .map(|s| (s, b))
        })
        .collect();
    bms.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, b) in bms.into_iter().take(3) {
        let url = b.url.clone().unwrap_or_default();
        push(
            &mut out,
            Sug {
                kind: SugKind::Bookmark,
                title: if b.title.is_empty() {
                    host_of(&url).into()
                } else {
                    b.title.clone()
                },
                sub: url.clone(),
                target: url.clone(),
                complete: url,
            },
        );
    }
    // cronologia
    let mut hist: Vec<(i32, &HistoryItem)> = src
        .history
        .iter()
        .filter_map(|h| {
            omnibox::fuzzy_score(q, &format!("{} {}", h.title, h.url))
                .map(|s| (s + (h.visits.min(20) as i32), h))
        })
        .collect();
    hist.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, h) in hist.into_iter().take(4) {
        push(
            &mut out,
            Sug {
                kind: SugKind::History,
                title: if h.title.is_empty() {
                    host_of(&h.url).into()
                } else {
                    h.title.clone()
                },
                sub: h.url.clone(),
                target: h.url.clone(),
                complete: h.url.clone(),
            },
        );
    }
    // scorciatoie rapide
    let lq = q.to_ascii_lowercase();
    if !lq.contains(' ') {
        for (key, url) in omnibox::user_shortcuts() {
            if key.starts_with(&lq) {
                push(
                    &mut out,
                    Sug {
                        kind: SugKind::Shortcut,
                        title: format!("{key} (scorciatoia)"),
                        sub: url.clone(),
                        target: url.split("%s").next().unwrap_or(&url).to_string(),
                        complete: key.clone(),
                    },
                );
            }
        }
        for (key, name, home, _) in omnibox::SHORTCUTS.iter().filter(|s| s.0 != "g") {
            if key.starts_with(&lq) {
                push(
                    &mut out,
                    Sug {
                        kind: SugKind::Shortcut,
                        title: format!("{name} ({key})"),
                        sub: (*home).to_string(),
                        target: (*home).to_string(),
                        complete: (*key).to_string(),
                    },
                );
            }
        }
    }
    // suggerimenti live
    for l in src.live.iter().take(6) {
        if l.eq_ignore_ascii_case(q) {
            continue;
        }
        push(
            &mut out,
            Sug {
                kind: SugKind::Live,
                title: l.clone(),
                sub: String::new(),
                // i suggerimenti remoti sono solo query: mai interpretati come URL
                target: omnibox::search_url(l, src.engine, src.engine_custom),
                complete: l.clone(),
            },
        );
    }
    out.truncate(MAX_ROWS);
    out
}

/// Stato di un campo con dropdown (barra indirizzi o ricerca della Home).
#[derive(Debug)]
pub struct SuggUi {
    pub open: bool,
    /// Testo digitato dall'utente su cui sono costruiti i suggerimenti.
    pub typed: String,
    pub selected: Option<usize>,
    requested: String,
    last_edit: f64,
    pub rect: Rect,
}

impl Default for SuggUi {
    fn default() -> Self {
        Self {
            open: false,
            typed: String::new(),
            selected: None,
            requested: String::new(),
            last_edit: 0.0,
            rect: Rect::NOTHING,
        }
    }
}

/// Cosa chiedere al chiamante dopo i tasti.
#[derive(Debug, Default)]
pub struct KeyResult {
    /// Testo da inserire nel campo (frecce o Tab).
    pub fill: Option<String>,
}

pub const DEBOUNCE: f64 = 0.15;

/// True se il testo puo' essere inviato al servizio di suggerimenti: mai indirizzi, URL
/// incollati (con eventuali token), percorsi o email.
pub fn sendable_query(q: &str) -> bool {
    !omnibox::is_address(q) && !q.contains(['/', '\\', '@']) && !q.contains("://")
}

impl SuggUi {
    pub fn edited(&mut self, now: f64, text: &str) {
        self.open = true;
        self.typed = text.to_string();
        self.selected = None;
        self.last_edit = now;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.selected = None;
        self.typed.clear();
        self.requested.clear();
    }

    /// Debounce (150 ms) della richiesta dei suggerimenti live. Restituisce la query da
    /// richiedere in background, se e' il momento.
    pub fn pump(&mut self, ctx: &egui::Context, enabled: bool) -> Option<String> {
        if !self.open || !enabled {
            return None;
        }
        let q = self.typed.trim().to_string();
        if q.len() < 2 || q == self.requested || !sendable_query(&q) {
            return None;
        }
        let now = ctx.input(|i| i.time);
        let wait = DEBOUNCE - (now - self.last_edit);
        if wait <= 0.0 {
            self.requested = q.clone();
            Some(q)
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
            None
        }
    }

    /// Frecce, Tab. Va chiamato PRIMA del TextEdit (consuma i tasti). `n` = righe.
    pub fn keys(&mut self, ctx: &egui::Context, sugs: &[Sug]) -> KeyResult {
        let mut res = KeyResult::default();
        if !self.open || sugs.is_empty() {
            return res;
        }
        let n = sugs.len();
        let (down, up, tab) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Tab),
            )
        });
        if down {
            let s = self.selected.map_or(0, |s| (s + 1) % n);
            self.selected = Some(s);
            res.fill = Some(sugs[s].complete.clone());
        }
        if up {
            let s = self.selected.map_or(n - 1, |s| (s + n - 1) % n);
            self.selected = Some(s);
            res.fill = Some(sugs[s].complete.clone());
        }
        if tab {
            let s = self.selected.unwrap_or(0);
            let s = if self.selected.is_none() && n > 1 {
                1
            } else {
                s
            };
            res.fill = Some(sugs[s.min(n - 1)].complete.clone());
        }
        res
    }
}

fn kind_glyph(k: &SugKind) -> Glyph {
    match k {
        SugKind::Primary | SugKind::Live => Glyph::Search,
        SugKind::Tab(_) => Glyph::Window,
        SugKind::Bookmark => Glyph::Star,
        SugKind::History => Glyph::History,
        SugKind::Shortcut => Glyph::Sparkle,
    }
}

/// Risultato del disegno: indice scelto con il mouse e se Alt era premuto.
pub struct Picked {
    pub index: usize,
}

/// Disegna il dropdown sotto `anchor` (larghezza = quella dell'ancora, minimo 340). Restituisce
/// il rettangolo occupato e l'eventuale riga cliccata.
pub fn draw(
    ctx: &egui::Context,
    id: egui::Id,
    c: &Colors,
    anchor: Rect,
    sugs: &[Sug],
    selected: Option<usize>,
) -> (Rect, Option<Picked>) {
    let width = anchor.width().max(340.0);
    let pos: Pos2 = pos2(anchor.left(), anchor.bottom() + 6.0);
    let mut picked = None;
    let mut rect = Rect::NOTHING;
    let area = egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .fill(c.surface)
                .stroke(Stroke::new(1.0, c.border))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.set_width(width - 12.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (i, s) in sugs.iter().enumerate() {
                        let (r, resp) =
                            ui.allocate_exact_size(Vec2::new(width - 12.0, ROW_H), Sense::click());
                        let sel = selected == Some(i);
                        crate::a11y::choice(&resp, &s.title, sel);
                        let hv = ui.ctx().animate_bool_with_time(
                            id.with(("row", i)),
                            sel || resp.hovered(),
                            0.1,
                        );
                        if hv > 0.0 {
                            ui.painter().rect_filled(
                                r,
                                CornerRadius::same(8),
                                if sel {
                                    c.accent.gamma_multiply(0.18 * hv.max(0.01))
                                } else {
                                    c.surface_hover.gamma_multiply(hv)
                                },
                            );
                        }
                        let ic = Rect::from_center_size(
                            pos2(r.left() + 20.0, r.center().y),
                            Vec2::splat(18.0),
                        );
                        let icol = match s.kind {
                            SugKind::Primary => c.accent,
                            SugKind::Bookmark => Color32::from_rgb(0xF5, 0xA5, 0x24),
                            _ => c.text_dim,
                        };
                        glyphs::draw(ui.painter(), ic, icol, kind_glyph(&s.kind));
                        let badge_w = s.badge().map_or(0.0, |b| {
                            ui.painter()
                                .layout_no_wrap(b.into(), FontId::proportional(11.0), c.text_dim)
                                .size()
                                .x
                                + 18.0
                        });
                        let text_right = r.right() - 10.0 - badge_w;
                        let clip = Rect::from_min_max(
                            pos2(r.left() + 38.0, r.top()),
                            pos2(text_right, r.bottom()),
                        );
                        let p = ui.painter().with_clip_rect(clip);
                        let g =
                            p.layout_no_wrap(s.title.clone(), FontId::proportional(13.0), c.text);
                        let tw = g.size().x;
                        p.galley(
                            pos2(clip.left(), r.center().y - g.size().y / 2.0),
                            g,
                            c.text,
                        );
                        if !s.sub.is_empty() {
                            p.text(
                                pos2(clip.left() + tw + 10.0, r.center().y),
                                Align2::LEFT_CENTER,
                                &s.sub,
                                FontId::proportional(11.5),
                                c.text_dim,
                            );
                        }
                        if let Some(b) = s.badge() {
                            let g = ui.painter().layout_no_wrap(
                                b.into(),
                                FontId::proportional(11.0),
                                c.accent,
                            );
                            let br = Rect::from_center_size(
                                pos2(r.right() - 10.0 - badge_w / 2.0, r.center().y),
                                Vec2::new(badge_w, 20.0),
                            );
                            ui.painter().rect_filled(
                                br,
                                CornerRadius::same(10),
                                c.accent.gamma_multiply(0.14),
                            );
                            ui.painter().galley(
                                pos2(
                                    br.center().x - g.size().x / 2.0,
                                    br.center().y - g.size().y / 2.0,
                                ),
                                g,
                                c.accent,
                            );
                        }
                        if resp.clicked() {
                            picked = Some(Picked { index: i });
                        }
                    }
                });
        });
    rect = rect.union(area.response.rect);
    (rect, picked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_secrets_are_never_sent_for_suggestions() {
        for q in [
            "https://x.com/reset?token=abc",
            "intranet.local",
            "192.168.1.10",
            "localhost:3000",
            "mario@example.com",
            "C:\\Users\\me",
            "file:///c:/x",
            "a/b",
        ] {
            assert!(!sendable_query(q), "{q}");
        }
        for q in ["meteo lugano", "rust egui", "ricetta pizza"] {
            assert!(sendable_query(q), "{q}");
        }
    }

    fn src<'a>(
        tabs: &'a [(TabId, String, String)],
        bm: &'a [BookmarkItem],
        h: &'a [HistoryItem],
        live: &'a [String],
    ) -> Sources<'a> {
        Sources {
            tabs,
            bookmarks: bm,
            history: h,
            live,
            engine: "duckduckgo",
            engine_custom: "",
        }
    }

    #[test]
    fn primary_search_and_address() {
        let s = build("rust lang", &src(&[], &[], &[], &[]));
        assert_eq!(s[0].kind, SugKind::Primary);
        assert!(s[0].title.starts_with("Cerca con DuckDuckGo"));
        assert!(
            s[0].target
                .starts_with("https://duckduckgo.com/?q=rust+lang")
        );
        let s = build("example.com", &src(&[], &[], &[], &[]));
        assert_eq!(s[0].title, "Vai a example.com");
        assert!(build("  ", &src(&[], &[], &[], &[])).is_empty());
    }

    #[test]
    fn sections_in_order_without_duplicates() {
        let tabs = vec![(
            7,
            "Rust blog".to_string(),
            "https://blog.rust-lang.org/".to_string(),
        )];
        let bm = vec![BookmarkItem {
            id: "1".into(),
            parent: None,
            title: "Rust book".into(),
            url: Some("https://doc.rust-lang.org/book/".into()),
        }];
        let h = vec![
            HistoryItem {
                id: 1,
                title: "Rust playground".into(),
                url: "https://play.rust-lang.org/".into(),
                last_visit_ms: 0,
                visits: 3,
            },
            HistoryItem {
                id: 2,
                title: "Rust blog".into(),
                url: "https://blog.rust-lang.org/".into(),
                last_visit_ms: 0,
                visits: 9,
            },
        ];
        let live = vec!["rust analyzer".to_string()];
        let s = build("rust", &src(&tabs, &bm, &h, &live));
        let kinds: Vec<_> = s.iter().map(|x| x.kind.clone()).collect();
        assert_eq!(kinds[0], SugKind::Primary);
        assert_eq!(kinds[1], SugKind::Tab(7));
        assert_eq!(kinds[2], SugKind::Bookmark);
        assert_eq!(kinds[3], SugKind::History);
        assert_eq!(kinds.iter().filter(|k| **k == SugKind::History).count(), 1);
        assert_eq!(*kinds.last().unwrap(), SugKind::Live);
    }

    #[test]
    fn shortcuts_match_prefix() {
        let s = build("you", &src(&[], &[], &[], &[]));
        // la voce primaria risolve gia' la scorciatoia: nessun duplicato
        assert!(s.iter().any(|x| x.target.contains("youtube")));
        let s = build("ma", &src(&[], &[], &[], &[]));
        assert!(s.iter().any(|x| x.complete == "maps"));
    }
}
