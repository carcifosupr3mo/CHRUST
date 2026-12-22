//! Chrust entry point.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![deny(unsafe_op_in_unsafe_fn)]

mod agent_link;
mod app;
mod cloud;
mod dialogs;
mod features;
mod fixtures;
mod health;
mod install;
mod library;
mod lookalike;
mod mdexport;
mod reaper;
mod resources;
mod selftest;
mod setup_ui;
mod shared_session;
mod single_instance;
mod snapshot;
mod startup;
mod textdiff;
mod tray;
mod update_guard;
mod updater;
mod webapps;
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
    /// Vecchia versione in attesa che la nuova confermi di funzionare (`update_guard`).
    pub watch_update: bool,
    /// Vecchia versione chiamata a riprendere il suo posto.
    pub restore_update: bool,
    /// Riavvio dopo un aggiornamento annullato: versione che non si e' avviata.
    pub update_failed: Option<String>,
    /// Processo (vecchia versione) da attendere prima di partire.
    pub wait_pid: Option<u32>,
    /// Solo selftest: gruppo di prove da eseguire da solo (es. "crash").
    pub group: Option<String>,
    /// Avvio senza userscript, CSS personali, regole ed estensioni.
    pub safe_mode: bool,
    /// Scheda che la finestra aggiuntiva mostra all'apertura (uid).
    pub show_tab: Option<String>,
    /// Workspace della finestra aggiuntiva.
    pub workspace: Option<String>,
    /// Identita' con cui aprire `--url`.
    pub identity: Option<String>,
    /// Finestra aggiuntiva: stesso profilo e stesse schede della principale.
    pub new_window: bool,
    /// Finestra di un sito usato come app (`webapps`).
    pub app: Option<String>,
    /// Cartella dei dati, per i collegamenti creati da un profilo che non e' quello abituale.
    pub data_dir: Option<std::path::PathBuf>,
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
                "--watch-update" => cli.watch_update = true,
                "--restore-update" => cli.restore_update = true,
                "--update-failed" => {
                    cli.update_failed = it.next().filter(|v| {
                        v.len() <= 32 && v.chars().all(|c| c.is_ascii_digit() || c == '.')
                    });
                }
                "--wait-pid" => cli.wait_pid = it.next().and_then(|v| v.parse().ok()),
                "--new-window" => cli.new_window = true,
                "--safe-mode" => cli.safe_mode = true,
                "--identity" => cli.identity = it.next(),
                "--app" => cli.app = it.next().filter(|v| webapps::valid_id(v)),
                "--data-dir" => cli.data_dir = it.next().map(Into::into),
                "--tab" => {
                    cli.show_tab = it
                        .next()
                        .filter(|u| u.len() == 32 && u.bytes().all(|b| b.is_ascii_hexdigit()));
                }
                "--workspace" => cli.workspace = it.next(),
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
                "--group" => cli.group = it.next(),
                other if !other.starts_with("--") => cli.url = Some(other.to_string()),
                _ => {}
            }
        }
        cli
    }
}

/// Vero nel processo del selftest: un errore termina subito, senza finestre in attesa di clic.
static SELFTEST: AtomicBool = AtomicBool::new(false);

fn crash_dialog(report: &std::path::Path) {
    // con un aggiornamento in prova il sorvegliante ripristina la versione precedente: nessuna
    // finestra deve trattenerlo
    if update_guard::on_trial() || SELFTEST.load(Ordering::Relaxed) {
        eprintln!("{}", std::fs::read_to_string(report).unwrap_or_default());
        std::process::exit(101);
    }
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
/// Le finestre aggiuntive usano lo stesso ambiente WebView2: stesso supporto alle estensioni.
pub static EXTENSIONS: AtomicBool = AtomicBool::new(false);

fn extensions_flag() -> &'static str {
    if EXTENSIONS.load(Ordering::Relaxed) {
        "1"
    } else {
        "0"
    }
}

pub fn is_selftest() -> bool {
    SELFTEST.load(Ordering::Relaxed)
}

pub fn is_secondary_window() -> bool {
    SECONDARY.load(Ordering::Relaxed)
}

fn selftest_dir() -> Option<std::path::PathBuf> {
    // solo una cartella di prova: mai il profilo vero
    std::env::var_os("CHRUST_SELFTEST_DIR")
        .map(std::path::PathBuf::from)
        .filter(|d| {
            d.is_absolute()
                && d.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("Chrust-selftest-"))
        })
}

/// Cartella dei dati: quella abituale, quella indicata da `CHRUST_DATA_DIR` (misure e prove
/// senza toccare il profilo vero) o una temporanea per il selftest.
fn data_paths(selftest: bool) -> anyhow::Result<AppPaths> {
    if selftest {
        // stessa cartella in due avvii: prove di cio' che deve restare dopo il riavvio
        if let Some(dir) = selftest_dir() {
            return Ok(AppPaths::with_root(dir));
        }
        let dir = std::env::temp_dir().join(format!("Chrust-selftest-{}", std::process::id()));
        // resti di una prova interrotta che aveva lo stesso numero di processo
        let _ = std::fs::remove_dir_all(&dir);
        return Ok(AppPaths::with_root(dir));
    }
    match std::env::var_os("CHRUST_DATA_DIR").filter(|d| !d.is_empty()) {
        Some(dir) => Ok(AppPaths::with_root(std::path::PathBuf::from(dir))),
        None => Ok(AppPaths::standard()?),
    }
}

