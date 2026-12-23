//! Crisp antialiased vector icons drawn directly with `egui::Painter` (zero font/glyph issues).

use egui::{
    Color32, CornerRadius, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2,
};

/// Clickable icon button with smooth hover/active pill background.
#[allow(clippy::too_many_arguments)]
pub fn icon_button(
    ui: &mut Ui,
    size: Vec2,
    radius: u8,
    active: bool,
    accent: Color32,
    hover_fill: Color32,
    tip: &str,
    draw: impl FnOnce(&Painter, Rect, Color32),
    fg: Color32,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    if active {
        p.rect_filled(
            rect,
            CornerRadius::same(radius),
            accent.gamma_multiply(0.18),
        );
        p.rect_stroke(
            rect,
            CornerRadius::same(radius),
            Stroke::new(1.0, accent.gamma_multiply(0.55)),
            StrokeKind::Inside,
        );
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(radius), hover_fill);
    }
    let col = if active { accent } else { fg };
    draw(p, rect, col);
    crate::a11y::button(&resp, tip);
    resp.on_hover_text(tip).clicked()
}

pub fn arrow_left(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let s = Stroke::new(1.7, col);
    p.line_segment([pos2(c.x + 5.5, c.y), pos2(c.x - 5.0, c.y)], s);
    p.line_segment([pos2(c.x - 1.0, c.y - 4.5), pos2(c.x - 5.5, c.y)], s);
    p.line_segment([pos2(c.x - 1.0, c.y + 4.5), pos2(c.x - 5.5, c.y)], s);
}

pub fn arrow_right(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let s = Stroke::new(1.7, col);
    p.line_segment([pos2(c.x - 5.5, c.y), pos2(c.x + 5.0, c.y)], s);
    p.line_segment([pos2(c.x + 1.0, c.y - 4.5), pos2(c.x + 5.5, c.y)], s);
    p.line_segment([pos2(c.x + 1.0, c.y + 4.5), pos2(c.x + 5.5, c.y)], s);
}

pub fn reload(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let rad = 5.4;
    let s = Stroke::new(1.65, col);
    let steps = 18;
    let start = -0.35_f32;
    let span = std::f32::consts::TAU * 0.78;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = start + span * (i as f32 / steps as f32);
            pos2(c.x + rad * a.cos(), c.y + rad * a.sin())
        })
        .collect();
    p.add(Shape::line(pts, s));
    let tip = pos2(c.x + rad * start.cos(), c.y + rad * start.sin());
    p.line_segment([tip, pos2(tip.x - 3.6, tip.y - 0.6)], s);
    p.line_segment([tip, pos2(tip.x - 0.4, tip.y - 3.7)], s);
}

pub fn close_x(p: &Painter, r: Rect, col: Color32, half: f32) {
    let c = r.center();
    let s = Stroke::new(1.6, col);
    p.line_segment(
        [pos2(c.x - half, c.y - half), pos2(c.x + half, c.y + half)],
        s,
    );
    p.line_segment(
        [pos2(c.x + half, c.y - half), pos2(c.x - half, c.y + half)],
        s,
    );
}

pub fn plus(p: &Painter, r: Rect, col: Color32, half: f32) {
    let c = r.center();
    let s = Stroke::new(1.7, col);
    p.line_segment([pos2(c.x - half, c.y), pos2(c.x + half, c.y)], s);
    p.line_segment([pos2(c.x, c.y - half), pos2(c.x, c.y + half)], s);
}

pub fn home(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let s = Stroke::new(1.55, col);
    p.add(Shape::line(
        vec![
            pos2(c.x - 6.0, c.y - 0.5),
            pos2(c.x, c.y - 6.0),
            pos2(c.x + 6.0, c.y - 0.5),
        ],
        s,
    ));
    p.add(Shape::line(
        vec![
            pos2(c.x - 4.4, c.y - 1.2),
            pos2(c.x - 4.4, c.y + 5.4),
            pos2(c.x + 4.4, c.y + 5.4),
            pos2(c.x + 4.4, c.y - 1.2),
        ],
        s,
    ));
}

pub fn lock(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let s = Stroke::new(1.45, col);
    let body = Rect::from_center_size(pos2(c.x, c.y + 2.2), Vec2::new(8.6, 6.8));
    p.rect_stroke(body, CornerRadius::same(2), s, StrokeKind::Inside);
    let steps = 10;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = std::f32::consts::PI + std::f32::consts::PI * (i as f32 / steps as f32);
            pos2(c.x + 2.7 * a.cos(), (c.y - 1.4) + 2.8 * a.sin())
        })
        .collect();
    p.add(Shape::line(pts, s));
}

