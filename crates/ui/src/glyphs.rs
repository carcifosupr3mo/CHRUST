//! Icone vettoriali lineari (stroke 1,5 px, monocromatiche) disegnate con `egui::Painter`.
//! Ogni glifo sta in un riquadro di ~16 x 16 px centrato nel rettangolo ricevuto.

use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, pos2};
use std::f32::consts::{PI, TAU};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Grid,
    PanelRight,
    Puzzle,
    Gear,
    Star,
    ShieldCheck,
    ShieldOutline,
    DriveTray,
    ChevronDown,
    ChevronRight,
    Briefcase,
    Folder,
    Plus,
    Close,
    CollapseRight,
    Sparkle,
    Doc,
    Pulse,
    Search,
    Chip,
    Waves,
    Swap,
    History,
    Download,
    Bookmarks,
    Key,
    ZoomIn,
    Printer,
    Wrench,
    Help,
    Exit,
    Snow,
    Trash,
    Columns,
    Rows,
    MainSide,
    Copy,
    Pin,
    SoundOff,
    User,
    UserPlus,
    Check,
    Reload,
    Split,
    Window,
    Fullscreen,
    Minus,
    Edit,
    Equalize,
    Sync,
    Moon,
    Layers,
    Home,
    Code,
    Globe,
    Book,
    Bolt,
    ChevronUp,
}

/// Icona della pagina di uno strumento.
pub fn tool_glyph(t: crate::model::Tool) -> Glyph {
    use crate::model::Tool;
    match t {
        Tool::Timeline => Glyph::History,
        Tool::Memory => Glyph::Book,
        Tool::Rules => Glyph::Bolt,
        Tool::Sync => Glyph::Sync,
        Tool::Extensions => Glyph::Puzzle,
        Tool::Apps => Glyph::Window,
        Tool::Archive => Glyph::Doc,
        Tool::Projects => Glyph::Briefcase,
        Tool::Macros => Glyph::Swap,
        Tool::Sites => Glyph::Globe,
        Tool::Media => Glyph::Waves,
        Tool::Health => Glyph::Pulse,
    }
}

const W: f32 = 1.5;

fn st(col: Color32) -> Stroke {
    Stroke::new(W, col)
}

