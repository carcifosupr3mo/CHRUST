use crate::actions::Action;
use crate::icons;
use crate::model::{TabId, TabState};
use crate::theme::Palette as Colors;
use egui::{Align2, Color32, CornerRadius, FontId, Rect, Stroke, StrokeKind, Vec2, pos2};

#[derive(Debug, Clone)]
pub struct ResRow {
    pub id: TabId,
    pub title: String,
    pub state: TabState,
    pub est_mb: f64,
    pub idle_s: u64,
    pub protected: Option<&'static str>,
}

#[derive(Debug, Clone, Default)]
pub struct ResourceInfo {
    pub profile: String,
    pub total_mb: f64,
    pub shell_mb: f64,
    pub saved_mb: f64,
    pub cap_mb: u64,
    pub free_pct: f64,
    pub shell_cpu: f32,
    pub webview_procs: usize,
    /// Motore predittivo: stato, confronto con le regole normali, ultime decisioni.
    pub predictor: Vec<String>,
    pub rows: Vec<ResRow>,
}

pub fn show(ctx: &egui::Context, info: &ResourceInfo, c: &Colors, out: &mut Vec<Action>) -> bool {
    let mut open = true;
    let width = 760.0_f32.min(ctx.content_rect().width() - 32.0);

    egui::Window::new("gx_resource_center")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .default_width(width)
        .frame(
            egui::Frame::popup(&ctx.global_style())
                .fill(c.surface)
                .stroke(Stroke::new(1.0, c.border))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(egui::Margin::same(18)),
        )
        .show(ctx, |ui| {
            ui.set_width(width - 36.0);
            // Header
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(22.0), egui::Sense::hover());
                icons::gauge(ui.painter(), ir, c.accent);
                ui.label(
                    egui::RichText::new("Risorse")
                        .size(17.0)
                        .strong()
                        .color(c.text),
                );
                ui.label(
                    egui::RichText::new(format!("Profilo {}", info.profile))
                        .size(11.5)
                        .color(c.accent),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icons::icon_button(
                        ui,
                        Vec2::splat(26.0),
                        7,
                        false,
                        c.accent,
                        c.surface_hover,
                        "Chiudi (Esc)",
                        |p, r, col| icons::close_x(p, r, col, 4.2),
                        c.text_dim,
                    ) {
                        open = false;
                    }
                });
            });

            ui.add_space(10.0);

            let card_w = (ui.available_width() - 16.0) / 3.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                metric_card(
                    ui,
                    card_w,
                    "RAM in uso",
                    &format!("{:.0} / {} MB", info.total_mb, info.cap_mb),
                    &format!(
                        "Shell Rust: {:.0} MB · {} proc",
                        info.shell_mb, info.webview_procs
                    ),
                    (info.total_mb / (info.cap_mb.max(1) as f64)).clamp(0.0, 1.0) as f32,
                    c.accent,
                    c,
                );
                let emerald = if c.dark {
                    Color32::from_rgb(0x34, 0xD3, 0x99)
                } else {
                    Color32::from_rgb(0x05, 0x7A, 0x55)
                };
                metric_card(
                    ui,
                    card_w,
                    "RAM liberata",
                    &format!("{:.0} MB", info.saved_mb),
                    "da schede ibernate",
                    (info.saved_mb / 1024.0).clamp(0.05, 1.0) as f32,
                    emerald,
                    c,
                );
                metric_card(
                    ui,
                    card_w,
                    "CPU",
                    &format!("{:.1}% CPU", info.shell_cpu),
                    &format!("RAM libera Windows: {:.0}%", info.free_pct),
                    (info.shell_cpu / 100.0).clamp(0.01, 1.0),
                    c.accent,
                    c,
                );
            });

            ui.add_space(12.0);

            let max_h = (ctx.content_rect().height() - 370.0).clamp(120.0, 260.0);
            egui::ScrollArea::vertical()
                .max_height(max_h)
                .min_scrolled_height(max_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Grid::new("res_grid")
                        .striped(true)
                        .num_columns(6)
                        .spacing([12.0, 6.0])
                        .show(ui, |ui| {
                            for h in [
                                "Scheda",
                                "Stato",
                                "RAM",
                                "Inattiva",
                                "Protezione",
                                "Controllo",
                            ] {
                                ui.label(
                                    egui::RichText::new(h).size(11.5).strong().color(c.text_dim),
                                );
                            }
                            ui.end_row();
                            for r in &info.rows {
                                let title: String = r.title.chars().take(32).collect();
                                ui.label(egui::RichText::new(title).size(12.5).color(c.text));
                                let (st_txt, st_col) = match r.state {
                                    TabState::Active => (
                                        "● Attiva",
                                        if c.dark {
                                            Color32::from_rgb(0x34, 0xD3, 0x99)
                                        } else {
                                            Color32::from_rgb(0x05, 0x7A, 0x55)
                                        },
                                    ),
                                    TabState::Frozen => ("❄ Congelata", c.accent),
                                    TabState::Hibernated => ("☾ Ibernata", c.text_dim),
                                };
                                ui.label(egui::RichText::new(st_txt).size(12.0).color(st_col));
                                ui.label(
                                    egui::RichText::new(if r.state == TabState::Hibernated {
                                        "0 MB".to_string()
                                    } else {
                                        format!("{:.0} MB", r.est_mb)
                                    })
                                    .size(12.0)
                                    .monospace(),
                                );
                                ui.label(
                                    egui::RichText::new(format!("{} s", r.idle_s))
                                        .size(12.0)
                                        .color(c.text_dim),
                                );
                                ui.label(
                                    egui::RichText::new(r.protected.unwrap_or("—"))
                                        .size(11.5)
                                        .color(c.text_dim),
                                );
                                ui.horizontal(|ui| {
                                    if ui.small_button("Congela").clicked() {
                                        out.push(Action::FreezeTab(r.id));
                                    }
                                    if ui.small_button("Iberna").clicked() {
                                        out.push(Action::HibernateTab(r.id));
                                    }
                                    if ui.small_button("Chiudi").clicked() {
                                        out.push(Action::CloseTab(r.id));
                                    }
                                });
                                ui.end_row();
                            }
                        });
                });

            if let Some((head, more)) = info.predictor.split_first() {
                ui.add_space(10.0);
                ui.label(egui::RichText::new(head).size(12.5).strong().color(c.text));
                for line in more {
                    ui.add(
                        egui::Label::new(egui::RichText::new(line).size(11.5).color(c.text_dim))
                            .wrap(),
                    );
                }
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let btn = egui::Button::new(
                    egui::RichText::new("Iberna schede inattive")
                        .strong()
                        .color(c.accent),
                )
                .fill(c.accent.gamma_multiply(0.16))
                .stroke(Stroke::new(1.0, c.accent));
                if ui.add(btn).clicked() {
                    out.push(Action::HibernateInactive);
                }
            });
        });
    open
}

