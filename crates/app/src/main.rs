//! Chrust entry point.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![deny(unsafe_op_in_unsafe_fn)]

mod app;
mod cloud;
mod dialogs;
mod features;
mod fixtures;
mod install;
mod library;
mod resources;
mod selftest;
mod setup_ui;
mod single_instance;
mod tray;
mod updater;
mod winstyle;

use common::paths::AppPaths;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// Istante di avvio del processo, per i tempi di avvio nel log.
static PROCESS_START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// Scrive nel log quanto e' passato dall'avvio (una volta per fase).
pub fn mark_startup(phase: &'static str) {
    use std::sync::Mutex;
    static SEEN: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let Some(t0) = PROCESS_START.get() else {
        return;
    };
    if let Ok(mut seen) = SEEN.lock()
        && !seen.contains(&phase)
    {
        seen.push(phase);
        tracing::info!("avvio: {phase} dopo {} ms", t0.elapsed().as_millis());
    }
}

/// Parsed command line.
#[derive(Debug, Default, Clone)]
pub struct Cli {
    pub selftest: bool,
    pub phase: u32,
    pub report: Option<std::path::PathBuf>,
    pub verbose: bool,
    pub url: Option<String>,
    pub uninstall: bool,
    pub portable: bool,
    pub install: bool,
    pub setup: bool,
    pub silent: bool,
    /// Avvio automatico con Windows: parte nascosto nell'area di notifica.
    pub background: bool,
    /// Avvio della nuova versione dopo un aggiornamento: riapre le schede.
    pub after_update: bool,
    /// Processo (vecchia versione) da attendere prima di partire.
    pub wait_pid: Option<u32>,
    /// Finestra aggiuntiva (scheda trascinata fuori): stesso profilo, nessuna sessione propria.
    pub new_window: bool,
    /// Posizione della finestra aggiuntiva (punti logici).
    pub window_pos: Option<(f32, f32)>,
}

impl Cli {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Self {
        let mut cli = Cli::default();
        let mut it = args.into_iter().skip(1);
        while let Some(a) = it.next() {
            match a.as_str() {
                "--selftest" => cli.selftest = true,
                "--verbose" => cli.verbose = true,
                "--uninstall" => cli.uninstall = true,
                "--portable" => cli.portable = true,
                "--install" => cli.install = true,
                "--setup" => cli.setup = true,
                "--silent" => cli.silent = true,
                "--background" => cli.background = true,
                "--after-update" => cli.after_update = true,
                "--wait-pid" => cli.wait_pid = it.next().and_then(|v| v.parse().ok()),
                "--new-window" => cli.new_window = true,
                "--window-pos" => {
                    cli.window_pos = it.next().and_then(|v| {
                        let (x, y) = v.split_once(',')?;
                        let (x, y) = (x.trim().parse::<f32>().ok()?, y.trim().parse::<f32>().ok()?);
                        (x.is_finite() && y.is_finite()).then_some((x, y))
                    });
                }
                // l'indirizzo segue sempre `--url`: non puo' essere scambiato per un'opzione
                "--url" => cli.url = it.next(),
                "--phase" => cli.phase = it.next().and_then(|v| v.parse().ok()).unwrap_or(0),
                "--report" => cli.report = it.next().map(Into::into),
                other if !other.starts_with("--") => cli.url = Some(other.to_string()),
                _ => {}
            }
        }
        cli
    }
}

fn crash_dialog(report: &std::path::Path) {
    let msg = format!(
        "{} ha riscontrato un errore imprevisto.\nReport salvato in:\n{}",
        common::APP_NAME,
        report.display()
    );
    eprintln!("{msg}");
    install::alert_error("Errore Chrust", &msg);
}

fn run_uninstall(silent: bool) -> anyhow::Result<()> {
    let data = AppPaths::standard()?;
    let wipe = !silent
        && install::confirm(
            "Disinstalla Chrust",
            "Eliminare anche i dati utente (cronologia, segnalibri, archivio password)?",
        );
    install::uninstall(wipe.then(|| data.root()))
}

