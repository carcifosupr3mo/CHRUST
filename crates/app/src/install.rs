//! Installazione per utente: copia dell'exe, collegamenti, registrazione come browser, rimozione.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RRF_RT_REG_SZ, RegDeleteTreeW, RegGetValueW,
    RegSetKeyValueW,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_ICONERROR, MB_ICONQUESTION, MB_OK, MB_YESNO, MESSAGEBOX_RESULT, MessageBoxW,
};
use windows::core::{Interface, PCWSTR, w};

#[cfg(not(feature = "update-test"))]
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
#[cfg(feature = "update-test")]
pub const VERSION: &str = match option_env!("CHRUST_TEST_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};
const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Chrust";
const CLIENT_KEY: &str = "Software\\Clients\\StartMenuInternet\\Chrust";
const PROG_ID: &str = "ChrustHTML";
const WEBVIEW2_BOOTSTRAPPER_URL: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";

#[derive(Debug, Clone, Copy)]
pub struct InstallOptions {
    pub desktop_shortcut: bool,
    pub start_menu_shortcut: bool,
}

impl Default for InstallOptions {
    fn default() -> Self {
        Self {
            desktop_shortcut: true,
            start_menu_shortcut: true,
        }
    }
}

pub fn is_setup_stem(stem: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    lower.contains("setup") || lower.contains("install")
}

pub fn is_setup_exe_name() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .is_some_and(|stem| is_setup_stem(&stem))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Numero di build di Windows, per esempio `26200`.
pub fn windows_build() -> Option<String> {
    use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    let mut buf = [0u16; 32];
    let mut size = size_of_val(&buf) as u32;
    // SAFETY: `buf` e `size` sono validi e `size` e' la dimensione esatta del buffer in byte.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    let len = buf.iter().position(|c| *c == 0).unwrap_or(0);
    let text = String::from_utf16_lossy(&buf[..len]);
    (status == ERROR_SUCCESS && text.bytes().all(|b| b.is_ascii_digit())).then_some(text)
}

pub fn install_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("Programs").join("Chrust"))
}

pub fn installed_exe() -> Option<PathBuf> {
    Some(install_dir()?.join("Chrust.exe"))
}

pub fn is_running_installed() -> bool {
    let (Ok(me), Some(target)) = (std::env::current_exe(), installed_exe()) else {
        return false;
    };
    match (me.canonicalize(), target.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

pub(crate) fn set_value(subkey: &str, name: Option<&str>, value: &str) -> Result<()> {
    let key = wide(subkey);
    let name_w = name.map(wide);
    let data = wide(value);
    let name_ptr = name_w
        .as_ref()
        .map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr()));
    // SAFETY: i buffer UTF-16 terminati da zero restano vivi per tutta la chiamata e `cbdata`
    // e la loro lunghezza in byte, terminatore incluso.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            name_ptr,
            REG_SZ.0,
            Some(data.as_ptr().cast()),
            (data.len() * 2) as u32,
        )
    };
    if status != ERROR_SUCCESS {
        bail!("scrittura registro {subkey}: codice {}", status.0);
    }
    Ok(())
}

pub(crate) fn set_dword(subkey: &str, name: &str, value: u32) -> Result<()> {
    let key = wide(subkey);
    let name_w = wide(name);
    let bytes = value.to_le_bytes();
    // SAFETY: `key`, `name_w` e `bytes` (4 byte per REG_DWORD) restano validi per tutta la chiamata.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name_w.as_ptr()),
            REG_DWORD.0,
            Some(bytes.as_ptr().cast()),
            bytes.len() as u32,
        )
    };
    if status != ERROR_SUCCESS {
        bail!("scrittura DWORD registro {subkey}: codice {}", status.0);
    }
    Ok(())
}

pub(crate) fn delete_tree(subkey: &str) {
    let key = wide(subkey);
    // SAFETY: `key` e una stringa UTF-16 terminata da zero valida per la chiamata.
    let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr())) };
}

