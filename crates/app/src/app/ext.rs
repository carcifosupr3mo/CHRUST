//! Collegamento delle pagine native (Impostazioni, Home, suggerimenti) alle funzioni reali:
//! impostazioni a runtime, comandi, finestre file native, download delle liste filtri,
//! suggerimenti live e caricamento dello sfondo della Home.

use super::*;
use common::settings::{HomeSite, ShortcutDef};
use crossbeam_channel::{Receiver, Sender};
use resource_mgr::{Profile, Thresholds};
use std::time::Duration;

type FilterMsg = Vec<(String, String)>;

pub(super) struct ExtState {
    pub suggest_tx: Sender<(String, Vec<String>)>,
    suggest_rx: Receiver<(String, Vec<String>)>,
    filters_tx: Sender<FilterMsg>,
    filters_rx: Receiver<FilterMsg>,
    pub filters_busy: bool,
    pub filters_status: Option<FilterMsg>,
    wallpaper_failed: Option<String>,
    /// Palette ricavata dalla foto della Home caricata.
    pub wallpaper_palette: Option<ui::theme::Palette>,
}

impl ExtState {
    pub fn new() -> Self {
        let (suggest_tx, suggest_rx) = crossbeam_channel::unbounded();
        let (filters_tx, filters_rx) = crossbeam_channel::unbounded();
        Self {
            suggest_tx,
            suggest_rx,
            filters_tx,
            filters_rx,
            filters_busy: false,
            filters_status: None,
            wallpaper_failed: None,
            wallpaper_palette: None,
        }
    }
}

pub(super) fn parse_hex_color(s: &str) -> [u8; 3] {
    ui::theme::parse_hex(s).map_or([0x1D, 0x4E, 0xD8], |c| [c.r(), c.g(), c.b()])
}

fn split_lines(v: &str) -> Vec<String> {
    v.lines()
        .map(|l| l.trim().to_ascii_lowercase())
        .filter(|l| !l.is_empty())
        .collect()
}

fn fmt_local(t: std::time::SystemTime, tz: i32) -> String {
    let ms = t
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    ui::pages::format_time(ms, tz)
}

/// Risposta di Google Autocomplete (`["q", ["s1", "s2"], ...]`) -> suggerimenti.
const MAX_WALLPAPER_BYTES: u64 = 50 * 1024 * 1024;

/// Nome file semplice (niente percorsi, ":" o ".."), con estensione immagine ammessa.
pub(super) fn valid_wallpaper_name(f: &str) -> bool {
    let ext_ok = f.rsplit_once('.').is_some_and(|(_, e)| {
        ["jpg", "jpeg", "png", "webp", "bmp"].contains(&e.to_ascii_lowercase().as_str())
    });
    ext_ok
        && !f.is_empty()
        && f.len() <= 80
        && !f.contains("..")
        && f.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

pub(super) fn parse_suggestions(body: &str) -> Vec<String> {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            v.get(1)?.as_array().map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .take(8)
                    .collect()
            })
        })
        .unwrap_or_default()
}

impl BrowserApp {
    pub(super) fn thresholds_for_settings(&self) -> Thresholds {
        let st = &self.feat.settings;
        match st.resource_profile.as_str() {
            "eco" => Profile::Eco.thresholds(),
            "balanced" => Profile::Balanced.thresholds(),
            "workstation" => Profile::Workstation.thresholds(),
            "custom" => Thresholds {
                soft_ms: u64::from(st.soft_minutes) * 60_000,
                hard_ms: u64::from(st.hard_minutes) * 60_000,
                ram_cap_mb: u64::from(st.ram_limit_mb),
            },
            _ => self.res.profile.thresholds(),
        }
    }

    /// Applica subito le impostazioni delle risorse al `ResourceManager`.
    pub(super) fn apply_resource_settings(&mut self) {
        let t = self.thresholds_for_settings();
        self.res.cfg.thresholds = t;
        let mut whitelist = self.feat.settings.hibernate_whitelist.clone();
        whitelist.extend(self.messaging_whitelist());
        whitelist.extend(self.auto.awake.iter().cloned());
        self.res.cfg.whitelist = whitelist;
        let st = &self.feat.settings;
        self.res.cfg.hibernate_pinned = !st.protect_pinned;
        self.res.cfg.protect_audio = st.protect_audio;
    }

    /// Chiamata a ogni frame: raccoglie i risultati dei thread in background.
    pub(super) fn ext_poll(&mut self, ctx: &egui::Context) {
        while let Ok((q, list)) = self.ext.suggest_rx.try_recv() {
            self.shell.live = list;
            self.shell.live_for = q;
        }
        while let Ok(status) = self.ext.filters_rx.try_recv() {
            self.ext.filters_busy = false;
            self.ext.filters_status = Some(status);
            self.feat.settings.filters_updated = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            self.feat.save();
            self.refresh_settings_view();
            self.shell.notice = Some("Liste filtri aggiornate".into());
        }
        // sfondo della Home: decodifica una sola volta quando serve
        if let Some(file) = self.shell.home.want_file.take()
            && self.ext.wallpaper_failed.as_deref() != Some(file.as_str())
            && let Err(e) = self.load_wallpaper(ctx, &file)
        {
            tracing::warn!("sfondo Home non caricato: {e}");
            self.ext.wallpaper_failed = Some(file);
            self.shell.notice = Some(format!("Sfondo non caricato: {e}"));
        }
    }