/// Lucchetto aperto: connessione in chiaro o certificato non valido.
pub fn lock_open(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let s = Stroke::new(1.45, col);
    let body = Rect::from_center_size(pos2(c.x, c.y + 2.2), Vec2::new(8.6, 6.8));
    p.rect_stroke(body, CornerRadius::same(2), s, StrokeKind::Inside);
    // l'arco e' sollevato e resta attaccato solo a sinistra
    let steps = 10;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = std::f32::consts::PI + std::f32::consts::PI * (i as f32 / steps as f32);
            pos2(c.x + 2.7 * a.cos(), (c.y - 3.2) + 2.8 * a.sin())
        })
        .collect();
    p.add(Shape::line(pts, s));
    p.line_segment([pos2(c.x - 2.7, c.y - 3.2), pos2(c.x - 2.7, c.y - 1.2)], s);
}

pub fn search(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let s = Stroke::new(1.55, col);
    let ring = pos2(c.x - 1.2, c.y - 1.2);
    p.circle_stroke(ring, 4.3, s);
    p.line_segment(
        [pos2(ring.x + 3.1, ring.y + 3.1), pos2(c.x + 5.2, c.y + 5.2)],
        s,
    );
}

pub fn shield(p: &Painter, r: Rect, col: Color32, enabled: bool) {
    let c = r.center();
    let pts = vec![
        pos2(c.x, c.y - 6.3),
        pos2(c.x + 5.4, c.y - 4.2),
        pos2(c.x + 4.8, c.y + 1.2),
        pos2(c.x, c.y + 6.4),
        pos2(c.x - 4.8, c.y + 1.2),
        pos2(c.x - 5.4, c.y - 4.2),
    ];
    if enabled {
        p.add(Shape::convex_polygon(
            pts.clone(),
            col.gamma_multiply(0.18),
            Stroke::new(1.6, col),
        ));
        // Subtle checkmark inside active shield
        let s = Stroke::new(1.45, col);
        p.line_segment([pos2(c.x - 2.1, c.y + 0.1), pos2(c.x - 0.4, c.y + 1.9)], s);
        p.line_segment([pos2(c.x - 0.4, c.y + 1.9), pos2(c.x + 2.5, c.y - 1.6)], s);
    } else {
        p.add(Shape::closed_line(pts, Stroke::new(1.5, col)));
        p.line_segment(
            [pos2(c.x - 5.5, c.y - 5.5), pos2(c.x + 5.5, c.y + 5.5)],
            Stroke::new(1.5, col),
        );
    }
}

pub fn split_view(p: &Painter, r: Rect, col: Color32) {
    let box_r = Rect::from_center_size(r.center(), Vec2::new(12.4, 10.4));
    let s = Stroke::new(1.5, col);
    p.rect_stroke(box_r, CornerRadius::same(2), s, StrokeKind::Inside);
    p.line_segment(
        [
            pos2(box_r.center().x, box_r.top() + 1.0),
            pos2(box_r.center().x, box_r.bottom() - 1.0),
        ],
        s,
    );
}

pub fn sidebar_layout(p: &Painter, r: Rect, col: Color32) {
    let box_r = Rect::from_center_size(r.center(), Vec2::new(12.4, 10.4));
    let s = Stroke::new(1.5, col);
    p.rect_stroke(box_r, CornerRadius::same(2), s, StrokeKind::Inside);
    let x = box_r.left() + 4.2;
    p.line_segment(
        [pos2(x, box_r.top() + 1.0), pos2(x, box_r.bottom() - 1.0)],
        s,
    );
}

pub fn sliders(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let s = Stroke::new(1.45, col);
    for (dy, kx) in [(-3.8_f32, -1.8_f32), (0.0, 2.2), (3.8, -0.8)] {
        let y = c.y + dy;
        p.line_segment([pos2(c.x - 5.6, y), pos2(c.x + 5.6, y)], s);
        p.circle_filled(pos2(c.x + kx, y), 1.8, col);
    }
}

pub fn gauge(p: &Painter, r: Rect, col: Color32) {
    let c = pos2(r.center().x, r.center().y + 1.4);
    let rad = 5.6;
    let s = Stroke::new(1.55, col);
    let steps = 14;
    let start = std::f32::consts::PI * 0.88;
    let span = std::f32::consts::PI * 1.24;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = start + span * (i as f32 / steps as f32);
            pos2(c.x + rad * a.cos(), c.y + rad * a.sin())
        })
        .collect();
    p.add(Shape::line(pts, s));
    p.circle_filled(c, 1.4, col);
    p.line_segment([c, pos2(c.x + 2.9, c.y - 3.2)], s);
}

/// Chrome three vertical dots (`⋮`) main menu icon.
pub fn kebab(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    for dy in [-4.4_f32, 0.0, 4.4] {
        p.circle_filled(pos2(c.x, c.y + dy), 1.5, col);
    }
}