/// Versione installata, letta da `DisplayVersion` nella chiave di disinstallazione.
pub fn installed_version() -> Option<String> {
    get_value(UNINSTALL_KEY, "DisplayVersion")
}

/// Testo breve sotto HKEY_CURRENT_USER.
pub(crate) fn get_value(subkey: &str, name: &str) -> Option<String> {
    let (key, name) = (wide(subkey), wide(name));
    let mut buf = [0u16; 64];
    let mut size = size_of_val(&buf) as u32;
    // SAFETY: le stringhe terminano con zero; `buf` e `size` descrivono lo stesso buffer, valido
    // per la durata della chiamata.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

fn version_tuple(v: &str) -> Vec<u32> {
    v.split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

pub fn is_newer_than_installed() -> bool {
    installed_version().is_some_and(|v| version_tuple(VERSION) > version_tuple(&v))
}

fn start_menu_shortcut_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|appdata| {
        PathBuf::from(appdata)
            .join("Microsoft\\Windows\\Start Menu\\Programs")
            .join("Chrust.lnk")
    })
}

fn desktop_shortcut_path() -> Option<PathBuf> {
    // Usa SHGetKnownFolderPath tramite `directories` per supportare anche Desktop su OneDrive.
    directories::UserDirs::new()
        .and_then(|u| u.desktop_dir().map(|d| d.join("Chrust.lnk")))
        .or_else(|| {
            std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Desktop\\Chrust.lnk"))
        })
}

fn shortcut_paths() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(p) = start_menu_shortcut_path() {
        out.push(p);
    }
    if let Some(p) = desktop_shortcut_path() {
        out.push(p);
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let fallback = PathBuf::from(profile).join("Desktop\\Chrust.lnk");
        if !out.contains(&fallback) {
            out.push(fallback);
        }
    }
    out
}

fn create_shortcut(target: &Path, link: &Path) -> Result<()> {
    write_shortcut(&Shortcut {
        target,
        link,
        args: "",
        icon: target,
        description: "Chrust",
        windows_name: "",
    })
}

/// Un file `.lnk` da scrivere.
pub struct Shortcut<'a> {
    pub target: &'a Path,
    pub link: &'a Path,
    pub args: &'a str,
    pub icon: &'a Path,
    pub description: &'a str,
    /// Nome dell'app per Windows (AppUserModelID); vuoto = quello del programma.
    pub windows_name: &'a str,
}

pub fn write_shortcut(s: &Shortcut) -> Result<()> {
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    let text = |p: &Path| wide(&p.display().to_string());
    // SAFETY: inizializza COM sul thread corrente; un risultato diverso da S_OK indica che e gia
    // inizializzato e non va trattato come errore.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    // SAFETY: interfacce COM create e usate sullo stesso thread; i buffer wide restano vivi
    // fino al termine di ogni chiamata.
    unsafe {
        let shell_link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
            .context("creazione di IShellLink")?;
        shell_link.SetPath(PCWSTR(text(s.target).as_ptr()))?;
        shell_link.SetArguments(PCWSTR(wide(s.args).as_ptr()))?;
        shell_link.SetIconLocation(PCWSTR(text(s.icon).as_ptr()), 0)?;
        let dir = s.target.parent().unwrap_or(s.target);
        shell_link.SetWorkingDirectory(PCWSTR(text(dir).as_ptr()))?;
        shell_link.SetDescription(PCWSTR(wide(s.description).as_ptr()))?;
        if !s.windows_name.is_empty() {
            let store: IPropertyStore = shell_link.cast()?;
            store.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from(s.windows_name))?;
            store.Commit()?;
        }
        let file: IPersistFile = shell_link.cast()?;
        file.Save(PCWSTR(text(s.link).as_ptr()), true)?;
    }
    Ok(())
}