/// Riavvia Chrust con `args` appena questo processo si chiude (il chiamante deve uscire).
pub fn restart(root: &std::path::Path, args: &[&str]) -> std::io::Result<()> {
    let mut cmd = std::process::Command::new(std::env::current_exe()?);
    if !install::is_running_installed() {
        cmd.arg("--portable");
    }
    cmd.env("CHRUST_DATA_DIR", root)
        .args(args)
        .args(["--wait-pid", &std::process::id().to_string()])
        .spawn()
        .map(|_| ())
}

/// Nuova finestra Chrust (nuovo processo sullo stesso profilo `root`) nel workspace indicato.
/// Mostra la scheda `tab` (uid); se non la trova, o senza `tab`, apre `url`.
pub fn spawn_window(
    root: &std::path::Path,
    engine_args: &str,
    url: &str,
    pos: Option<(f32, f32)>,
    identity: &str,
    workspace: &str,
    tab: Option<&str>,
) -> std::io::Result<std::process::Child> {
    let exe = std::env::current_exe()?;
    let mut cmd = std::process::Command::new(exe);
    cmd.env("CHRUST_DATA_DIR", root)
        .env("CHRUST_ENGINE_ARGS", engine_args)
        .env("CHRUST_ENGINE_EXTENSIONS", extensions_flag())
        .arg("--new-window");
    if let Some((x, y)) = pos {
        cmd.arg("--window-pos").arg(format!("{x:.0},{y:.0}"));
    }
    if !identity.is_empty() {
        cmd.arg("--identity").arg(identity);
    }
    if !workspace.is_empty() {
        cmd.arg("--workspace").arg(workspace);
    }
    if let Some(uid) = tab {
        cmd.arg("--tab").arg(uid);
    }
    cmd.arg("--url").arg(url).spawn()
}

/// Finestra di un'app: false se l'app era gia' aperta (o non c'e') e questo processo finisce.
fn enter_app(cli: &mut Cli, paths: &AppPaths) -> bool {
    let Some(id) = cli.app.clone() else {
        return true;
    };
    let on = common::settings::Settings::load(&paths.settings())
        .0
        .web_apps;
    let app = match webapps::enter(paths, &id) {
        Ok(a) => a,
        Err(e) => {
            install::alert_error("Chrust", &e);
            return false;
        }
    };
    if !on {
        // funzione spenta: il collegamento apre il sito in una scheda normale
        cli.app = None;
        cli.url.get_or_insert_with(|| app.url.clone());
        return true;
    }
    if cli.url.is_none() && single_instance::send(paths, &webapps::lock_name(&id), "") {
        return false;
    }
    cli.new_window = true;
    cli.identity = Some(app.identity.clone()).filter(|i| !i.is_empty());
    SECONDARY.store(true, Ordering::Relaxed);
    true
}