    pub(super) fn suggest_fetch(&mut self, q: String) {
        // doppio controllo lato app: solo con consenso e mai indirizzi/URL/email
        if !self.feat.settings.suggest_google || !ui::suggest::sendable_query(&q) {
            return;
        }
        let tx = self.ext.suggest_tx.clone();
        let ctx = self.ctx.clone();
        let spawn = std::thread::Builder::new()
            .name("suggest".into())
            .spawn(move || {
                let url = format!(
                    "https://suggestqueries.google.com/complete/search?client=firefox&q={}",
                    ui::omnibox::encode(&q)
                );
                let cfg = ureq::Agent::config_builder()
                    .timeout_global(Some(Duration::from_secs(3)))
                    .build();
                let agent: ureq::Agent = cfg.into();
                if let Ok(mut resp) = agent.get(&url).call()
                    && let Ok(body) = resp.body_mut().read_to_string()
                {
                    let list = parse_suggestions(&body);
                    if tx.send((q, list)).is_ok() {
                        ctx.request_repaint();
                    }
                }
            });
        if let Err(e) = spawn {
            tracing::warn!("thread suggerimenti non avviato: {e}");
        }
    }

    /// Carica `wallpapers\<file>` come texture (max 2560 px) e la passa alla Home.
    /// Palette calcolata di una foto (accanto alla foto, una per file).
    fn wallpaper_theme_cache(&self, file: &str) -> std::path::PathBuf {
        self.paths.wallpapers().join(format!("{file}.theme.toml"))
    }

    /// All'avvio: palette della foto attuale dalla cache (se corrisponde allo sfondo scelto).
    pub(super) fn load_cached_wallpaper_theme(&mut self) {
        let Some(file) = self.feat.settings.home_bg.strip_prefix("file:") else {
            return;
        };
        if !valid_wallpaper_name(file) {
            return;
        }
        let Ok(text) = std::fs::read_to_string(self.wallpaper_theme_cache(file)) else {
            return;
        };
        let (head, body) = text.split_once('\n').unwrap_or((&text, ""));
        if head.trim() == format!("# file:{file}")
            && let Ok(p) = ui::theme::Palette::from_toml(body)
        {
            self.ext.wallpaper_palette = Some(p);
            self.apply_wallpaper_theme();
        }
    }

    /// Colori dell'interfaccia dalla foto della Home, se l'opzione e' attiva.
    pub(super) fn apply_wallpaper_theme(&mut self) {
        let on = self.feat.settings.theme_from_wallpaper
            && self.feat.settings.home_bg.starts_with("file:");
        self.model.wallpaper_theme = if on { self.ext.wallpaper_palette } else { None };
        self.ctx.request_repaint();
    }