fn register(exe: &Path) -> Result<()> {
    let exe_s = exe.display().to_string();
    // `--open`: cio' che segue e' un indirizzo e nient'altro (vedi `Cli::parse`)
    let command = format!("\"{exe_s}\" --open \"%1\"");
    let icon = format!("{exe_s},0");

    let class = format!("Software\\Classes\\{PROG_ID}");
    set_value(&class, None, "Chrust HTML Document")?;
    set_value(&format!("{class}\\DefaultIcon"), None, &icon)?;
    set_value(&format!("{class}\\shell\\open\\command"), None, &command)?;

    set_value(CLIENT_KEY, None, "Chrust")?;
    set_value(&format!("{CLIENT_KEY}\\DefaultIcon"), None, &icon)?;
    set_value(
        &format!("{CLIENT_KEY}\\shell\\open\\command"),
        None,
        &format!("\"{exe_s}\""),
    )?;
    let caps = format!("{CLIENT_KEY}\\Capabilities");
    set_value(&caps, Some("ApplicationName"), "Chrust")?;
    set_value(&caps, Some("ApplicationDescription"), "Browser Chrust")?;
    for scheme in ["http", "https"] {
        set_value(&format!("{caps}\\URLAssociations"), Some(scheme), PROG_ID)?;
    }
    for ext in [".html", ".htm", ".pdf"] {
        set_value(&format!("{caps}\\FileAssociations"), Some(ext), PROG_ID)?;
    }
    set_value(
        "Software\\RegisteredApplications",
        Some("Chrust"),
        &format!("{CLIENT_KEY}\\Capabilities"),
    )?;

    let dir = exe.parent().unwrap_or(exe).display().to_string();
    set_value(UNINSTALL_KEY, Some("DisplayName"), "Chrust")?;
    set_value(UNINSTALL_KEY, Some("DisplayVersion"), VERSION)?;
    set_value(UNINSTALL_KEY, Some("Publisher"), "Chrust")?;
    set_value(UNINSTALL_KEY, Some("InstallLocation"), &dir)?;
    set_value(UNINSTALL_KEY, Some("DisplayIcon"), &icon)?;
    set_value(
        UNINSTALL_KEY,
        Some("UninstallString"),
        &format!("\"{exe_s}\" --uninstall"),
    )?;
    let _ = set_dword(UNINSTALL_KEY, "NoModify", 1);
    let _ = set_dword(UNINSTALL_KEY, "NoRepair", 1);
    if let Ok(meta) = std::fs::metadata(exe) {
        let kb = (meta.len() / 1024).min(u64::from(u32::MAX)) as u32;
        let _ = set_dword(UNINSTALL_KEY, "EstimatedSize", kb);
    }
    Ok(())
}

/// Dopo un aggiornamento automatico: versione e percorsi nel registro (Programmi e funzionalita').
pub fn refresh_registration() {
    if let Some(exe) = installed_exe()
        && let Err(e) = register(&exe)
    {
        tracing::warn!("registrazione dopo l'aggiornamento: {e:#}");
    }
}

/// Pulisce eventuali eseguibili `.old*` lasciati da aggiornamenti precedenti.
pub fn cleanup_old_binaries() {
    let Some(dir) = install_dir() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let s = name.to_string_lossy();
        if s.starts_with("Chrust.exe.old") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Verifica che Microsoft Edge WebView2 Runtime sia presente; se manca lo scarica dal link
/// ufficiale Microsoft e lo installa automaticamente.
pub fn ensure_webview2_runtime(mut on_status: impl FnMut(&str)) -> Result<String> {
    on_status("Verifica Microsoft Edge WebView2 Runtime...");
    if let Ok(ver) = engine::runtime_version() {
        return Ok(ver);
    }
    on_status("Download di Microsoft Edge WebView2 Runtime (~2 MB)...");
    let cfg = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(120)))
        .build();
    let agent: ureq::Agent = cfg.into();
    let mut resp = agent
        .get(WEBVIEW2_BOOTSTRAPPER_URL)
        .call()
        .context("impossibile scaricare WebView2 Runtime (verifica la connessione Internet)")?;
    let bytes = resp
        .body_mut()
        .with_config()
        .limit(15 * 1024 * 1024)
        .read_to_vec()
        .context("lettura del pacchetto WebView2 Runtime non riuscita")?;
    if bytes.len() < 64 * 1024 || !bytes.starts_with(b"MZ") {
        bail!("pacchetto WebView2 Runtime scaricato non valido");
    }
    // cartella nuova con nome casuale: nessun file pre-piazzato puo' prendere il posto del setup
    let dir = std::env::temp_dir().join(format!(
        "chrust-webview2-{}-{:016x}",
        std::process::id(),
        u64::from_le_bytes(vault::container::random_bytes::<8>()?)
    ));
    std::fs::create_dir(&dir).context("cartella temporanea per WebView2 Setup")?;
    let setup_path = dir.join("MicrosoftEdgeWebview2Setup.exe");
    let result = run_verified_setup(&setup_path, &bytes, &mut on_status);
    let _ = std::fs::remove_file(&setup_path);
    let _ = std::fs::remove_dir(&dir);
    result?;
    engine::runtime_version()
        .context("Microsoft Edge WebView2 Runtime non risulta installato dopo il setup automatico")
}