fn arc(p: &Painter, c: Pos2, r: f32, a0: f32, a1: f32, s: Stroke) {
    let steps = 16;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = a0 + (a1 - a0) * (i as f32 / steps as f32);
            pos2(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect();
    p.add(Shape::line(pts, s));
}

fn poly(p: &Painter, pts: &[Pos2], s: Stroke) {
    p.add(Shape::line(pts.to_vec(), s));
}

fn closed(p: &Painter, pts: &[Pos2], s: Stroke) {
    p.add(Shape::closed_line(pts.to_vec(), s));
}

fn line(p: &Painter, a: Pos2, b: Pos2, s: Stroke) {
    p.line_segment([a, b], s);
}

fn rr(p: &Painter, r: Rect, rad: u8, s: Stroke) {
    p.rect_stroke(r, CornerRadius::same(rad), s, StrokeKind::Inside);
}

pub fn draw(p: &Painter, r: Rect, col: Color32, g: Glyph) {
    let c = r.center();
    let s = st(col);
    let x = |dx: f32, dy: f32| pos2(c.x + dx, c.y + dy);
    match g {
        Glyph::Grid => {
            for (dx, dy) in [(-3.9, -3.9), (3.9, -3.9), (-3.9, 3.9), (3.9, 3.9)] {
                rr(p, Rect::from_center_size(x(dx, dy), Vec2::splat(5.6)), 1, s);
            }
        }
        Glyph::PanelRight => {
            rr(p, Rect::from_center_size(c, Vec2::new(13.0, 11.0)), 2, s);
            line(p, x(2.6, -5.0), x(2.6, 5.0), s);
        }
        Glyph::Puzzle => {
            poly(
                p,
                &[
                    x(-5.0, 5.5),
                    x(-5.0, -3.5),
                    x(-1.6, -3.5),
                    x(-1.6, -5.2),
                    x(-0.6, -6.2),
                    x(0.4, -5.2),
                    x(0.4, -3.5),
                    x(5.0, -3.5),
                    x(5.0, -0.8),
                    x(6.4, -0.8),
                    x(7.0, 0.2),
                    x(6.4, 1.2),
                    x(5.0, 1.2),
                    x(5.0, 5.5),
                    x(-5.0, 5.5),
                ],
                s,
            );
        }
        Glyph::Gear => {
            p.circle_stroke(c, 2.4, s);
            let n = 8;
            for i in 0..n {
                let a = TAU * i as f32 / n as f32;
                line(
                    p,
                    x(5.0 * a.cos(), 5.0 * a.sin()),
                    x(7.0 * a.cos(), 7.0 * a.sin()),
                    Stroke::new(2.0, col),
                );
            }
            p.circle_stroke(c, 5.0, s);
        }
        Glyph::Star => {
            let mut pts = Vec::new();
            for i in 0..10 {
                let a = -PI / 2.0 + PI * i as f32 / 5.0;
                let rad = if i % 2 == 0 { 7.0 } else { 3.1 };
                pts.push(x(rad * a.cos(), rad * a.sin() + 0.4));
            }
            closed(p, &pts, s);
        }
        Glyph::ShieldCheck => {
            let pts = [
                x(0.0, -7.0),
                x(5.8, -4.8),
                x(5.2, 1.0),
                x(0.0, 7.0),
                x(-5.2, 1.0),
                x(-5.8, -4.8),
            ];
            closed(p, &pts, s);
            poly(p, &[x(-2.4, 0.0), x(-0.6, 2.0), x(2.8, -2.0)], s);
        }
        Glyph::ChevronDown => poly(p, &[x(-3.5, -1.8), x(0.0, 1.8), x(3.5, -1.8)], s),
        Glyph::ChevronUp => poly(p, &[x(-3.5, 1.8), x(0.0, -1.8), x(3.5, 1.8)], s),
        Glyph::ChevronRight => poly(p, &[x(-1.8, -3.5), x(1.8, 0.0), x(-1.8, 3.5)], s),
        Glyph::ShieldOutline => {
            let pts = [
                x(0.0, -5.8),
                x(4.8, -4.0),
                x(4.3, 0.9),
                x(0.0, 5.8),
                x(-4.3, 0.9),
                x(-4.8, -4.0),
            ];
            closed(p, &pts, Stroke::new(1.35, col));
        }
        Glyph::DriveTray => {
            // Hard-drive / RAM tray matching `widget-memoria.png`
            let front = Rect::from_center_size(x(0.0, 2.2), Vec2::new(12.6, 5.2));
            rr(p, front, 2, s);
            poly(
                p,
                &[x(-6.2, 0.0), x(-4.0, -4.6), x(4.0, -4.6), x(6.2, 0.0)],
                s,
            );
            p.circle_filled(x(-3.6, 2.2), 0.9, col);
            p.circle_filled(x(-1.4, 2.2), 0.9, col);
        }
        Glyph::Briefcase => {
            rr(
                p,
                Rect::from_center_size(x(0.0, 1.2), Vec2::new(13.2, 9.2)),
                2,
                s,
            );
            poly(
                p,
                &[x(-2.4, -3.4), x(-2.4, -5.4), x(2.4, -5.4), x(2.4, -3.4)],
                s,
            );
            line(p, x(-2.4, -3.4), x(-2.4, 5.8), s);
            line(p, x(2.4, -3.4), x(2.4, 5.8), s);
        }
        Glyph::Folder => {
            poly(
                p,
                &[
                    x(-6.5, 5.0),
                    x(-6.5, -4.5),
                    x(-2.5, -4.5),
                    x(-1.0, -2.8),
                    x(6.5, -2.8),
                    x(6.5, 5.0),
                    x(-6.5, 5.0),
                ],
                s,
            );
        }
        Glyph::Plus => {
            line(p, x(-5.0, 0.0), x(5.0, 0.0), s);
            line(p, x(0.0, -5.0), x(0.0, 5.0), s);
        }
        Glyph::Close => {
            line(p, x(-4.2, -4.2), x(4.2, 4.2), s);
            line(p, x(4.2, -4.2), x(-4.2, 4.2), s);
        }
        Glyph::CollapseRight => {
            line(p, x(-6.0, 0.0), x(3.0, 0.0), s);
            poly(p, &[x(-0.5, -3.5), x(3.0, 0.0), x(-0.5, 3.5)], s);
            line(p, x(6.5, -5.0), x(6.5, 5.0), s);
        }
        Glyph::Sparkle => {
            let pts = [
                x(0.0, -6.8),
                x(1.9, -1.9),
                x(6.8, 0.0),
                x(1.9, 1.9),
                x(0.0, 6.8),
                x(-1.9, 1.9),
                x(-6.8, 0.0),
                x(-1.9, -1.9),
            ];
            p.add(Shape::convex_polygon(pts.to_vec(), col, Stroke::NONE));
        }
        Glyph::Doc => {
            poly(
                p,
                &[
                    x(-4.5, -6.5),
                    x(2.0, -6.5),
                    x(5.0, -3.5),
                    x(5.0, 6.5),
                    x(-4.5, 6.5),
                    x(-4.5, -6.5),
                ],
                s,
            );
            line(p, x(-2.0, 0.0), x(2.5, 0.0), s);
            line(p, x(-2.0, 3.0), x(2.5, 3.0), s);
        }
        Glyph::Pulse => poly(
            p,
            &[
                x(-7.0, 0.5),
                x(-4.0, 0.5),
                x(-2.0, -5.0),
                x(1.0, 5.5),
                x(3.0, 0.5),
                x(7.0, 0.5),
            ],
            s,
        ),
        Glyph::Search => {
            let ring = x(-1.2, -1.2);
            p.circle_stroke(ring, 4.6, s);
            line(p, x(2.2, 2.2), x(6.2, 6.2), s);
        }
        Glyph::Chip => {
            rr(p, Rect::from_center_size(c, Vec2::new(10.0, 8.0)), 2, s);
            for dx in [-2.5, 2.5] {
                line(p, x(dx, -4.0), x(dx, -6.2), s);
                line(p, x(dx, 4.0), x(dx, 6.2), s);
            }
            line(p, x(-3.0, 0.0), x(3.0, 0.0), s);
        }
        Glyph::Waves => {
            for (dx, h) in [(-5.0, 2.0), (-2.5, 5.0), (0.0, 3.0), (2.5, 6.0), (5.0, 2.5)] {
                line(p, x(dx, -h), x(dx, h), s);
            }
        }
        Glyph::Swap => {
            line(p, x(-6.0, -2.5), x(6.0, -2.5), s);
            poly(p, &[x(3.0, -5.5), x(6.0, -2.5), x(3.0, 0.5)], s);
            line(p, x(6.0, 2.5), x(-6.0, 2.5), s);
            poly(p, &[x(-3.0, -0.5), x(-6.0, 2.5), x(-3.0, 5.5)], s);
        }
        Glyph::History => {
            p.circle_stroke(c, 6.2, s);
            poly(p, &[x(0.0, -3.2), x(0.0, 0.2), x(2.6, 1.8)], s);
        }
        Glyph::Download => {
            line(p, x(0.0, -6.0), x(0.0, 3.0), s);
            poly(p, &[x(-3.5, -0.5), x(0.0, 3.0), x(3.5, -0.5)], s);
            poly(
                p,
                &[x(-6.0, 3.5), x(-6.0, 6.0), x(6.0, 6.0), x(6.0, 3.5)],
                s,
            );
        }
        Glyph::Bookmarks => poly(
            p,
            &[
                x(-4.5, -6.5),
                x(4.5, -6.5),
                x(4.5, 6.5),
                x(0.0, 3.0),
                x(-4.5, 6.5),
                x(-4.5, -6.5),
            ],
            s,
        ),
        Glyph::Key => {
            p.circle_stroke(x(-3.0, 3.0), 3.4, s);
            line(p, x(-0.6, 0.6), x(6.5, -6.5), s);
            line(p, x(4.0, -4.0), x(6.5, -1.5), s);
        }
        Glyph::ZoomIn => {
            let ring = x(-1.2, -1.2);
            p.circle_stroke(ring, 4.6, s);
            line(p, x(2.2, 2.2), x(6.2, 6.2), s);
            line(p, x(-3.2, -1.2), x(0.8, -1.2), s);
            line(p, x(-1.2, -3.2), x(-1.2, 0.8), s);
        }
        Glyph::Printer => {
            rr(
                p,
                Rect::from_center_size(x(0.0, 1.0), Vec2::new(13.0, 6.0)),
                2,
                s,
            );
            poly(
                p,
                &[x(-3.5, -1.5), x(-3.5, -6.0), x(3.5, -6.0), x(3.5, -1.5)],
                s,
            );
            rr(
                p,
                Rect::from_center_size(x(0.0, 4.5), Vec2::new(7.0, 4.0)),
                0,
                s,
            );
        }
        Glyph::Wrench => {
            arc(p, x(3.5, -3.5), 3.6, PI * 0.9, PI * 2.6, s);
            line(p, x(1.2, -1.2), x(-6.0, 6.0), s);
        }
        Glyph::Help => {
            p.circle_stroke(c, 6.4, s);
            arc(p, x(0.0, -1.6), 2.2, PI * 1.05, PI * 2.4, s);
            line(p, x(0.0, 0.6), x(0.0, 1.6), s);
            p.circle_filled(x(0.0, 3.6), 0.8, col);
        }
        Glyph::Exit => {
            poly(
                p,
                &[x(-1.0, -6.0), x(-6.0, -6.0), x(-6.0, 6.0), x(-1.0, 6.0)],
                s,
            );
            line(p, x(-1.0, 0.0), x(6.5, 0.0), s);
            poly(p, &[x(3.5, -3.0), x(6.5, 0.0), x(3.5, 3.0)], s);
        }
        Glyph::Snow => {
            for i in 0..3 {
                let a = PI * i as f32 / 3.0;
                line(
                    p,
                    x(4.8 * a.cos(), 4.8 * a.sin()),
                    x(-4.8 * a.cos(), -4.8 * a.sin()),
                    Stroke::new(1.35, col),
                );
            }
        }
        Glyph::Trash => {
            line(p, x(-6.0, -4.0), x(6.0, -4.0), s);
            poly(
                p,
                &[x(-1.8, -4.0), x(-1.8, -6.0), x(1.8, -6.0), x(1.8, -4.0)],
                s,
            );
            poly(
                p,
                &[x(-4.5, -4.0), x(-3.8, 6.2), x(3.8, 6.2), x(4.5, -4.0)],
                s,
            );
            line(p, x(-1.2, -1.5), x(-1.2, 3.5), s);
            line(p, x(1.2, -1.5), x(1.2, 3.5), s);
        }
        Glyph::Columns => {
            rr(p, Rect::from_center_size(c, Vec2::new(13.0, 11.0)), 2, s);
            line(p, x(0.0, -5.5), x(0.0, 5.5), s);
        }
        Glyph::Rows => {
            rr(p, Rect::from_center_size(c, Vec2::new(13.0, 11.0)), 2, s);
            line(p, x(-6.5, 0.0), x(6.5, 0.0), s);
        }
        Glyph::MainSide => {
            rr(p, Rect::from_center_size(c, Vec2::new(13.0, 11.0)), 2, s);
            line(p, x(2.0, -5.5), x(2.0, 5.5), s);
        }
        Glyph::Copy => {
            rr(
                p,
                Rect::from_center_size(x(1.5, 1.5), Vec2::new(8.5, 8.5)),
                2,
                s,
            );
            poly(
                p,
                &[x(-1.5, -2.8), x(-4.5, -2.8), x(-4.5, -6.5), x(0.5, -6.5)],
                s,
            );
        }
        Glyph::Pin => {
            poly(
                p,
                &[
                    x(-3.0, -6.0),
                    x(3.0, -6.0),
                    x(2.0, -1.0),
                    x(4.5, 1.0),
                    x(-4.5, 1.0),
                    x(-2.0, -1.0),
                    x(-3.0, -6.0),
                ],
                s,
            );
            line(p, x(0.0, 1.0), x(0.0, 6.5), s);
        }
        Glyph::SoundOff => {
            poly(
                p,
                &[
                    x(-6.0, -2.0),
                    x(-3.0, -2.0),
                    x(0.5, -5.0),
                    x(0.5, 5.0),
                    x(-3.0, 2.0),
                    x(-6.0, 2.0),
                    x(-6.0, -2.0),
                ],
                s,
            );
            line(p, x(3.0, -2.5), x(7.0, 2.5), s);
            line(p, x(7.0, -2.5), x(3.0, 2.5), s);
        }
        Glyph::User => {
            p.circle_stroke(x(0.0, -2.5), 2.8, s);
            arc(p, x(0.0, 7.0), 6.0, PI * 1.15, PI * 1.85, s);
        }
        Glyph::UserPlus => {
            p.circle_stroke(x(-1.5, -2.5), 2.8, s);
            arc(p, x(-1.5, 7.0), 5.5, PI * 1.12, PI * 1.88, s);
            line(p, x(4.5, -1.0), x(8.0, -1.0), s);
            line(p, x(6.25, -2.75), x(6.25, 0.75), s);
        }
        Glyph::Check => poly(p, &[x(-4.5, 0.5), x(-1.5, 3.5), x(4.5, -3.5)], s),
        Glyph::Reload => {
            arc(p, c, 5.4, -0.35, -0.35 + TAU * 0.78, s);
            let tip = x(5.4 * (-0.35_f32).cos(), 5.4 * (-0.35_f32).sin());
            line(p, tip, pos2(tip.x - 3.6, tip.y - 0.6), s);
            line(p, tip, pos2(tip.x - 0.4, tip.y - 3.7), s);
        }
        Glyph::Split => {
            rr(p, Rect::from_center_size(c, Vec2::new(13.0, 10.5)), 2, s);
            line(p, x(0.0, -5.0), x(0.0, 5.0), s);
        }
        Glyph::Window => rr(p, Rect::from_center_size(c, Vec2::new(13.0, 10.5)), 2, s),
        Glyph::Fullscreen => {
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                poly(
                    p,
                    &[
                        x(sx * 6.0, sy * 2.5),
                        x(sx * 6.0, sy * 6.0),
                        x(sx * 2.5, sy * 6.0),
                    ],
                    s,
                );
            }
        }
        Glyph::Minus => line(p, x(-5.0, 0.0), x(5.0, 0.0), s),
        Glyph::Edit => {
            line(p, x(-5.5, 5.5), x(-5.0, 2.0), s);
            line(p, x(-5.0, 2.0), x(3.5, -6.5), s);
            line(p, x(-5.5, 5.5), x(-2.0, 5.0), s);
            line(p, x(-2.0, 5.0), x(6.5, -3.5), s);
            line(p, x(3.5, -6.5), x(6.5, -3.5), s);
        }
        Glyph::Equalize => {
            poly(p, &[x(-4.0, -1.5), x(0.0, 2.5), x(4.0, -1.5)], s);
        }
        Glyph::Sync => {
            arc(p, c, 5.5, PI * 1.1, PI * 1.95, s);
            arc(p, c, 5.5, PI * 0.1, PI * 0.95, s);
            poly(p, &[x(5.5, -4.8), x(5.5, -1.2), x(2.2, -1.8)], s);
            poly(p, &[x(-5.5, 4.8), x(-5.5, 1.2), x(-2.2, 1.8)], s);
        }
        Glyph::Moon => {
            // Clean crescent moon (outer arc + inner concave arc)
            let steps = 14;
            let mut pts = Vec::with_capacity(steps * 2 + 2);
            let a_start = 0.55_f32;
            let a_end = a_start + PI * 1.38;
            for i in 0..=steps {
                let a = a_start + (a_end - a_start) * (i as f32 / steps as f32);
                pts.push(x(5.4 * a.cos(), 5.4 * a.sin()));
            }
            let ic = x(2.4, -1.8);
            for i in (0..=steps).rev() {
                let a = (a_start + 0.28) + (a_end - a_start - 0.56) * (i as f32 / steps as f32);
                pts.push(pos2(ic.x + 4.3 * a.cos(), ic.y + 4.3 * a.sin()));
            }
            closed(p, &pts, Stroke::new(1.4, col));
        }
        Glyph::Layers => {
            closed(
                p,
                &[x(0.0, -6.0), x(6.5, -2.5), x(0.0, 1.0), x(-6.5, -2.5)],
                s,
            );
            poly(p, &[x(-6.5, 1.2), x(0.0, 4.7), x(6.5, 1.2)], s);
        }
        Glyph::Home => {
            closed(
                p,
                &[
                    x(-6.5, -0.5),
                    x(0.0, -6.0),
                    x(6.5, -0.5),
                    x(5.0, -0.5),
                    x(5.0, 5.5),
                    x(-5.0, 5.5),
                    x(-5.0, -0.5),
                ],
                s,
            );
            poly(
                p,
                &[x(-1.6, 5.5), x(-1.6, 1.5), x(1.6, 1.5), x(1.6, 5.5)],
                s,
            );
        }
        Glyph::Code => {
            poly(p, &[x(-2.5, -4.5), x(-6.5, 0.0), x(-2.5, 4.5)], s);
            poly(p, &[x(2.5, -4.5), x(6.5, 0.0), x(2.5, 4.5)], s);
            line(p, x(1.2, -5.0), x(-1.2, 5.0), s);
        }
        Glyph::Globe => {
            p.circle_stroke(c, 6.2, s);
            line(p, x(-6.2, 0.0), x(6.2, 0.0), s);
            arc(p, x(-6.2, 0.0), 6.2, -PI * 0.5, PI * 0.5, s);
            arc(p, x(6.2, 0.0), 6.2, PI * 0.5, PI * 1.5, s);
        }
        Glyph::Book => {
            closed(
                p,
                &[x(-5.5, -5.5), x(4.5, -5.5), x(4.5, 3.0), x(-5.5, 3.0)],
                s,
            );
            poly(
                p,
                &[x(-5.5, 3.0), x(-5.5, 5.5), x(4.5, 5.5), x(4.5, 3.0)],
                s,
            );
            line(p, x(-2.5, -2.5), x(2.0, -2.5), s);
        }
        Glyph::Bolt => {
            closed(
                p,
                &[
                    x(1.5, -6.5),
                    x(-4.5, 1.0),
                    x(-0.5, 1.0),
                    x(-1.5, 6.5),
                    x(4.5, -1.5),
                    x(0.5, -1.5),
                ],
                s,
            );
        }
    }
}

