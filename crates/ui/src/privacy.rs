//! Schermata di privacy (Ctrl+Maiusc+Spazio+P): copre tutta la finestra, a schermo intero, con un
//! occhio sospettoso al centro che scruta tutto lo schermo. E' una tenda contro gli sguardi, non un blocco di
//! sicurezza: la stessa combinazione la toglie, senza password.

use crate::model::TabId;
use egui::{Color32, Pos2, Rect, Stroke, Vec2, pos2, vec2};
use std::time::{Duration, Instant};

/// Il gesto che blocca non puo' anche sbloccare: tasti tenuti giu' mentre il focus passa dalla
/// pagina alla finestra arrivano una seconda volta.
const REARM: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct Privacy {
    since: Option<Instant>,
    toggled: Option<Instant>,
    /// Riquadri a schermo al momento del blocco: le loro schede restano in uso, solo nascoste.
    pub(crate) panes: Vec<(TabId, Rect)>,
}

impl Privacy {
    pub fn locked(&self) -> bool {
        self.since.is_some()
    }

    pub fn toggle(&mut self) {
        let now = Instant::now();
        if self.toggled.is_some_and(|t| now - t < REARM) {
            return;
        }
        self.toggled = Some(now);
        self.since = if self.locked() { None } else { Some(now) };
    }

    pub(crate) fn show(&self, ui: &mut egui::Ui, iris: Color32) {
        let t = self.since.map_or(0.0, |s| s.elapsed().as_secs_f32());
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BACKGROUND))
            .show(ui, |ui| paint(ui, t, iris));
        ui.ctx().request_repaint_after(next_change(t));
    }
}

const BACKGROUND: Color32 = Color32::from_rgb(0x0B, 0x0F, 0x17);
const SCLERA: Color32 = Color32::from_rgb(0xF1, 0xF4, 0xF9);
const LID: Color32 = Color32::from_rgb(0x33, 0x40, 0x57);
const LASH: Color32 = Color32::from_rgb(0x8A, 0x9A, 0xB5);
const TEXT: Color32 = Color32::from_rgb(0xE8, 0xEC, 0xF4);

/// Uno sguardo: dove (da -1 a 1, dal centro ai bordi dello schermo), in quanti secondi ci arriva,
/// quanti ci resta e quanto sono aperte le palpebre (0 chiuse, 1 spalancate).
struct Glance {
    to: Vec2,
    travel: f32,
    hold: f32,
    open: f32,
    blink: bool,
}

const fn glance(x: f32, y: f32, travel: f32, hold: f32, open: f32) -> Glance {
    Glance {
        to: vec2(x, y),
        travel,
        hold,
        open,
        blink: false,
    }
}

const fn blinking(g: Glance) -> Glance {
    Glance { blink: true, ..g }
}

/// Il giro dello sguardo: ora scorre piano da un bordo all'altro, ora scatta, ogni tanto fissa
/// chi ha davanti stringendo le palpebre.
const GLANCES: [Glance; 14] = [
    glance(0.0, 0.0, 0.3, 0.9, 0.36),
    glance(-1.0, -0.8, 0.18, 0.5, 0.5),
    glance(1.0, -1.0, 1.5, 0.4, 0.5),
    glance(1.0, 0.9, 0.9, 0.5, 0.46),
    blinking(glance(0.0, 0.0, 0.3, 1.0, 0.3)),
    glance(-1.0, 0.0, 0.14, 0.45, 0.4),
    glance(1.0, 0.0, 0.16, 0.6, 0.4),
    glance(0.0, 1.0, 0.7, 0.3, 0.5),
    glance(-1.0, 1.0, 0.8, 0.4, 0.46),
    glance(-1.0, -1.0, 0.9, 0.4, 0.5),
    blinking(glance(0.0, 0.0, 0.3, 1.2, 0.28)),
    glance(0.0, -1.0, 0.2, 0.5, 0.56),
    glance(1.0, 0.3, 0.25, 0.5, 0.4),
    glance(-1.0, 0.3, 1.4, 0.6, 0.38),
];