/// Scrive il setup, ne verifica la firma Authenticode (valida e di Microsoft) e lo esegue
/// tenendo il file aperto in sola condivisione di lettura: nessuno puo' sostituirlo tra la
/// verifica e l'esecuzione.
fn run_verified_setup(path: &Path, bytes: &[u8], on_status: &mut impl FnMut(&str)) -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::write(path, bytes).context("salvataggio temporaneo WebView2 Setup")?;
    const FILE_SHARE_READ: u32 = 0x1;
    let _lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .context("apertura di WebView2 Setup")?;
    let signer = authenticode_signer(path)
        .context("firma digitale di WebView2 Setup non valida: installazione annullata")?;
    if signer != "Microsoft Corporation" {
        bail!(
            "WebView2 Setup firmato da \"{signer}\" invece che da Microsoft: installazione annullata"
        );
    }
    on_status("Installazione di Microsoft Edge WebView2 Runtime in corso...");
    let _ = std::process::Command::new(path)
        .args(["/silent", "/install"])
        .status();
    if engine::runtime_version().is_err() {
        on_status("Completamento installazione WebView2 Runtime...");
        let _ = std::process::Command::new(path).arg("/install").status();
    }
    Ok(())
}

/// Verifica la firma Authenticode di `path` (catena fino a una radice attendibile, nessuna UI)
/// e restituisce il nome del firmatario.
pub fn authenticode_signer(path: &Path) -> Result<String> {
    use windows::Win32::Foundation::{HANDLE, HWND, INVALID_HANDLE_VALUE};
    use windows::Win32::Security::Cryptography::{
        CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW,
    };
    use windows::Win32::Security::WinTrust::{
        WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
        WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY,
        WTD_UI_NONE, WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust,
    };
    let wpath = wide(&path.display().to_string());
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(wpath.as_ptr()),
        hFile: HANDLE::default(),
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let hwnd = HWND(INVALID_HANDLE_VALUE.0);
    // SAFETY: `data` e `file` puntano a memoria valida (anche `wpath`, terminata da zero) per
    // tutta la durata delle chiamate; lo stato aperto con VERIFY viene sempre chiuso con CLOSE.
    let status = unsafe { WinVerifyTrust(hwnd, &mut action, (&raw mut data).cast()) };
    let signer = if status == 0 {
        // SAFETY: stato valido dopo una verifica riuscita; i puntatori restituiti restano validi
        // fino a WTD_STATEACTION_CLOSE e vengono controllati prima dell'uso.
        unsafe {
            let prov = WTHelperProvDataFromStateData(data.hWVTStateData);
            let sgnr = if prov.is_null() {
                std::ptr::null_mut()
            } else {
                WTHelperGetProvSignerFromChain(prov, 0, false, 0)
            };
            if sgnr.is_null() || (*sgnr).csCertChain == 0 || (*sgnr).pasCertChain.is_null() {
                None
            } else {
                let cert = (*(*sgnr).pasCertChain).pCert;
                let mut buf = [0u16; 256];
                let n = CertGetNameStringW(
                    cert,
                    CERT_NAME_SIMPLE_DISPLAY_TYPE,
                    0,
                    None,
                    Some(&mut buf),
                );
                Some(String::from_utf16_lossy(
                    &buf[..(n as usize).saturating_sub(1)],
                ))
            }
        }
    } else {
        None
    };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    // SAFETY: chiude lo stato aperto dalla verifica (lecito anche se la verifica e' fallita).
    let _ = unsafe { WinVerifyTrust(hwnd, &mut action, (&raw mut data).cast()) };
    match signer {
        Some(s) if !s.is_empty() => Ok(s),
        Some(_) => bail!("firmatario senza nome"),
        None => bail!("verifica Authenticode fallita (0x{:08X})", status as u32),
    }
}