/// Propone installazione o aggiornamento quando l'exe non gira dalla cartella di installazione.
/// Restituisce true se e stata avviata la copia installata e questo processo deve terminare.
fn offer_install(paths: &AppPaths, cli: &Cli) -> anyhow::Result<bool> {
    if install::is_running_installed() {
        return Ok(false);
    }
    let marker = paths.root().join("no-install-prompt");
    let update = install::is_newer_than_installed();
    let fresh = install::installed_version().is_none();
    if !update && (!fresh || marker.exists()) {
        return Ok(false);
    }
    setup_ui::run_setup(cli, false)?;
    Ok(true)
}

/// True nel processo di una finestra aggiuntiva (scheda trascinata fuori).
static SECONDARY: AtomicBool = AtomicBool::new(false);

pub fn is_secondary_window() -> bool {
    SECONDARY.load(Ordering::Relaxed)
}

/// Apre `url` in una nuova finestra Chrust (nuovo processo sullo stesso profilo `root`).
pub fn spawn_window(
    root: &std::path::Path,
    engine_args: &str,
    url: &str,
    pos: Option<(f32, f32)>,
) -> std::io::Result<std::process::Child> {
    let exe = std::env::current_exe()?;
    let mut cmd = std::process::Command::new(exe);
    cmd.env("CHRUST_DATA_DIR", root)
        .env("CHRUST_ENGINE_ARGS", engine_args)
        .arg("--new-window");
    if let Some((x, y)) = pos {
        cmd.arg("--window-pos").arg(format!("{x:.0},{y:.0}"));
    }
    cmd.arg("--url").arg(url).spawn()
}