#[allow(clippy::too_many_arguments)]
fn metric_card(
    ui: &mut egui::Ui,
    width: f32,
    label: &str,
    big: &str,
    sub: &str,
    progress: f32,
    bar_col: Color32,
    c: &Colors,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 68.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(3), c.bg);
    p.rect_stroke(
        rect,
        CornerRadius::same(3),
        Stroke::new(1.0, c.border),
        StrokeKind::Inside,
    );
    p.text(
        pos2(rect.left() + 12.0, rect.top() + 14.0),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(10.0),
        c.text_dim,
    );
    p.text(
        pos2(rect.left() + 12.0, rect.top() + 33.0),
        Align2::LEFT_CENTER,
        big,
        FontId::proportional(16.5),
        c.text,
    );
    p.text(
        pos2(rect.left() + 12.0, rect.top() + 50.0),
        Align2::LEFT_CENTER,
        sub,
        FontId::proportional(10.8),
        c.text_dim,
    );
    let bar_bg = Rect::from_min_max(
        pos2(rect.left() + 10.0, rect.bottom() - 6.0),
        pos2(rect.right() - 10.0, rect.bottom() - 3.0),
    );
    p.rect_filled(bar_bg, CornerRadius::same(2), c.border);
    let fill_w = bar_bg.width() * progress;
    if fill_w > 1.0 {
        let bar_fg = Rect::from_min_size(bar_bg.min, Vec2::new(fill_w, bar_bg.height()));
        p.rect_filled(bar_fg, CornerRadius::same(2), bar_col);
    }
}
