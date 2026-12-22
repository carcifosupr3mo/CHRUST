//! Siti come app: elenco (`apps.json`), icone e collegamenti nel menu Start.
//!
//! Ogni app e' una finestra di Chrust avviata con `--app <id>`: stesso profilo e stesso motore,
//! identita' propria, nome e icona propri sulla barra delle applicazioni.

use anyhow::{Context, Result};
use common::paths::AppPaths;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebApp {
    pub id: String,
    pub name: String,
    pub url: String,
    /// Identita' con cui si apre; vuota = quella del workspace.
    pub identity: String,
    /// L'identita' e' nata con l'app: rimuovendola si possono cancellare anche i dati.
    pub own_identity: bool,
    /// Nome del collegamento nel menu Start, senza estensione.
    pub link: String,
}

/// L'app di questo processo, se e' la finestra di un'app.
static CURRENT: OnceLock<WebApp> = OnceLock::new();

pub fn current() -> Option<&'static WebApp> {
    CURRENT.get()
}

fn file(paths: &AppPaths) -> PathBuf {
    paths.root().join("apps.json")
}

fn dir(paths: &AppPaths) -> PathBuf {
    paths.root().join("apps")
}

pub fn valid_id(id: &str) -> bool {
    (4..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

pub fn load(paths: &AppPaths) -> Vec<WebApp> {
    let Ok(text) = std::fs::read_to_string(file(paths)) else {
        return Vec::new();
    };
    let mut list: Vec<WebApp> = match serde_json::from_str(&text) {
        Ok(l) => l,
        Err(e) => {
            // il file rovinato resta da parte: il prossimo salvataggio non lo cancella
            tracing::warn!("elenco delle app illeggibile: {e}");
            let _ = std::fs::copy(file(paths), dir(paths).with_extension("json.rovinato"));
            return Vec::new();
        }
    };
    list.retain(|a| valid_id(&a.id) && is_web(&a.url));
    list
}

pub fn save(paths: &AppPaths, list: &[WebApp]) -> Result<()> {
    common::fsutil::write_atomic(&file(paths), &serde_json::to_vec_pretty(list)?)?;
    Ok(())
}

pub fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// Dominio registrabile (`mail.example.co.uk` -> `example.co.uk`); per indirizzi IP e nomi
/// locali conta l'host intero.
pub fn site(host: &str) -> String {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.parse::<std::net::IpAddr>().is_ok() || host.starts_with('[') || !host.contains('.') {
        return host;
    }
    psl::domain_str(&host).map_or(host.clone(), str::to_string)
}

/// L'indirizzo fa parte dell'app: stesso sito e mai da https a http.
pub fn in_scope(app: &str, url: &str) -> bool {
    let host = crate::features::host_of;
    is_web(url)
        && !(app.starts_with("https://") && !url.starts_with("https://"))
        && !host(app).is_empty()
        && site(&host(app)) == site(&host(url))
}

/// Nome di file e di collegamento accettato da Windows.
pub fn clean_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s: String = s.chars().take(48).collect();
    let s = s.trim_matches([' ', '.']).to_string();
    let reserved = ["con", "prn", "aux", "nul"].contains(&s.to_ascii_lowercase().as_str());
    if s.is_empty() || reserved {
        "App".into()
    } else {
        s
    }
}

/// Collegamento che nessun'altra app usa: "Posta", "Posta 2"...
pub fn free_link(list: &[WebApp], name: &str) -> String {
    let base = clean_name(name);
    let taken = |n: &str| list.iter().any(|a| a.link.eq_ignore_ascii_case(n));
    (1..)
        .map(|i| {
            if i == 1 {
                base.clone()
            } else {
                format!("{base} {i}")
            }
        })
        .find(|n| !taken(n))
        .unwrap_or(base)
}

/// Il profilo abituale: solo lui scrive nel menu Start vero.
fn usual_profile(paths: &AppPaths) -> bool {
    AppPaths::standard().is_ok_and(|p| p.root() == paths.root())
}

pub fn start_folder(paths: &AppPaths) -> Option<PathBuf> {
    if !usual_profile(paths) {
        return Some(paths.root().join("Start"));
    }
    std::env::var_os("APPDATA").map(|d| {
        PathBuf::from(d)
            .join("Microsoft\\Windows\\Start Menu\\Programs")
            .join("App di Chrust")
    })
}

pub fn link_path(paths: &AppPaths, app: &WebApp) -> Option<PathBuf> {
    // il nome viene da un file: mai fuori dalla cartella
    if app.link.is_empty() || clean_name(&app.link) != app.link {
        return None;
    }
    Some(start_folder(paths)?.join(format!("{}.lnk", app.link)))
}

pub fn png_path(paths: &AppPaths, id: &str) -> PathBuf {
    dir(paths).join(format!("{id}.png"))
}

fn ico_path(paths: &AppPaths, id: &str) -> PathBuf {
    dir(paths).join(format!("{id}.ico"))
}

fn size_path(paths: &AppPaths, id: &str) -> PathBuf {
    dir(paths).join(format!("{id}.finestra"))
}

pub fn lock_name(id: &str) -> String {
    format!("apps/{id}.lock")
}

/// Nome con cui Windows riconosce l'app (barra delle applicazioni e notifiche).
pub fn windows_name(id: &str) -> String {
    format!("Chrust.App.{id}")
}

/// Icona dell'app: PNG quadrato da 256 e lo stesso dentro un file `.ico`.
pub fn write_icon(paths: &AppPaths, id: &str, image: Option<&[u8]>) -> Result<()> {
    let own = include_bytes!("../assets/chrust_icon.png");
    let img = image
        .and_then(|b| decode(b).ok())
        .map_or_else(|| decode(own), Ok)?;
    let img = image::DynamicImage::ImageRgba8(img).resize(
        256,
        256,
        image::imageops::FilterType::CatmullRom,
    );
    let mut square = image::RgbaImage::new(256, 256);
    let (x, y) = ((256 - img.width()) / 2, (256 - img.height()) / 2);
    image::imageops::overlay(&mut square, &img.to_rgba8(), i64::from(x), i64::from(y));
    let mut png = std::io::Cursor::new(Vec::new());
    square.write_to(&mut png, image::ImageFormat::Png)?;
    let png = png.into_inner();
    // intestazione ICO con una sola immagine PNG da 256x256 (0 = 256)
    let mut ico = vec![0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 0, 32, 0];
    ico.extend((png.len() as u32).to_le_bytes());
    ico.extend(22u32.to_le_bytes());
    ico.extend(&png);
    std::fs::create_dir_all(dir(paths))?;
    common::fsutil::write_atomic(&png_path(paths, id), &png)?;
    common::fsutil::write_atomic(&ico_path(paths, id), &ico)?;
    Ok(())
}

/// Immagine arrivata da un sito: formato e dimensioni limitati.
fn decode(bytes: &[u8]) -> Result<image::RgbaImage> {
    let mut r = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    r.limits(limits);
    Ok(r.decode()?.to_rgba8())
}

/// Scrive (o riscrive) il collegamento nel menu Start.
pub fn write_link(paths: &AppPaths, app: &WebApp) -> Result<PathBuf> {
    let link = link_path(paths, app).context("cartella del menu Start non trovata")?;
    std::fs::create_dir_all(link.parent().unwrap_or(&link))?;
    if !ico_path(paths, &app.id).is_file() {
        write_icon(paths, &app.id, None)?;
    }
    let exe = crate::install::installed_exe()
        .filter(|p| usual_profile(paths) && p.is_file())
        .map_or_else(std::env::current_exe, Ok)?;
    let mut args = format!("--app {}", app.id);
    if !usual_profile(paths) {
        args = format!(
            "--portable --data-dir \"{}\" {args}",
            paths.root().display()
        );
    }
    crate::install::write_shortcut(&crate::install::Shortcut {
        target: &exe,
        link: &link,
        args: &args,
        icon: &ico_path(paths, &app.id),
        description: &app.name,
        windows_name: &windows_name(&app.id),
    })?;
    Ok(link)
}

/// Toglie collegamento, icona e note della finestra. La cartella del menu Start sparisce con
/// l'ultima app (`remove_dir` non elimina una cartella che contiene altro).
pub fn remove_files(paths: &AppPaths, app: &WebApp) -> std::io::Result<()> {
    if let Some(link) = link_path(paths, app) {
        match std::fs::remove_file(&link) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        if let Some(d) = link.parent() {
            let _ = std::fs::remove_dir(d);
        }
    }
    if valid_id(&app.id) {
        for f in [
            png_path(paths, &app.id),
            ico_path(paths, &app.id),
            size_path(paths, &app.id),
            paths.root().join(lock_name(&app.id)),
        ] {
            let _ = std::fs::remove_file(f);
        }
    }
    Ok(())
}

pub fn read_size(paths: &AppPaths, id: &str) -> Option<[f32; 2]> {
    let t = std::fs::read_to_string(size_path(paths, id)).ok()?;
    let (w, h) = t.trim().split_once('x')?;
    let (w, h) = (w.parse::<f32>().ok()?, h.parse::<f32>().ok()?);
    let ok = (320.0..=8000.0).contains(&w) && (240.0..=8000.0).contains(&h);
    ok.then_some([w, h])
}

pub fn write_size(paths: &AppPaths, id: &str, w: f32, h: f32) {
    let _ = std::fs::write(size_path(paths, id), format!("{w:.0}x{h:.0}"));
}

/// Avvio con `--app <id>`: l'app, o il motivo per cui non si puo' aprire.
pub fn enter(paths: &AppPaths, id: &str) -> Result<&'static WebApp, String> {
    let app = load(paths)
        .into_iter()
        .find(|a| a.id == id)
        .ok_or("Questa app e' stata rimossa da Chrust.")?;
    if !png_path(paths, &app.id).is_file() {
        // ripristino da una copia: l'icona non c'e', la cartella nemmeno
        let _ = write_icon(paths, &app.id, None);
    }
    let name: Vec<u16> = windows_name(&app.id).encode_utf16().chain([0]).collect();
    // SAFETY: stringa UTF-16 terminata da zero, viva per tutta la chiamata.
    let _ = unsafe {
        windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(windows::core::PCWSTR(
            name.as_ptr(),
        ))
    };
    Ok(CURRENT.get_or_init(|| app))
}