/// Copia l'exe in corso nella cartella di installazione e registra l'applicazione.
pub fn install() -> Result<PathBuf> {
    install_with(&InstallOptions::default())
}

pub fn install_with(opts: &InstallOptions) -> Result<PathBuf> {
    let dir = install_dir().context("LOCALAPPDATA non definita")?;
    std::fs::create_dir_all(&dir).with_context(|| format!("creazione di {}", dir.display()))?;
    cleanup_old_binaries();
    let target = dir.join("Chrust.exe");
    let me = std::env::current_exe()?;
    let same = match (me.canonicalize(), target.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    if !same {
        let staging = dir.join(format!("Chrust.exe.new.{}", std::process::id()));
        std::fs::copy(&me, &staging).context("copia dell'eseguibile")?;
        if target.exists() {
            let old = dir.join("Chrust.exe.old");
            let _ = std::fs::remove_file(&old);
            if std::fs::rename(&target, &old).is_err() {
                let old_pid = dir.join(format!("Chrust.exe.old.{}", std::process::id()));
                std::fs::rename(&target, &old_pid)
                    .context("impossibile aggiornare Chrust.exe: chiudi Chrust e riprova")?;
            }
        }
        std::fs::rename(&staging, &target).context("sostituzione dell'eseguibile")?;
    }
    if opts.start_menu_shortcut
        && let Some(link) = start_menu_shortcut_path()
        && let Err(e) = create_shortcut(&target, &link)
    {
        tracing::warn!("collegamento Start {}: {e}", link.display());
    }
    if opts.desktop_shortcut
        && let Some(link) = desktop_shortcut_path()
        && let Err(e) = create_shortcut(&target, &link)
    {
        tracing::warn!("collegamento Desktop {}: {e}", link.display());
    }
    register(&target)?;
    Ok(target)
}

/// Rimuove collegamenti, chiavi di registro e (all'uscita) la cartella di installazione.
pub fn uninstall(remove_user_data: Option<&Path>) -> Result<()> {
    for link in shortcut_paths() {
        let _ = std::fs::remove_file(link);
    }
    // i collegamenti delle app aprirebbero un programma che non c'e' piu'
    if let Ok(paths) = common::paths::AppPaths::standard() {
        for app in crate::webapps::load(&paths) {
            let _ = crate::webapps::remove_files(&paths, &app);
        }
    }
    // anche Claude cercherebbe un programma che non c'e' piu'
    if let Some(places) = crate::claude_apps::Places::real() {
        places.disconnect();
    }
    delete_tree(&format!("Software\\Classes\\{PROG_ID}"));
    delete_tree(CLIENT_KEY);
    delete_tree(UNINSTALL_KEY);
    let apps = wide("Software\\RegisteredApplications");
    // SAFETY: stringhe UTF-16 terminate da zero valide per la chiamata.
    let _ = unsafe {
        windows::Win32::System::Registry::RegDeleteKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(apps.as_ptr()),
            w!("Chrust"),
        )
    };
    // altrimenti Windows continuerebbe ad avviare, a ogni accesso, un percorso rimasto vuoto
    let _ = crate::tray::set_autostart(false);
    if let Some(data) = remove_user_data {
        let _ = std::fs::remove_dir_all(data);
    }
    schedule_self_delete()
}