    pub(super) fn load_wallpaper(&mut self, ctx: &egui::Context, file: &str) -> Result<(), String> {
        if !valid_wallpaper_name(file) {
            return Err("nome file non valido".into());
        }
        let path = self.paths.wallpapers().join(file);
        let len = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
        if len > MAX_WALLPAPER_BYTES {
            return Err("immagine troppo grande (max 50 MB)".into());
        }
        let mut reader = image::ImageReader::open(&path)
            .and_then(image::ImageReader::with_guessed_format)
            .map_err(|e| e.to_string())?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16_384);
        limits.max_image_height = Some(16_384);
        limits.max_alloc = Some(512 * 1024 * 1024);
        reader.limits(limits);
        let img = reader.decode().map_err(|e| e.to_string())?;
        let img = if img.width() > 2560 || img.height() > 2560 {
            img.resize(2560, 2560, image::imageops::FilterType::Triangle)
        } else {
            img
        };
        let rgba = img.to_rgba8();
        let (w, h) = (rgba.width() as usize, rgba.height() as usize);
        let mut sum = 0.0f64;
        let mut n = 0u32;
        for px in rgba.pixels().step_by(31) {
            sum += 0.299 * f64::from(px[0]) + 0.587 * f64::from(px[1]) + 0.114 * f64::from(px[2]);
            n += 1;
        }
        let luma = (sum / f64::from(n.max(1)) / 255.0) as f32;
        let pal =
            ui::theme::palette_from_pixels(rgba.pixels().step_by(13).map(|p| [p[0], p[1], p[2]]));
        // cache: al prossimo avvio i colori arrivano subito, senza decodificare la foto
        let cache = format!("# file:{file}\n{}", pal.to_toml());
        let _ = common::fsutil::write_atomic(&self.wallpaper_theme_cache(file), cache.as_bytes());
        self.ext.wallpaper_palette = Some(pal);
        self.apply_wallpaper_theme();
        let color = egui::ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw());
        let tex = ctx.load_texture("home_wallpaper", color, egui::TextureOptions::LINEAR);
        self.shell
            .home
            .set_wallpaper(file.to_string(), tex, w as f32 / h.max(1) as f32, luma);
        self.ext.wallpaper_failed = None;
        Ok(())
    }

    fn import_wallpaper(&mut self, src: &std::path::Path) -> Result<String, String> {
        let ext = src
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .filter(|e| ["jpg", "jpeg", "png", "webp", "bmp"].contains(&e.as_str()))
            .ok_or("formato non supportato (jpg, png, webp, bmp)")?;
        let len = std::fs::metadata(src).map_err(|e| e.to_string())?.len();
        if len > MAX_WALLPAPER_BYTES {
            return Err("immagine troppo grande (max 50 MB)".into());
        }
        let dir = self.paths.wallpapers();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let name = format!("sfondo-{stamp}.{ext}");
        std::fs::copy(src, dir.join(&name)).map_err(|e| e.to_string())?;
        Ok(name)
    }

    fn remove_old_wallpaper(&self) {
        let Some(f) = self.feat.settings.home_bg.strip_prefix("file:") else {
            return;
        };
        // la stessa foto puo' essere lo sfondo di un altro workspace
        let used_elsewhere = self.model.workspaces.iter().any(|w| {
            w.id != self.model.active_ws
                && w.prefs.get("home_bg").and_then(|v| v.as_str())
                    == Some(self.feat.settings.home_bg.as_str())
        });
        if valid_wallpaper_name(f) && !used_elsewhere {
            let _ = std::fs::remove_file(self.paths.wallpapers().join(f));
            let _ = std::fs::remove_file(self.wallpaper_theme_cache(f));
        }
    }

    fn start_filter_update(&mut self) {
        if self.ext.filters_busy {
            return;
        }
        self.ext.filters_busy = true;
        let dir = self.paths.filters();
        let blocker = self.feat.adblock.clone();
        let tx = self.ext.filters_tx.clone();
        let ctx = self.ctx.clone();
        let tz = crate::cloud::tz_offset_minutes();
        let spawn = std::thread::Builder::new()
            .name("filters-update".into())
            .spawn(move || {
                let cfg = ureq::Agent::config_builder()
                    .timeout_global(Some(Duration::from_secs(60)))
                    // nemmeno un reindirizzamento porta la lista fuori da HTTPS
                    .https_only(true)
                    .build();
                let agent: ureq::Agent = cfg.into();
                let mut status: FilterMsg = Vec::new();
                let mut any = false;
                let _ = std::fs::create_dir_all(&dir);
                for (file, name, url) in crate::features::LIST_FILES {
                    let res = agent
                        .get(url)
                        .call()
                        .map_err(|e| e.to_string())
                        .and_then(|mut r| {
                            r.body_mut()
                                .with_config()
                                .limit(40 * 1024 * 1024)
                                .read_to_string()
                                .map_err(|e| e.to_string())
                        })
                        .and_then(|text| {
                            if text.len() > 10_000 && text.contains('!') {
                                Ok(text)
                            } else {
                                Err("risposta non valida".to_string())
                            }
                        });
                    match res {
                        Ok(text) => {
                            let tmp = dir.join(format!("{file}.tmp"));
                            if std::fs::write(&tmp, &text).is_ok()
                                && std::fs::rename(&tmp, dir.join(file)).is_ok()
                            {
                                any = true;
                                status.push((
                                    (*name).to_string(),
                                    format!(
                                        "Aggiornata {} ({:.1} MB)",
                                        fmt_local(std::time::SystemTime::now(), tz),
                                        text.len() as f64 / 1_048_576.0
                                    ),
                                ));
                            } else {
                                status.push(((*name).to_string(), "Errore di scrittura".into()));
                            }
                        }
                        Err(e) => {
                            status.push(((*name).to_string(), format!("Non aggiornata: {e}")))
                        }
                    }
                }
                if any {
                    crate::features::build_engine_from_dir(&dir, &blocker);
                }
                let _ = tx.send(status);
                ctx.request_repaint();
            });
        if let Err(e) = spawn {
            self.ext.filters_busy = false;
            tracing::warn!("thread liste filtri non avviato: {e}");
        }
    }

    fn filters_view(&self) -> FilterMsg {
        if let Some(s) = &self.ext.filters_status {
            return s.clone();
        }
        let tz = crate::cloud::tz_offset_minutes();
        crate::features::LIST_FILES
            .iter()
            .map(|(file, name, _)| {
                let status = std::fs::metadata(self.paths.filters().join(file))
                    .and_then(|m| m.modified())
                    .map_or_else(
                        |_| "Incorporata nell'applicazione".to_string(),
                        |t| format!("Scaricata {}", fmt_local(t, tz)),
                    );
                ((*name).to_string(), status)
            })
            .collect()
    }

    // ------------------------------------------------------------------- comandi
    pub fn cmd(&mut self, name: &str, arg: &str) {
        let hwnd = self.hwnd.unwrap_or(0);
        if self.tool_command(name, arg) {
            return;
        }
        match name {
            "page_wait" | "page_kill" | "page_reload" => {
                if let Ok(tab) = arg.parse() {
                    self.page_command(name, tab);
                }
            }
            "identity_create" | "identity_edit" | "identity_delete" => {
                self.identity_command(name, arg);
            }
            "settings_section" => {
                self.shell.show_settings_section(arg);
                self.apply(Action::OpenPage(ui::model::NativePage::Settings));
            }
            "center_query" => self.center_query(arg),
            "center_undo" => self.center_undo(),
            "go_tab" => self.go_to_tab(arg),
            "restart_normal" => {
                crate::startup::succeeded(&self.paths);
                self.save_session();
                match crate::restart(self.paths.root(), &[]) {
                    Ok(()) => {
                        let ctx = self.ctx.clone();
                        self.quit(&ctx);
                    }
                    Err(e) => self.shell.notice = Some(format!("Riavvio non riuscito: {e}")),
                }
            }
            "pick_download_dir" => {
                if let Some(dir) =
                    crate::dialogs::pick_folder(hwnd, "Scegli la cartella dei download")
                {
                    self.feat.settings.download_dir = dir.display().to_string();
                    self.engine.set_download_dir(dir);
                    self.feat.save();
                    self.shell.notice =
                        Some("Cartella download aggiornata (valida per le nuove schede)".into());
                }
            }
            "set_default_browser" => {
                let _ = common::sys::open_default_apps();
            }
            "pick_csv" => {
                if let Some(p) = crate::dialogs::open_file(
                    hwnd,
                    "Scegli un file CSV di password",
                    &[("File CSV (*.csv)", "*.csv"), ("Tutti i file", "*.*")],
                ) {
                    self.apply(Action::VaultImportCsv(p.display().to_string()));
                }
            }
            "pick_wallpaper" => {
                let Some(p) = crate::dialogs::open_file(
                    hwnd,
                    "Scegli un'immagine di sfondo",
                    &[
                        ("Immagini", "*.jpg;*.jpeg;*.png;*.webp;*.bmp"),
                        ("Tutti i file", "*.*"),
                    ],
                ) else {
                    return;
                };
                match self.import_wallpaper(&p) {
                    Ok(name) => {
                        let ctx = self.ctx.clone();
                        match self.load_wallpaper(&ctx, &name) {
                            Ok(()) => {
                                self.remove_old_wallpaper();
                                self.feat.settings.home_bg = format!("file:{name}");
                                if self.feat.settings.home_dim == 0 {
                                    self.feat.settings.home_dim = 30;
                                }
                                self.feat.save();
                                self.refresh_settings_view();
                            }
                            Err(e) => {
                                let _ = std::fs::remove_file(self.paths.wallpapers().join(&name));
                                self.shell.notice = Some(format!("Immagine non valida: {e}"));
                            }
                        }
                    }
                    Err(e) => self.shell.notice = Some(format!("Sfondo non importato: {e}")),
                }
            }
            "remove_wallpaper" => {
                self.remove_old_wallpaper();
                self.shell.home.clear_wallpaper();
                self.ext.wallpaper_palette = None;
                self.apply_wallpaper_theme();
                self.feat.settings.home_bg = "preset:aurora".into();
                self.feat.save();
                self.refresh_settings_view();
            }
            "update_filters" => {
                self.start_filter_update();
                self.refresh_settings_view();
            }
            "clear_data" => self.clear_data(arg),
            "ws_rename" => {
                let mut it = arg.split('\t');
                let (Some(id), Some(name), Some(color)) = (it.next(), it.next(), it.next()) else {
                    return;
                };
                if let Some(w) = self.model.workspaces.iter_mut().find(|w| w.id == id)
                    && !name.is_empty()
                {
                    w.name = name.to_string();
                    if !common::settings::WorkspaceDef::ICONS
                        .iter()
                        .any(|(n, _)| *n == w.icon)
                    {
                        w.icon = name
                            .chars()
                            .next()
                            .map_or("W".into(), |c| c.to_uppercase().to_string());
                    }
                    w.color = parse_hex_color(color);
                }
                self.save_workspaces();
                self.refresh_settings_view();
            }
            "ws_rename_only" => {
                let mut it = arg.splitn(2, '\t');
                let (Some(id), Some(name)) = (it.next(), it.next()) else {
                    return;
                };
                if self.model.rename_workspace(id, name) {
                    self.save_workspaces();
                    self.refresh_settings_view();
                }
            }
            "ws_style" => {
                let mut it = arg.split('\t');
                let (Some(id), Some(icon), Some(color)) = (it.next(), it.next(), it.next()) else {
                    return;
                };
                if self.model.style_workspace(id, icon, parse_hex_color(color)) {
                    self.save_workspaces();
                    self.refresh_settings_view();
                }
            }
            "ws_move" => {
                let mut it = arg.split('\t');
                let (Some(id), Some(how)) = (it.next(), it.next()) else {
                    return;
                };
                let moved = match how {
                    "top" => self.model.move_workspace(id, 0, true),
                    n => self.model.move_workspace(id, n.parse().unwrap_or(0), false),
                };
                if moved {
                    self.save_workspaces();
                    self.refresh_settings_view();
                }
            }
            "ws_hibernate" => {
                // libera subito la RAM del workspace: le schede dei workspace parcheggiati sono
                // gia' senza WebView; in quello attivo si ibernano tutte tranche quelle in vista.
                let ids: Vec<TabId> = if self.model.active_ws == arg {
                    self.model.tabs.iter().map(|t| t.id).collect()
                } else {
                    Vec::new()
                };
                let n = ids.iter().filter(|id| self.engine.has_tab(**id)).count();
                for id in ids {
                    self.hibernate_tab(id);
                }
                self.shell.notice = Some(if n == 0 {
                    "Le schede del Workspace sono gia' ibernate (0 MB)".to_string()
                } else {
                    format!("Ibernazione di {n} schede del Workspace")
                });
            }
            "ws_clear" => match self.engine.clear_browsing_data(arg) {
                Ok(()) => {
                    self.shell.notice = Some("Cookie e cache del Workspace cancellati".into());
                    self.gweb.signed.insert(arg.to_string(), false);
                    self.gweb.mail.remove(arg);
                    self.feat
                        .settings
                        .web_accounts
                        .retain(|a| a.workspace != arg);
                    self.feat.save();
                    self.sync_web_view();
                }
                Err(_) => {
                    self.shell.notice = Some(
                        "Apri una pagina web in quel Workspace per poter cancellare cookie e cache"
                            .into(),
                    );
                }
            },
            "tab_rename" => {
                let mut it = arg.splitn(2, '\t');
                let (Some(id), title) = (it.next(), it.next().unwrap_or("")) else {
                    return;
                };
                if let Ok(id) = id.parse::<TabId>()
                    && self.model.set_custom_title(id, title)
                {
                    self.session_dirty = true;
                }
            }
            "labels_reset" => {
                let d = common::settings::Settings::default();
                let st = &mut self.feat.settings;
                st.assistant_label = d.assistant_label;
                st.home_greeting = d.home_greeting;
                st.url_placeholder = d.url_placeholder;
                st.home_search_placeholder = d.home_search_placeholder;
                self.feat.save();
                self.refresh_settings_view();
                self.shell.notice = Some("Scritte predefinite ripristinate".into());
            }
            "ws_create" => {
                let mut it = arg.split('\t');
                let (Some(name), Some(color)) = (it.next(), it.next()) else {
                    return;
                };
                if name.is_empty() {
                    return;
                }
                self.model.add_workspace(name, parse_hex_color(color));
                self.save_workspaces();
                self.refresh_settings_view();
            }
            "ws_delete" => {
                if self.model.workspaces.len() <= 1 {
                    return;
                }
                let lost = self
                    .model
                    .parked
                    .get(arg)
                    .map_or_else(|| self.model.tabs.len(), |p| p.tabs.len());
                self.timeline_before_close(lost);
                if self.model.active_ws == arg
                    && let Some(other) = self.model.workspaces.iter().find(|w| w.id != arg)
                {
                    let id = other.id.clone();
                    self.switch_workspace(&id);
                }
                self.model.workspaces.retain(|w| w.id != arg);
                self.model.parked.remove(arg);
                self.model.saved_groups.retain(|(w, _), _| w != arg);
                self.gweb.signed.remove(arg);
                self.gweb.mail.remove(arg);
                self.feat
                    .settings
                    .web_accounts
                    .retain(|a| a.workspace != arg);
                self.feat.save();
                self.save_workspaces();
                self.refresh_settings_view();
            }
            "userscript_toggle" => {
                let waiting = &mut self.feat.settings.pending_scripts;
                let list = &mut self.feat.settings.disabled_userscripts;
                if let Some(i) = waiting.iter().position(|f| f == arg) {
                    // accenderlo qui e' il consenso: da ora vale anche su questo PC
                    waiting.remove(i);
                    list.retain(|f| f != arg);
                } else if let Some(i) = list.iter().position(|f| f == arg) {
                    list.remove(i);
                } else {
                    list.push(arg.to_string());
                }
                self.feat.save();
                self.apply_dark_scripts();
                self.refresh_settings_view();
            }
            "shortcut_reset" => {
                self.feat.settings.shortcuts.clear();
                self.feat.save();
                self.apply_shortcuts();
                self.refresh_settings_view();
            }
            "home_site_save" => {
                let mut it = arg.split('\t');
                let (Some(idx), Some(n), Some(u)) = (it.next(), it.next(), it.next()) else {
                    return;
                };
                let lower = u.to_ascii_lowercase();
                let url = if lower.contains("://") {
                    u.to_string()
                } else {
                    format!("https://{u}")
                };
                let url_l = url.to_ascii_lowercase();
                if !(url_l.starts_with("https://") || url_l.starts_with("http://")) {
                    self.shell.notice = Some("Indirizzo non valido: servono http o https".into());
                    return;
                }
                let name = if n.is_empty() {
                    ui::omnibox::host_label(&url)
                } else {
                    n.to_string()
                };
                let sites = &mut self.feat.settings.home_sites;
                match idx.parse::<usize>().ok().and_then(|i| sites.get_mut(i)) {
                    Some(s) => {
                        s.name = name;
                        s.url = url;
                    }
                    None => sites.push(HomeSite::new(&name, &url)),
                }
                self.feat.save();
                self.refresh_settings_view();
            }
            "home_site_pin" => {
                if let Some(s) = arg
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| self.feat.settings.home_sites.get_mut(i))
                {
                    s.pinned = !s.pinned;
                    self.feat.save();
                    self.refresh_settings_view();
                }
            }
            "home_site_remove" => {
                if let Ok(i) = arg.parse::<usize>()
                    && i < self.feat.settings.home_sites.len()
                {
                    self.feat.settings.home_sites.remove(i);
                    self.feat.save();
                    self.refresh_settings_view();
                }
            }
            _ => tracing::warn!("comando sconosciuto: {name}"),
        }
    }

    fn clear_data(&mut self, parts: &str) {
        // le immagini delle pagine sono dati di navigazione come la cronologia
        self.snapshots.clear();
        let mut done = Vec::new();
        for p in parts.split(',') {
            match p {
                "history" => {
                    // svuota anche la linea del tempo (vedi `Action::HistoryClear`)
                    self.apply(Action::HistoryClear);
                    done.push("cronologia");
                }
                "downloads" => {
                    self.apply(Action::DownloadsClear);
                    done.push("download");
                }
                "cache" => match self.engine.clear_browsing_data(&self.model.active_ws) {
                    Ok(()) => done.push("cache e cookie"),
                    Err(e) => {
                        self.shell.notice = Some(format!("Cache non cancellata: {e}"));
                        return;
                    }
                },
                _ => {}
            }
        }
        if !done.is_empty() {
            self.shell.notice = Some(format!("Cancellati: {}", done.join(", ")));
        }
    }

    // --------------------------------------------------------- impostazioni (chiavi)
    pub(crate) fn settings_set(&mut self, key: &str, value: &str) {
        let flag = value == "true";
        let st = &mut self.feat.settings;
        if let Some(id) = key.strip_prefix("shortcut:") {
            if ui::settings_page::SHORTCUTS.iter().any(|s| s.0 == id) {
                st.shortcuts.retain(|s| s.action != id);
                if ui::settings_page::SHORTCUTS
                    .iter()
                    .any(|s| s.0 == id && s.2 != value)
                {
                    st.shortcuts.push(ShortcutDef {
                        action: id.to_string(),
                        keys: value.to_string(),
                    });
                }
            }
            self.feat.save();
            self.apply_shortcuts();
            self.refresh_settings_view();
            return;
        }
        match key {
            "restore_session" => st.restore_session = flag,
            "notifications" => st.notifications = flag,
            "startup" => {
                if ["restore", "newtab", "url"].contains(&value) {
                    st.startup = value.to_string();
                    st.restore_session = value == "restore";
                }
            }
            "startup_url" => st.startup_url = value.trim().to_string(),
            "search_engine" => {
                if ui::omnibox::ENGINES.iter().any(|e| e.0 == value) || value == "custom" {
                    st.search_engine = value.to_string();
                }
            }
            "search_custom" => {
                let v = value.trim();
                if v.is_empty() || crate::webapps::is_web(v) {
                    st.search_custom = v.to_string();
                } else {
                    self.shell.notice =
                        Some("Il motore di ricerca deve cominciare con https://".into());
                }
            }
            "suggest_google" => st.suggest_google = flag,
            "omnibox_shortcuts" => {
                st.omnibox_shortcuts = split_lines(value)
                    .into_iter()
                    .filter_map(|l| ui::omnibox::parse_user_shortcut(&l))
                    .map(|(k, u)| format!("{k} {u}"))
                    .take(200)
                    .collect();
                ui::omnibox::set_user_shortcuts(&st.omnibox_shortcuts);
            }
            "fraud_shield" => {
                st.fraud_shield = flag;
                if !flag {
                    self.shell.frauds.clear();
                }
            }
            "claude" => {
                st.claude = flag;
                if !flag {
                    self.agent_command("agent_stop", "");
                    self.claude_command("claude_phone_stop", "");
                    self.claude_command("claude_new", "");
                }
            }
            "https_only" => {
                st.https_only = flag;
                self.engine.set_https_only(flag);
            }
            "tracking_prevention" => {
                if ["basic", "balanced", "strict"].contains(&value) {
                    st.tracking_prevention = value.to_string();
                    self.engine.set_tracking_level(super::tracking_level(value));
                }
            }
            "adblock_enabled" => {
                st.adblock_enabled = flag;
                // A runtime: nessun riavvio. Aggiorna filtro, badge scudo e pagina corrente.
                self.feat.adblock.set_enabled(flag);
                self.feat.save();
                self.refresh_settings_view();
                let id = self.model.active;
                if self.engine.has_tab(id) {
                    let _ = self.engine.reload(id);
                }
                self.shell.notice = Some(
                    if flag {
                        "Blocco annunci attivato"
                    } else {
                        "Blocco annunci disattivato"
                    }
                    .into(),
                );
                return;
            }
            "adblock_sites" => {
                st.adblock_disabled_sites = split_lines(value);
                self.feat
                    .adblock
                    .set_disabled_sites(self.feat.settings.adblock_disabled_sites.clone());
            }
            "dark_mode" => {
                let mode = match value {
                    "auto" => DarkMode::Auto,
                    "force" => DarkMode::Force,
                    _ => DarkMode::Off,
                };
                self.feat.set_dark_mode(mode);
                self.apply_dark_scripts();
            }
            "dark_sites" => {
                st.dark_mode_sites = split_lines(value);
                self.apply_dark_scripts();
            }
            "hibernate_whitelist" => {
                st.hibernate_whitelist = split_lines(value);
                self.apply_resource_settings();
            }
            "resource_profile" => {
                if ["auto", "eco", "balanced", "workstation", "custom"].contains(&value) {
                    st.resource_profile = value.to_string();
                    if value == "eco" && !st.ultra_ram {
                        // il profilo Eco attiva l'Ultra-Risparmio RAM (disattivabile a mano)
                        st.ultra_ram = true;
                        let policy = engine::RamPolicy {
                            ultra: true,
                            ..self.engine.ram_policy()
                        };
                        self.engine.set_ram_policy(policy);
                    }
                    if value != "custom" {
                        let t = self.thresholds_for_settings();
                        let st = &mut self.feat.settings;
                        st.soft_minutes = (t.soft_ms / 60_000) as u32;
                        st.hard_minutes = (t.hard_ms / 60_000) as u32;
                        st.ram_limit_mb = t.ram_cap_mb as u32;
                    }
                    self.apply_resource_settings();
                }
            }
            "soft_minutes" | "hard_minutes" | "ram_limit_mb" => {
                if let Ok(n) = value.parse::<u32>() {
                    match key {
                        "soft_minutes" => st.soft_minutes = n.clamp(1, 60),
                        "hard_minutes" => st.hard_minutes = n.clamp(5, 240),
                        _ => st.ram_limit_mb = n.clamp(512, 16384),
                    }
                    // un valore modificato a mano e' per definizione "personalizzato"
                    st.resource_profile = "custom".into();
                    if st.hard_minutes <= st.soft_minutes {
                        st.hard_minutes = st.soft_minutes + 1;
                    }
                    self.apply_resource_settings();
                }
            }
            "protect_audio" => {
                st.protect_audio = flag;
                self.apply_resource_settings();
            }
            "protect_pinned" => {
                st.protect_pinned = flag;
                self.apply_resource_settings();
            }
            "vault_save_prompt" => st.vault_save_prompt = flag,
            "vault_lock_minutes" => {
                if let Ok(n) = value.parse::<u32>() {
                    st.vault_lock_minutes = n.clamp(1, 240);
                    crate::library::set_auto_lock_minutes(n);
                }
            }
            "theme_preset" => st.theme_preset = value.to_string(),
            "home_bg" => {
                let ok = value.is_empty()
                    || value.starts_with("preset:")
                    || value
                        .strip_prefix("file:")
                        .is_some_and(valid_wallpaper_name);
                if ok {
                    st.home_bg = value.to_string();
                }
            }
            "home_dim" => {
                if let Ok(n) = value.parse::<u8>() {
                    st.home_dim = n.min(80);
                }
            }
            "ui_scale" => {
                if let Ok(n) = value.parse::<u32>() {
                    st.ui_scale = ((n.clamp(85, 125) / 5) * 5) as u8;
                    self.ctx
                        .set_zoom_factor(f32::from(self.feat.settings.ui_scale) / 100.0);
                }
            }
            "assistant_label" => st.assistant_label = value.chars().take(24).collect(),
            "home_greeting" => st.home_greeting = value.chars().take(80).collect(),
            "url_placeholder" => st.url_placeholder = value.chars().take(80).collect(),
            "home_search_placeholder" => {
                st.home_search_placeholder = value.chars().take(80).collect();
            }
            "tb_sidebar" => st.tb_sidebar = flag,
            "tb_shield" => st.tb_shield = flag,
            "tb_star" => st.tb_star = flag,
            "tb_split" => st.tb_split = flag,
            "tb_userscript" => st.tb_userscript = flag,
            "tb_settings" => st.tb_settings = flag,
            "tb_avatar" => st.tb_avatar = flag,
            "tb_assistant" => st.tb_assistant = flag,
            "show_ws_strip" => st.show_ws_strip = flag,
            "ultra_ram" => {
                st.ultra_ram = flag;
                let policy = engine::RamPolicy {
                    ultra: flag,
                    ..self.engine.ram_policy()
                };
                self.engine.set_ram_policy(policy);
                self.shell.notice = Some(
                    if flag {
                        "Ultra-Risparmio RAM attivo (i limiti sui processi valgono dal prossimo avvio)"
                    } else {
                        "Ultra-Risparmio RAM disattivato"
                    }
                    .into(),
                );
            }
            "close_to_tray" => st.close_to_tray = flag,
            "ask_download_path" => {
                st.ask_download_path = flag;
                self.engine.set_ask_download_path(flag);
            }
            "theme_from_wallpaper" => {
                st.theme_from_wallpaper = flag;
                self.apply_wallpaper_theme();
            }
            "auto_update" => {
                st.auto_update = flag;
                self.updater.set_auto(flag);
                if flag {
                    self.updater.check_now();
                }
            }
            "update_guard" => st.update_guard = flag,
            "safe_mode_auto" => st.safe_mode_auto = flag,
            "timeline" => st.timeline = flag,
            "predictor" => st.predictor = flag,
            "rules" => self.rules_command("rule_enabled", value),
            "extensions" => self.extensions_command("ext_enabled", value),
            "web_apps" => self.apps_command("app_enabled", value),
            "archive" => self.archive_command("archive_enabled", value),
            "projects" => self.projects_command("project_enabled", value),
            "macros" => self.macros_command("macro_enabled", value),
            "disposable_sites" => self.sites_command("site_enabled", value),
            "media_center" => self.media_command("media_enabled", value),
            "duck_in_calls" => self.media_command("media_duck", value),
            "reader_font" if ["sans", "serif", "mono"].contains(&value) => {
                st.reader_font = value.into();
            }
            "reader_size" => st.reader_size = value.parse().unwrap_or(18).clamp(12, 32),
            "reader_width" => st.reader_width = value.parse().unwrap_or(720).clamp(400, 1400),
            "keep_sessions" => {
                st.keep_sessions = flag;
                if !flag {
                    self.close_keepers();
                }
            }
            "hibernate_previews" => {
                st.hibernate_previews = flag;
                if !flag {
                    self.snapshots.clear();
                }
            }
            "start_with_windows" => self.set_start_with_windows(flag),
            "onboarded" => st.onboarded = flag,
            "autoplay_media" => {
                st.autoplay_media = flag;
                let policy = engine::RamPolicy {
                    autoplay: flag,
                    ..self.engine.ram_policy()
                };
                self.engine.set_ram_policy(policy);
                self.shell.notice =
                    Some("Riproduzione automatica: la modifica vale dal prossimo avvio".into());
            }
            "hw_accel" => {
                st.hw_accel = flag;
                let policy = engine::RamPolicy {
                    gpu: flag,
                    ..self.engine.ram_policy()
                };
                self.engine.set_ram_policy(policy);
                self.shell.notice =
                    Some("Accelerazione grafica: la modifica vale dal prossimo avvio".into());
            }
            "home_show_clock" => st.home_show_clock = flag,
            "home_show_sites" => st.home_show_sites = flag,
            "home_show_stats" => st.home_show_stats = flag,
            "newtab_blank" => {
                st.newtab_blank = flag;
                self.model.ui_cfg.newtab_blank = flag;
            }
            _ => return,
        }
        self.feat.save();
        self.refresh_settings_view();
    }

    pub fn refresh_settings_view(&mut self) {
        use ui::settings_page::ScriptItem;
        let st = self.feat.settings.clone();
        let scan = |dir: std::path::PathBuf, css: bool| -> Vec<ScriptItem> {
            let mut v: Vec<ScriptItem> = std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| {
                    let file = e.file_name().to_string_lossy().to_string();
                    let ok = if css {
                        file.ends_with(".css")
                    } else {
                        file.ends_with(".js")
                    };
                    ok.then(|| ScriptItem {
                        name: file
                            .trim_end_matches(".css")
                            .trim_end_matches(".js")
                            .trim_end_matches(".user")
                            .to_string(),
                        enabled: !st.disabled_userscripts.contains(&file)
                            && !st.pending_scripts.contains(&file),
                        file,
                        css,
                    })
                })
                .collect();
            v.sort_by_key(|a| a.name.to_lowercase());
            v
        };
        let mut scripts = scan(self.paths.userscripts(), false);
        scripts.extend(scan(self.paths.usercss(), true));
        let download_effective = if st.download_dir.is_empty() {
            super::download_dir().display().to_string()
        } else {
            st.download_dir.clone()
        };
        self.shell.settings = ui::settings_page::SettingsView {
            hardware_profile: self.res.profile.name().to_string(),
            data_dir: self.paths.root().display().to_string(),
            logs_dir: self.paths.logs().display().to_string(),
            webview_version: engine::runtime_version().unwrap_or_else(|_| "non disponibile".into()),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            exe_path: std::env::current_exe()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            installed: crate::install::is_running_installed(),
            download_effective,
            scripts,
            filters: self.filters_view(),
            filters_busy: self.ext.filters_busy,
            adblock_ready: self.feat.adblock.is_ready(),
            error: None,
            message: None,
            st,
        };
    }
}