pub fn sun(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let s = Stroke::new(1.45, col);
    p.circle_stroke(c, 3.1, s);
    for i in 0..8 {
        let a = (i as f32) * std::f32::consts::FRAC_PI_4;
        p.line_segment(
            [
                pos2(c.x + 4.6 * a.cos(), c.y + 4.6 * a.sin()),
                pos2(c.x + 6.2 * a.cos(), c.y + 6.2 * a.sin()),
            ],
            s,
        );
    }
}

pub fn moon(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let s = Stroke::new(1.55, col);
    let steps = 14;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = 0.65 + std::f32::consts::PI * 1.35 * (i as f32 / steps as f32);
            pos2(c.x + 5.0 * a.cos(), c.y + 5.0 * a.sin())
        })
        .collect();
    p.add(Shape::line(pts, s));
}

pub fn command_spark(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let s = Stroke::new(1.5, col);
    // Clean terminal/command prompt `>_` icon
    p.line_segment([pos2(c.x - 4.8, c.y - 3.2), pos2(c.x - 1.0, c.y)], s);
    p.line_segment([pos2(c.x - 4.8, c.y + 3.2), pos2(c.x - 1.0, c.y)], s);
    p.line_segment([pos2(c.x + 0.6, c.y + 3.4), pos2(c.x + 5.0, c.y + 3.4)], s);
}

pub fn mail(p: &Painter, r: Rect, col: Color32) {
    let b = Rect::from_center_size(r.center(), Vec2::new(12.2, 8.8));
    let s = Stroke::new(1.45, col);
    p.rect_stroke(b, CornerRadius::same(2), s, StrokeKind::Inside);
    p.add(Shape::line(
        vec![
            pos2(b.left() + 0.8, b.top() + 1.0),
            pos2(b.center().x, b.center().y + 1.0),
            pos2(b.right() - 0.8, b.top() + 1.0),
        ],
        s,
    ));
}

pub fn calendar(p: &Painter, r: Rect, col: Color32) {
    let b = Rect::from_center_size(
        pos2(r.center().x, r.center().y + 0.5),
        Vec2::new(11.4, 10.2),
    );
    let s = Stroke::new(1.45, col);
    p.rect_stroke(b, CornerRadius::same(2), s, StrokeKind::Inside);
    p.line_segment(
        [
            pos2(b.left(), b.top() + 3.3),
            pos2(b.right(), b.top() + 3.3),
        ],
        s,
    );
    p.line_segment(
        [
            pos2(b.left() + 3.2, b.top() - 1.6),
            pos2(b.left() + 3.2, b.top() + 1.2),
        ],
        s,
    );
    p.line_segment(
        [
            pos2(b.right() - 3.2, b.top() - 1.6),
            pos2(b.right() - 3.2, b.top() + 1.2),
        ],
        s,
    );
}

pub fn drive_triangle(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    let pts = vec![
        pos2(c.x, c.y - 5.4),
        pos2(c.x + 5.8, c.y + 4.4),
        pos2(c.x - 5.8, c.y + 4.4),
    ];
    p.add(Shape::closed_line(pts, Stroke::new(1.55, col)));
    p.line_segment(
        [pos2(c.x - 3.2, c.y + 1.5), pos2(c.x + 3.2, c.y + 1.5)],
        Stroke::new(1.2, col),
    );
}

pub fn speaker(p: &Painter, r: Rect, col: Color32, muted: bool) {
    let c = r.center();
    let s = Stroke::new(1.35, col);
    let pts = vec![
        pos2(c.x - 4.2, c.y - 1.8),
        pos2(c.x - 2.0, c.y - 1.8),
        pos2(c.x + 0.8, c.y - 4.2),
        pos2(c.x + 0.8, c.y + 4.2),
        pos2(c.x - 2.0, c.y + 1.8),
        pos2(c.x - 4.2, c.y + 1.8),
    ];
    p.add(Shape::closed_line(pts, s));
    if muted {
        p.line_segment([pos2(c.x + 2.3, c.y - 2.2), pos2(c.x + 5.3, c.y + 2.2)], s);
        p.line_segment([pos2(c.x + 5.3, c.y - 2.2), pos2(c.x + 2.3, c.y + 2.2)], s);
    } else {
        p.line_segment([pos2(c.x + 2.8, c.y - 2.4), pos2(c.x + 2.8, c.y + 2.4)], s);
    }
}

pub fn pin(p: &Painter, r: Rect, col: Color32) {
    let c = r.center();
    p.circle_filled(pos2(c.x, c.y - 1.2), 2.5, col);
    p.line_segment(
        [pos2(c.x, c.y + 1.0), pos2(c.x, c.y + 4.6)],
        Stroke::new(1.4, col),
    );
}
