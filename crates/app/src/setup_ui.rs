//! Installer grafico standalone (`Chrust-Setup.exe` o `--setup`): verifica/installa
//! automaticamente Microsoft Edge WebView2 Runtime, copia Chrust, crea i collegamenti
//! Desktop/Menu Start (compatibili con OneDrive) e avvia il browser.

use crate::Cli;
use crate::install::{self, InstallOptions};
use crossbeam_channel::{Receiver, Sender, unbounded};
use egui::{Align2, Color32, CornerRadius, FontId, RichText, Sense, Vec2, pos2};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use ui::ThemeMode;
use ui::{theme, widgets};

enum StepMsg {
    Progress { frac: f32, label: String },
    Done(Result<PathBuf, String>),
    PortableReady(Result<(), String>),
}

pub fn run_setup(cli: &Cli, explicit_setup_exe: bool) -> anyhow::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Installazione di Chrust")
        .with_inner_size([530.0, 470.0])
        .with_min_inner_size([500.0, 450.0])
        .with_resizable(false)
        .with_maximize_button(false);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/chrust_icon.png"))
    {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let url = cli.url.clone();
    eframe::run_native(
        "Installazione di Chrust",
        options,
        Box::new(move |cc| {
            crate::winstyle::install_fonts(&cc.egui_ctx);
            Ok(Box::new(SetupApp::new(
                &cc.egui_ctx,
                url,
                explicit_setup_exe,
            )))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}

struct SetupApp {
    logo: Option<egui::TextureHandle>,
    webview_ver: Option<String>,
    existing_ver: Option<String>,
    target_dir: String,
    desktop_shortcut: bool,
    start_menu_shortcut: bool,
    launch_after: bool,
    open_default_apps: bool,
    working: bool,
    frac: f32,
    status: String,
    error: Option<String>,
    finished_exe: Option<PathBuf>,
    finished_at: Option<Instant>,
    rx: Receiver<StepMsg>,
    tx: Sender<StepMsg>,
    initial_url: Option<String>,
    explicit_setup_exe: bool,
    dark: bool,
}

impl SetupApp {
    fn new(ctx: &egui::Context, initial_url: Option<String>, explicit_setup_exe: bool) -> Self {
        let logo = image::load_from_memory(include_bytes!("../assets/chrust_icon.png"))
            .ok()
            .map(|img| {
                let rgba = img.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let color_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                ctx.load_texture("setup_logo", color_img, egui::TextureOptions::LINEAR)
            });
        let webview_ver = engine::runtime_version().ok();
        let existing_ver = install::installed_version();
        let target_dir = install::install_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "%LOCALAPPDATA%\\Programs\\Chrust".into());
        let (tx, rx) = unbounded();
        Self {
            logo,
            webview_ver,
            existing_ver,
            target_dir,
            desktop_shortcut: true,
            start_menu_shortcut: true,
            launch_after: true,
            open_default_apps: false,
            working: false,
            frac: 0.0,
            status: String::new(),
            error: None,
            finished_exe: None,
            finished_at: None,
            rx,
            tx,
            initial_url,
            explicit_setup_exe,
            dark: true,
        }
    }

    fn start_install(&mut self, ctx: &egui::Context) {
        self.working = true;
        self.error = None;
        self.frac = 0.08;
        self.status = "Preparazione installazione...".into();
        let tx = self.tx.clone();
        let wake = ctx.clone();
        let opts = InstallOptions {
            desktop_shortcut: self.desktop_shortcut,
            start_menu_shortcut: self.start_menu_shortcut,
        };
        std::thread::Builder::new()
            .name("chrust-installer".into())
            .spawn(move || {
                let send = |frac: f32, label: &str| {
                    let _ = tx.send(StepMsg::Progress {
                        frac,
                        label: label.to_string(),
                    });
                    wake.request_repaint();
                };
                if let Err(e) = install::ensure_webview2_runtime(|msg| send(0.30, msg)) {
                    let _ = tx.send(StepMsg::Done(Err(format!("{e:#}"))));
                    wake.request_repaint();
                    return;
                }
                send(0.68, "Installazione di Chrust e creazione collegamenti...");
                let res = install::install_with(&opts).map_err(|e| format!("{e:#}"));
                send(1.0, "Installazione completata!");
                let _ = tx.send(StepMsg::Done(res));
                wake.request_repaint();
            })
            .ok();
    }

    fn start_portable(&mut self, ctx: &egui::Context) {
        self.working = true;
        self.error = None;
        self.frac = 0.25;
        self.status = "Verifica componenti per avvio portatile...".into();
        let tx = self.tx.clone();
        let wake = ctx.clone();
        std::thread::Builder::new()
            .name("chrust-portable-check".into())
            .spawn(move || {
                let res = install::ensure_webview2_runtime(|msg| {
                    let _ = tx.send(StepMsg::Progress {
                        frac: 0.55,
                        label: msg.to_string(),
                    });
                    wake.request_repaint();
                })
                .map(|_| ())
                .map_err(|e| format!("{e:#}"));
                let _ = tx.send(StepMsg::PortableReady(res));
                wake.request_repaint();
            })
            .ok();
    }

    fn launch_and_close(&self, exe: &std::path::Path, portable: bool, ctx: &egui::Context) {
        let mut cmd = std::process::Command::new(exe);
        if portable {
            cmd.arg("--portable");
        }
        if let Some(u) = &self.initial_url {
            cmd.arg(u);
        }
        let _ = cmd.spawn();
        if !portable && self.open_default_apps {
            let _ = std::process::Command::new("cmd")
                .args(["/C", "start", "", "ms-settings:defaultapps"])
                .spawn();
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl eframe::App for SetupApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                StepMsg::Progress { frac, label } => {
                    self.frac = frac;
                    self.status = label;
                }
                StepMsg::Done(Ok(exe)) => {
                    self.working = false;
                    self.frac = 1.0;
                    self.webview_ver = engine::runtime_version().ok();
                    self.finished_exe = Some(exe);
                    self.finished_at = Some(Instant::now());
                }
                StepMsg::Done(Err(e)) => {
                    self.working = false;
                    self.error = Some(e);
                }
                StepMsg::PortableReady(Ok(())) => {
                    self.working = false;
                    if !self.explicit_setup_exe
                        && let Ok(paths) = common::paths::AppPaths::standard()
                    {
                        let _ = std::fs::create_dir_all(paths.root());
                        let _ = std::fs::write(paths.root().join("no-install-prompt"), "");
                    }
                    if let Ok(me) = std::env::current_exe() {
                        self.launch_and_close(&me, true, &ctx);
                    }
                }
                StepMsg::PortableReady(Err(e)) => {
                    self.working = false;
                    self.error = Some(e);
                }
            }
        }

        if let (Some(exe), Some(at)) = (&self.finished_exe, self.finished_at)
            && self.launch_after
        {
            if at.elapsed() >= Duration::from_millis(550) {
                let exe = exe.clone();
                self.finished_at = None;
                self.launch_and_close(&exe, false, &ctx);
                return;
            }
            ctx.request_repaint_after(Duration::from_millis(120));
        }

        let colors = theme::palette(
            if self.dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            self.dark,
        );
        theme::apply(&ctx, &colors, 10);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(colors.bg)
                    .inner_margin(egui::Margin::symmetric(22, 18)),
            )
            .show(ui, |ui| {
                // Header con logo Chrust
                ui.horizontal(|ui| {
                    if let Some(tex) = &self.logo {
                        ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::splat(46.0)));
                        ui.add_space(10.0);
                    }
                    ui.vertical(|ui| {
                        let title = if self.existing_ver.is_some() {
                            format!("Aggiorna o Reinstalla Chrust v{}", install::VERSION)
                        } else {
                            format!("Installa Chrust Browser v{}", install::VERSION)
                        };
                        ui.label(RichText::new(title).size(18.0).strong().color(colors.text));
                        ui.label(
                            RichText::new(
                                "Configura automaticamente tutto il necessario e installa Chrust.",
                            )
                            .size(12.2)
                            .color(colors.text_dim),
                        );
                    });
                });
                ui.add_space(12.0);

                // Card Requisiti automatici
                widgets::card(ui, &colors, |ui| {
                    widgets::card_title(ui, &colors, "Componenti di sistema", None);
                    let ok = colors.ok();
                    widgets::row(
                        ui,
                        &colors,
                        "Motore Chrust (Rust 64-bit, 0 DLL esterne)",
                        None,
                        |ui| widgets::badge(ui, "Incluso", ok, ok.gamma_multiply(0.16)),
                    );
                    let (wv_txt, wv_col) = if let Some(v) = &self.webview_ver {
                        (format!("Pronto ({v})"), ok)
                    } else {
                        ("Auto-install (~2 MB)".to_string(), colors.accent)
                    };
                    widgets::row(
                        ui,
                        &colors,
                        "Microsoft Edge WebView2 Runtime",
                        Some(&self.target_dir),
                        |ui| {
                            widgets::badge(ui, &wv_txt, wv_col, wv_col.gamma_multiply(0.16));
                        },
                    );
                });

                // Card Opzioni
                widgets::card(ui, &colors, |ui| {
                    widgets::card_title(ui, &colors, "Opzioni di installazione", None);
                    ui.add_enabled_ui(!self.working && self.finished_exe.is_none(), |ui| {
                        widgets::row(ui, &colors, "Crea icona sul Desktop", None, |ui| {
                            widgets::switch(ui, &colors, "opt_desk", &mut self.desktop_shortcut);
                        });
                        widgets::row(ui, &colors, "Aggiungi al Menu Start", None, |ui| {
                            widgets::switch(
                                ui,
                                &colors,
                                "opt_start",
                                &mut self.start_menu_shortcut,
                            );
                        });
                        widgets::row(
                            ui,
                            &colors,
                            "Avvia Chrust al termine dell'installazione",
                            None,
                            |ui| {
                                widgets::switch(ui, &colors, "opt_launch", &mut self.launch_after);
                            },
                        );
                        widgets::row(
                            ui,
                            &colors,
                            "Imposta come browser predefinito di Windows",
                            None,
                            |ui| {
                                widgets::switch(
                                    ui,
                                    &colors,
                                    "opt_def",
                                    &mut self.open_default_apps,
                                );
                            },
                        );
                    });
                });

                if let Some(err) = &self.error {
                    ui.label(
                        RichText::new(format!("Errore: {err}"))
                            .size(12.0)
                            .color(Color32::from_rgb(0xF8, 0x71, 0x71)),
                    );
                    ui.add_space(4.0);
                }

                if self.working || self.finished_exe.is_some() {
                    let anim_p = ctx.animate_value_with_time(
                        egui::Id::NULL.with("setup_prog"),
                        self.frac.clamp(0.0, 1.0),
                        0.18,
                    );
                    let (bar, _) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 10.0), Sense::hover());
                    ui.painter()
                        .rect_filled(bar, CornerRadius::same(5), colors.surface_hover);
                    let fill_w = (bar.width() * anim_p).max(8.0);
                    let fill = egui::Rect::from_min_size(bar.min, Vec2::new(fill_w, bar.height()));
                    let bar_col = if self.finished_exe.is_some() {
                        colors.ok()
                    } else {
                        colors.accent
                    };
                    ui.painter()
                        .rect_filled(fill, CornerRadius::same(5), bar_col);
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(&self.status)
                            .size(12.2)
                            .color(colors.text_dim),
                    );
                    if let Some(exe) = self.finished_exe.clone()
                        && !self.launch_after
                    {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if widgets::primary_button(ui, &colors, "Avvia Chrust ora").clicked() {
                                self.launch_and_close(&exe, false, &ctx);
                            }
                            if widgets::secondary_button(ui, &colors, "Chiudi").clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        });
                    }
                } else {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let btn_label = if self.existing_ver.is_some() {
                            "Aggiorna e Installa ora"
                        } else {
                            "Installa Chrust ora"
                        };
                        let font = FontId::proportional(14.0);
                        let (r, resp) =
                            ui.allocate_exact_size(Vec2::new(230.0, 36.0), Sense::click());
                        let fill = if resp.hovered() {
                            colors.accent.gamma_multiply(0.88)
                        } else {
                            colors.accent
                        };
                        ui.painter().rect_filled(r, CornerRadius::same(9), fill);
                        ui.painter().text(
                            pos2(r.center().x, r.center().y),
                            Align2::CENTER_CENTER,
                            btn_label,
                            font,
                            Color32::WHITE,
                        );
                        if resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.start_install(&ctx);
                        }
                        ui.add_space(8.0);
                        if widgets::secondary_button(ui, &colors, "Usa senza installare").clicked()
                        {
                            self.start_portable(&ctx);
                        }
                    });
                }
            });
    }
}