/// Apre la finestra dell'app (`url`: una pagina precisa, in una finestra in piu').
pub fn spawn(root: &Path, app: &str, url: Option<&str>) -> std::io::Result<std::process::Child> {
    let mut cmd = std::process::Command::new(std::env::current_exe()?);
    cmd.env("CHRUST_DATA_DIR", root).args(["--app", app]);
    if let Some(u) = url {
        cmd.args(["--url", u]);
    }
    cmd.spawn()
}

/// Notifica di Windows firmata dall'app: vale il nome del collegamento nel menu Start.
pub fn toast(
    id: &str,
    title: &str,
    body: &str,
    clicked: impl Fn() + Send + 'static,
) -> windows::core::Result<()> {
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::core::{HSTRING, IInspectable, h};
    let doc = XmlDocument::new()?;
    doc.LoadXml(h!(
        "<toast><visual><binding template=\"ToastGeneric\"><text/><text/></binding></visual></toast>"
    ))?;
    let texts = doc.GetElementsByTagName(h!("text"))?;
    // il testo della pagina entra come nodo di testo: mai come XML
    for (i, t) in [title, body].iter().enumerate() {
        let node = doc.CreateTextNode(&HSTRING::from(*t))?;
        texts.Item(i as u32)?.AppendChild(&node)?;
    }
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
        move |_, _| {
            clicked();
            Ok(())
        },
    ))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(windows_name(id)))?
        .Show(&toast)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_covers_its_site_and_nothing_else() {
        let app = "https://mail.example.co.uk/inbox";
        assert!(in_scope(app, "https://accounts.example.co.uk/login"));
        assert!(!in_scope(app, "https://altro.co.uk/"));
        assert!(!in_scope(app, "http://mail.example.co.uk/"));
        assert!(!in_scope(app, "https://example.co.uk.truffa.it/"));
        assert!(!in_scope(app, "chrust://settings"));
        // ospiti diversi della stessa piattaforma non sono lo stesso sito
        assert!(!in_scope("https://a.github.io/", "https://b.github.io/"));
        assert!(in_scope("http://127.0.0.1/", "http://127.0.0.1/x"));
        assert!(!in_scope("http://127.0.0.1/", "http://127.0.0.2/"));
        assert_eq!(site("localhost"), "localhost");
    }

    #[test]
    fn links_have_safe_and_distinct_names() {
        assert_eq!(clean_name("..\\..\\Avvio: posta?"), "Avvio posta");
        assert_eq!(clean_name(" . "), "App");
        assert_eq!(clean_name("NUL"), "App");
        let app = |link: &str| WebApp {
            link: link.into(),
            ..Default::default()
        };
        let list = [app("Posta"), app("posta 2")];
        assert_eq!(free_link(&list, "Posta"), "Posta 3");
        let paths = AppPaths::with_root(std::env::temp_dir().join("chrust-app-nomi"));
        assert!(link_path(&paths, &app("..\\fuori")).is_none());
        assert!(link_path(&paths, &app("Posta")).is_some_and(|p| p.starts_with(paths.root())));
    }

    #[test]
    fn list_and_icons_survive_and_bad_files_are_kept_aside() {
        let root = std::env::temp_dir().join(format!("chrust-app-{}", std::process::id()));
        let paths = AppPaths::with_root(&root);
        paths.ensure().unwrap();
        let app = WebApp {
            id: "abcd1234".into(),
            name: "Posta".into(),
            url: "https://example.com/".into(),
            link: "Posta".into(),
            ..Default::default()
        };
        let bad = WebApp {
            id: "../x".into(),
            ..app.clone()
        };
        save(&paths, &[app.clone(), bad]).unwrap();
        assert_eq!(load(&paths), std::slice::from_ref(&app));
        write_icon(&paths, &app.id, Some(b"non e' un'immagine")).unwrap();
        let ico = std::fs::read(ico_path(&paths, &app.id)).unwrap();
        assert_eq!(&ico[..6], [0, 0, 1, 0, 1, 0]);
        assert_eq!(&ico[22..26], b"\x89PNG");
        write_size(&paths, &app.id, 900.4, 700.0);
        assert_eq!(read_size(&paths, &app.id), Some([900.0, 700.0]));
        remove_files(&paths, &app).unwrap();
        assert!(!ico_path(&paths, &app.id).exists());
        std::fs::write(file(&paths), "{rotto").unwrap();
        assert!(load(&paths).is_empty());
        assert!(root.join("apps.json.rovinato").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