fn main() -> anyhow::Result<()> {
    let started = Instant::now();
    let _ = PROCESS_START.set(started);
    // avviato da Claude Code: solo il ponte, senza finestra, dati o log
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some((source, lock)) = agent_link::bridge_args(&args) {
        agent_link::bridge(source, &lock);
        return Ok(());
    }
    let mut cli = Cli::parse(std::env::args());
    SELFTEST.store(cli.selftest, Ordering::Relaxed);
    SECONDARY.store(cli.new_window && !cli.selftest, Ordering::Relaxed);
    if cli.watch_update || cli.restore_update {
        let paths = data_paths(false)?;
        paths.ensure()?;
        return if cli.watch_update {
            update_guard::watch(&paths, cli.wait_pid)
        } else {
            update_guard::restore(&paths, cli.wait_pid)
        };
    }
    if let Some(pid) = cli.wait_pid {
        updater::wait_for_exit(pid, std::time::Duration::from_secs(60));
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
    // i collegamenti di Chrust cominciano cosi': un indirizzo aperto da un altro programma non
    // puo' indicare una cartella, ne' una di rete
    let ours = std::env::args().nth(1).as_deref() == Some("--portable");
    let local = |d: &std::path::PathBuf| {
        d.is_absolute() && !d.as_os_str().to_string_lossy().starts_with("\\\\") && d.is_dir()
    };
    let paths = match cli.data_dir.clone().filter(|d| ours && local(d)) {
        Some(d) if cli.app.is_some() => AppPaths::with_root(d),
        _ => data_paths(cli.selftest)?,
    };
    paths.ensure()?;
    if !enter_app(&mut cli, &paths) {
        return Ok(());
    }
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
        // aggiornamento in corso: i dati sono del sorvegliante e della versione che ha avviato;
        // questo avvio (un link, un secondo clic) aspetta e poi le passa l'indirizzo
        let t0 = Instant::now();
        while !cli.after_update
            && update_guard::being_watched(&paths)
            && t0.elapsed() < std::time::Duration::from_secs(300)
        {
            if single_instance::forward_to_running(&paths, &url) {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        if single_instance::forward_to_running(&paths, &url) {
            tracing::info!("handed over to the running instance");
            return Ok(());
        }
        match update_guard::on_start(&paths, cli.after_update) {
            update_guard::Start::Leave => return Ok(()),
            // finche' la nuova versione non conferma, la vecchia deve poter tornare
            update_guard::Start::Trial => {}
            update_guard::Start::Normal => {
                install::cleanup_old_binaries();
                updater::cleanup_beside_exe();
            }
        }
    }
    #[cfg(feature = "update-test")]
    updater::simulate_fault("avvio", &paths);

    if (!cli.selftest || selftest_dir().is_some()) && !cli.new_window {
        // con un'altra finestra aperta (un'app) i file sono in uso: niente riparazioni
        if reaper::running(&paths).is_none() {
            health::at_start(&paths, startup::interrupted(&paths));
        }
        // durante la prova di un aggiornamento decide il sorvegliante, non la modalita' sicura
        let automatic = !update_guard::on_trial()
            && common::settings::Settings::load(&paths.settings())
                .0
                .safe_mode_auto;
        startup::begin(&paths, cli.safe_mode, automatic);
    }

    let replaced = cli.after_update || cli.update_failed.is_some();
    if replaced && install::is_running_installed() {
        install::refresh_registration();
    }
    mark_startup("istanza unica");
    if !cli.selftest
        && !cli.portable
        && !replaced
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

    reaper::start(&paths);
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
    let web_app = webapps::current().filter(|_| cli.app.is_some());
    if let Some(app) = web_app {
        viewport = viewport.with_title(&app.name);
        let png = std::fs::read(webapps::png_path(&paths, &app.id)).unwrap_or_default();
        if let Ok(icon) = eframe::icon_data::from_png_bytes(&png) {
            viewport = viewport.with_icon(icon);
        }
        if let Some(size) = webapps::read_size(&paths, &app.id) {
            viewport = viewport.with_inner_size(size);
        }
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let paths_for_app = paths.clone();
    let phase = cli.phase;
    let report = cli.report.clone();
    let group = cli.group.clone();
    let initial = cli.url.clone().or(web_app.map(|a| a.url.clone()));
    let app_channel = web_app
        .filter(|_| cli.url.is_none())
        .map(|a| webapps::lock_name(&a.id));
    let identity = cli.identity.clone().filter(|_| cli.new_window);
    let show_tab = cli.show_tab.clone().filter(|_| cli.new_window);
    let workspace = cli.workspace.clone().filter(|_| cli.new_window);
    let selftest_mode = cli.selftest;
    let background = cli.background && !cli.selftest;
    let after_update = cli.after_update && !cli.selftest && !cli.new_window;
    let update_failed = cli.update_failed.clone().filter(|_| !cli.new_window);
    // il gruppo "app" prova anche i collegamenti che tornano alla finestra principale
    let listen = (!selftest_mode || cli.group.as_deref() == Some("app")) && !cli.new_window;
    eframe::run_native(
        common::APP_NAME,
        options,
        Box::new(move |cc| {
            mark_startup("finestra e OpenGL");
            if let Some(name) = &app_channel {
                let wake = cc.egui_ctx.clone();
                let _ = single_instance::listen_as(&paths_for_app, name, url_tx, move || {
                    wake.request_repaint()
                });
            } else if listen {
                let wake = cc.egui_ctx.clone();
                if let Err(e) =
                    single_instance::listen(&paths_for_app, url_tx, move || wake.request_repaint())
                {
                    tracing::warn!("single-instance listener failed: {e}");
                }
            }
            let test =
                test_cfg.map(|fx| selftest::SelfTest::new(phase, group, fx, report, started));
            let mut app = app::BrowserApp::new(
                &cc.egui_ctx,
                paths_for_app,
                url_rx,
                test,
                initial,
                workspace.as_deref(),
                show_tab.as_deref(),
            );
            if let Some(i) = &identity {
                app.use_identity(i);
            }
            mark_startup("stato del browser");
            if after_update {
                app.after_update();
            } else if let Some(v) = &update_failed {
                app.after_failed_update(v);
            } else if background {
                app.start_in_tray();
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    if !cli.new_window {
        // da qui un nuovo avvio e' un'istanza sua, non passa l'indirizzo a questa che finisce
        single_instance::stop(&paths);
    }
    // chiusa normalmente dall'utente: la nuova versione ha funzionato
    update_guard::confirm(&paths);
    if (!cli.selftest || selftest_dir().is_some()) && !cli.new_window {
        startup::succeeded(&paths);
    }
    reaper::finish(&paths);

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
        if selftest_dir().is_none() {
            let _ = std::fs::remove_dir_all(paths.root());
        }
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
        let f = Cli::parse(["x", "--update-failed", "1.6.0"].map(String::from));
        assert_eq!(f.update_failed.as_deref(), Some("1.6.0"));
        let f = Cli::parse(["x", "--update-failed", "<b>1"].map(String::from));
        assert!(f.update_failed.is_none());
    }
}