#[derive(Debug, Clone, Copy, PartialEq)]
struct Pose {
    look: Vec2,
    open: f32,
}

fn tour() -> f32 {
    GLANCES.iter().map(|g| g.travel + g.hold).sum()
}

/// Sguardo in corso dopo `t` secondi e da quanto e' cominciato.
fn current(t: f32) -> (usize, f32) {
    let mut h = t % tour();
    for (i, g) in GLANCES.iter().enumerate() {
        if h < g.travel + g.hold {
            return (i, h);
        }
        h -= g.travel + g.hold;
    }
    (0, 0.0)
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let k = ((x - from) / (to - from)).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

fn pose(t: f32) -> Pose {
    let (i, h) = current(t);
    let g = &GLANCES[i];
    let from = &GLANCES[(i + GLANCES.len() - 1) % GLANCES.len()];
    let k = smooth(0.0, g.travel, h);
    let mut open = from.open + (g.open - from.open) * k;
    if g.blink {
        let half = g.travel / 2.0;
        open *= 1.0 - smooth(0.0, half, h) * (1.0 - smooth(half, g.travel, h));
    }
    Pose {
        look: from.to + (g.to - from.to) * k,
        open,
    }
}

/// Tra quanto serve il prossimo fotogramma: subito se l'occhio si muove, altrimenti quando
/// riparte.
fn next_change(t: f32) -> Duration {
    let (i, h) = current(t);
    let g = &GLANCES[i];
    if h < g.travel {
        return Duration::from_millis(16);
    }
    Duration::from_secs_f32((g.travel + g.hold - h).max(0.001))
}

fn paint(ui: &egui::Ui, t: f32, iris: Color32) {
    let screen = ui.max_rect();
    let p = ui.painter();
    // l'occhio sta al centro, la scritta subito sotto
    let w = (screen.width() * 0.17).min(screen.height() * 0.3);
    let eye_center = screen.center() - vec2(0.0, w * 0.1);
    eye(p, eye_center, w, pose(t), iris);
    let size = (screen.width() * 0.028).clamp(18.0, 44.0);
    p.text(
        eye_center + vec2(0.0, w * HEIGHT + size * 1.2),
        egui::Align2::CENTER_TOP,
        "Questa schermata è stata bloccata",
        egui::FontId::proportional(size),
        TEXT,
    );
}

/// Altezza dell'occhio spalancato rispetto alla larghezza.
const HEIGHT: f32 = 0.55;

/// Meta' altezza della mandorla in `x` (da -1 a 1), in frazioni dell'altezza massima.
fn almond(x: f32) -> f32 {
    1.0 - x * x
}

fn eye(p: &egui::Painter, c: Pos2, w: f32, pose: Pose, iris: Color32) {
    let h = w * HEIGHT;
    let steps = 40;
    let curve = |k: f32| -> Vec<Pos2> {
        (0..=steps)
            .map(|i| {
                let x = i as f32 / steps as f32 * 2.0 - 1.0;
                pos2(c.x + x * w, c.y + k * h * almond(x))
            })
            .collect()
    };
    let (top, bottom) = (curve(-1.0), curve(1.0));
    let mut ball = top.clone();
    ball.extend(bottom.iter().rev().skip(1).take(steps - 1));
    p.add(egui::Shape::convex_polygon(ball, SCLERA, Stroke::NONE));

    // vicino agli angoli la mandorla e' piu' bassa: lo sguardo si alza e si abbassa di meno
    let dy = pose.look.y * 0.3 * (1.0 - 0.85 * pose.look.x.abs());
    let pupil = c + vec2(pose.look.x * w * 0.42, dy * h);
    let r = h * 0.62;
    p.circle_filled(pupil, r, iris.gamma_multiply(0.75).to_opaque());
    p.circle_filled(pupil, r * 0.86, iris.to_opaque());
    p.circle_filled(pupil, r * 0.46, BACKGROUND);
    p.circle_filled(pupil + vec2(-r * 0.3, -r * 0.3), r * 0.15, Color32::WHITE);

    // palpebre: coprono l'iride dal bordo della mandorla fino alla fessura
    // e seguono lo sguardo in alto e in basso
    let upper = curve((0.25 - 1.25 * pose.open + pose.look.y * 0.2).max(-1.0));
    let lower = curve((0.25 + 0.75 * pose.open + pose.look.y * 0.15).min(1.0));
    lid(p, &top, &upper);
    lid(p, &lower, &bottom);
    let edge = Stroke::new(w * 0.035, LID);
    p.line(top, edge);
    p.line(bottom, edge);
    p.line(lower, Stroke::new(w * 0.03, LASH));
    p.line(upper, Stroke::new(w * 0.055, LASH));

    // sopracciglio aggrottato: scende verso l'interno, dalla parte in cui guarda
    let tilt = 0.1 + 0.08 * pose.look.x;
    let lift = h * (1.05 + 0.3 * pose.open);
    let brow = (0..=steps)
        .map(|i| {
            let x = i as f32 / steps as f32 * 2.0 - 1.0;
            pos2(
                c.x + x * w * 0.85,
                c.y - lift - h * 0.22 * almond(x) + x * w * tilt,
            )
        })
        .collect();
    p.line(brow, Stroke::new(w * 0.1, LASH));
}

/// Riempie la striscia tra due curve con gli stessi punti.
fn lid(p: &egui::Painter, a: &[Pos2], b: &[Pos2]) {
    let mut mesh = egui::Mesh::default();
    for (a, b) in a.iter().zip(b) {
        let n = mesh.vertices.len() as u32;
        mesh.colored_vertex(*a, LID);
        mesh.colored_vertex(*b, LID);
        if n > 0 {
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n, n + 1);
        }
    }
    p.add(mesh);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lo sguardo arriva a tutti i bordi e agli angoli, senza scatti istantanei.
    #[test]
    fn the_gaze_sweeps_the_whole_screen_without_jumps() {
        let mut seen = std::collections::HashSet::new();
        let mut last = pose(0.0);
        for i in 0..(tour() * 2.0 * 60.0) as usize {
            let t = i as f32 / 60.0;
            let now = pose(t);
            assert!((0.0..=1.0).contains(&now.open), "{t}: {now:?}");
            assert!(now.look.abs().max_elem() <= 1.0, "{t}: {now:?}");
            assert!((now.look - last.look).length() < 0.4, "scatto a {t}");
            let third = |v: f32| (v * 1.5).round() as i32;
            seen.insert((third(now.look.x).signum(), third(now.look.y).signum()));
            last = now;
        }
        assert_eq!(seen.len(), 9, "zone guardate: {seen:?}");
    }

    /// Tra un movimento e l'altro non si ridisegna, e nulla cambia nel frattempo.
    #[test]
    fn nothing_changes_while_no_frame_is_asked() {
        for i in 0..(tour() * 100.0) as usize {
            let t = i as f32 / 100.0;
            let wait = next_change(t).as_secs_f32();
            if wait > 0.02 {
                let (a, b) = (pose(t), pose(t + wait - 0.005));
                assert!((a.look - b.look).length() < 1e-3, "{t}");
                assert!((a.open - b.open).abs() < 1e-3, "{t}");
            }
        }
    }

    #[test]
    fn one_gesture_does_not_lock_and_unlock() {
        let mut p = Privacy::default();
        p.toggle();
        p.toggle();
        assert!(p.locked());
        p.toggled = Instant::now().checked_sub(REARM);
        p.toggle();
        assert!(!p.locked());
    }
}