fn main() -> anyhow::Result<()> {
    let started = Instant::now();
    let _ = PROCESS_START.set(started);
    let cli = Cli::parse(std::env::args());
    SECONDARY.store(cli.new_window && !cli.selftest, Ordering::Relaxed);
    if let Some(pid) = cli.wait_pid {
        updater::wait_for_exit(pid, std::time::Duration::from_secs(60));
    }
    install::cleanup_old_binaries();
    if !cli.selftest && !cli.new_window {
        updater::cleanup_beside_exe();
    }
    if cli.install {
        let _ = install::ensure_webview2_runtime(|_| {});
        install::install()?;
        return Ok(());
    }
    if cli.uninstall {
        return run_uninstall(cli.silent);
    }
    let explicit_setup =
        cli.setup || (!cli.selftest && !cli.portable && install::is_setup_exe_name());
    if explicit_setup {
        return setup_ui::run_setup(&cli, true);
    }
    let paths = if cli.selftest {
        let dir = std::env::temp_dir().join(format!("Chrust-selftest-{}", std::process::id()));
        AppPaths::with_root(dir)
    } else if let Some(dir) = std::env::var_os("CHRUST_DATA_DIR").filter(|d| !d.is_empty()) {
        // profilo separato (misure e prove senza toccare quello abituale)
        AppPaths::with_root(std::path::PathBuf::from(dir))
    } else {
        AppPaths::standard()?
    };
    paths.ensure()?;
    if cli.selftest {
        // Custom filter used by the self-test (cosmetic rule on a local host).
        std::fs::create_dir_all(paths.filters())?;
        std::fs::write(
            paths.filters().join("user.txt"),
            "ads.localhost##.selftest-ad\n",
        )?;
    }
    let _log = common::logging::init(&paths.logs(), cli.verbose)?;
    common::logging::install_panic_hook(paths.logs(), crash_dialog);
    tracing::info!(
        "{} {} starting",
        common::APP_NAME,
        env!("CARGO_PKG_VERSION")
    );

    if !cli.selftest && !cli.new_window {
        let url = cli.url.clone().unwrap_or_default();
        if single_instance::forward_to_running(&paths, &url) {
            tracing::info!("handed over to the running instance");
            return Ok(());
        }
    }

    if cli.after_update && install::is_running_installed() {
        install::refresh_registration();
    }
    mark_startup("istanza unica");
    if !cli.selftest
        && !cli.portable
        && !cli.after_update
        && !cli.new_window
        && offer_install(&paths, &cli)?
    {
        return Ok(());
    }
    mark_startup("controllo installazione");

    // §3.13: WebView2 Runtime must be present; auto-install if missing on a friend's PC.
    if engine::runtime_version().is_err()
        && let Err(e) = install::ensure_webview2_runtime(|_| {})
    {
        let msg = format!(
            "{} richiede Microsoft Edge WebView2 Runtime e il download automatico non è riuscito:\n{e:#}\n\nScaricalo da: https://developer.microsoft.com/microsoft-edge/webview2/",
            common::APP_NAME
        );
        if !cli.selftest {
            install::alert_error("Componente mancante — Chrust", &msg);
        }
        return Err(anyhow::anyhow!("WebView2 Runtime assente: {e}"));
    }

    mark_startup("WebView2 Runtime");
    let test_cfg = if cli.selftest {
        let dir = fixtures::find_fixture_dir()
            .ok_or_else(|| anyhow::anyhow!("tests/fixtures non trovata"))?;
        Some(fixtures::FixtureServer::start(dir)?)
    } else {
        None
    };

    let (url_tx, url_rx) = crossbeam_channel::unbounded();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(common::APP_NAME)
        .with_decorations(false)
        .with_inner_size([1000.0, 680.0])
        .with_min_inner_size([480.0, 320.0])
        .with_visible(!cli.background || cli.selftest);
    if let Some((x, y)) = cli.window_pos {
        viewport = viewport.with_position([x, y]);
    }
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/chrust_icon.png"))
    {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let paths_for_app = paths.clone();
    let phase = cli.phase;
    let report = cli.report.clone();
    let initial = cli.url.clone();
    let selftest_mode = cli.selftest;
    let background = cli.background && !cli.selftest;
    let after_update = cli.after_update && !cli.selftest && !cli.new_window;
    let listen = !selftest_mode && !cli.new_window;
    eframe::run_native(
        common::APP_NAME,
        options,
        Box::new(move |cc| {
            mark_startup("finestra e OpenGL");
            if listen {
                let wake = cc.egui_ctx.clone();
                if let Err(e) =
                    single_instance::listen(&paths_for_app, url_tx, move || wake.request_repaint())
                {
                    tracing::warn!("single-instance listener failed: {e}");
                }
            }
            let test = test_cfg.map(|fx| selftest::SelfTest::new(phase, fx, report, started));
            let mut app = app::BrowserApp::new(&cc.egui_ctx, paths_for_app, url_rx, test, initial);
            mark_startup("stato del browser");
            if after_update {
                app.after_update();
            } else if background {
                app.start_in_tray();
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;

    if cli.selftest {
        let code = selftest::EXIT_CODE.load(Ordering::SeqCst);
        // i log del selftest restano accanto al report (la cartella temporanea viene cancellata)
        if let Some(dir) = cli.report.as_deref().and_then(std::path::Path::parent) {
            let out = dir.join("selftest-logs");
            let _ = std::fs::create_dir_all(&out);
            if let Ok(list) = std::fs::read_dir(paths.logs()) {
                for f in list.flatten() {
                    let _ = std::fs::copy(f.path(), out.join(f.file_name()));
                }
            }
        }
        let _ = std::fs::remove_dir_all(paths.root());
        std::process::exit(code);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Cli;

    #[test]
    fn parses_args() {
        let a = ["x", "--selftest", "--phase", "3", "https://a.b"].map(String::from);
        let c = Cli::parse(a);
        assert!(c.selftest);
        assert_eq!(c.phase, 3);
        assert_eq!(c.url.as_deref(), Some("https://a.b"));
        let u = Cli::parse(["x", "--after-update", "--wait-pid", "42"].map(String::from));
        assert!(u.after_update && u.url.is_none());
        assert_eq!(u.wait_pid, Some(42));
    }
}