/// L'exe in esecuzione non puo cancellarsi: un `cmd` ritardato rimuove la cartella.
fn schedule_self_delete() -> Result<()> {
    let Some(dir) = install_dir() else {
        return Ok(());
    };
    if !is_running_installed() {
        let _ = std::fs::remove_dir_all(&dir);
        return Ok(());
    }
    use std::os::windows::process::CommandExt;
    let script = format!(
        "/C \"\"{}\" 127.0.0.1 -n 3 >nul & rmdir /s /q \"{}\"\"",
        common::sys::system_tool("ping.exe").display(),
        dir.display()
    );
    std::process::Command::new(common::sys::system_tool("cmd.exe"))
        .raw_arg(script)
        .current_dir(common::sys::system_dir())
        .creation_flags(0x0800_0000)
        .spawn()
        .context("pianificazione della rimozione")?;
    Ok(())
}

pub fn confirm(title: &str, text: &str) -> bool {
    let (t, m) = (wide(title), wide(text));
    // SAFETY: stringhe UTF-16 terminate da zero valide per la durata della chiamata; nessuna
    // finestra proprietaria.
    let r: MESSAGEBOX_RESULT = unsafe {
        MessageBoxW(
            None,
            PCWSTR(m.as_ptr()),
            PCWSTR(t.as_ptr()),
            MB_YESNO | MB_ICONQUESTION,
        )
    };
    r == IDYES
}

pub fn alert_error(title: &str, text: &str) {
    let (t, m) = (wide(title), wide(text));
    // SAFETY: stringhe UTF-16 terminate da zero valide per la durata della chiamata.
    let _ = unsafe {
        MessageBoxW(
            None,
            PCWSTR(m.as_ptr()),
            PCWSTR(t.as_ptr()),
            MB_OK | MB_ICONERROR,
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authenticode_accepts_microsoft_and_rejects_unsigned() {
        // l'eseguibile dei test non e' firmato
        let me = std::env::current_exe().unwrap();
        assert!(authenticode_signer(&me).is_err());
        // file manomesso: un byte cambiato invalida la firma
        let base = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from);
        let signed = base.and_then(|b| {
            std::fs::read_dir(b.join("Microsoft\\EdgeWebView\\Application"))
                .ok()?
                .flatten()
                .map(|e| e.path().join("msedgewebview2.exe"))
                .find(|p| p.is_file())
        });
        let Some(signed) = signed else {
            eprintln!("WebView2 Runtime non trovato: parte positiva del test saltata");
            return;
        };
        assert_eq!(
            authenticode_signer(&signed).unwrap(),
            "Microsoft Corporation"
        );
        let dir = std::env::temp_dir().join(format!("chrust-sig-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join("tampered.exe");
        let mut raw = std::fs::read(&signed).unwrap();
        let n = raw.len() / 2;
        raw[n] ^= 0xFF;
        std::fs::write(&copy, raw).unwrap();
        assert!(authenticode_signer(&copy).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn setup_stem_detection() {
        assert!(is_setup_stem("Chrust-Setup"));
        assert!(is_setup_stem("Chrust-Setup (1)"));
        assert!(is_setup_stem("chrust_installer_v1.2"));
        assert!(!is_setup_stem("Chrust"));
    }

    #[test]
    fn version_ordering() {
        assert!(version_tuple("1.0.1") > version_tuple("1.0.0"));
        assert!(version_tuple("1.10.0") > version_tuple("1.9.9"));
        assert!(version_tuple("1.0.0") == version_tuple("1.0.0"));
    }

    #[test]
    fn install_dir_is_under_local_appdata() {
        if let (Some(d), Some(base)) = (install_dir(), std::env::var_os("LOCALAPPDATA")) {
            assert!(d.starts_with(base));
            assert!(d.ends_with("Programs\\Chrust"));
        }
    }
}