/// Glifo associato al nome icona di un workspace (vuoto/sconosciuto = valigetta).
pub fn workspace_glyph(icon: &str) -> Glyph {
    match icon {
        "home" => Glyph::Home,
        "code" => Glyph::Code,
        "star" => Glyph::Star,
        "globe" => Glyph::Globe,
        "shield" => Glyph::ShieldOutline,
        "book" => Glyph::Book,
        "bolt" => Glyph::Bolt,
        _ => Glyph::Briefcase,
    }
}

/// Pulsante icona quadrato con hover; `active` usa lo sfondo di selezione.
#[allow(clippy::too_many_arguments)]
pub fn button(
    ui: &mut egui::Ui,
    rect: Rect,
    id: &str,
    g: Glyph,
    col: Color32,
    hover: Color32,
    active: Option<Color32>,
    tip: &str,
) -> bool {
    let resp = ui.interact(rect, ui.scope_id().with(("gbtn", id)), egui::Sense::click());
    // hover/selezione con transizione ~120 ms (nessun repaint a riposo)
    let t = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("hv"), resp.hovered(), 0.12);
    let p = ui.painter();
    if let Some(bg) = active {
        p.rect_filled(rect, CornerRadius::same(7), bg);
    } else if t > 0.0 {
        p.rect_filled(rect, CornerRadius::same(7), hover.gamma_multiply(t));
    }
    draw(p, rect, col, g);
    resp.on_hover_text(tip).clicked()
}
