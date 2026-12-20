//! Font e accento di Windows.

use egui::{FontData, FontDefinitions, FontFamily};
use std::sync::Arc;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::w;

/// Segoe UI per il testo e Consolas per il monospace, se presenti.
pub fn install_fonts(ctx: &egui::Context) {
    let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let fonts_dir = std::path::Path::new(&windir).join("Fonts");
    let mut defs = FontDefinitions::default();
    for (name, file, family) in [
        ("segoeui", "segoeui.ttf", FontFamily::Proportional),
        ("consolas", "consola.ttf", FontFamily::Monospace),
    ] {
        match std::fs::read(fonts_dir.join(file)) {
            Ok(bytes) => {
                defs.font_data
                    .insert(name.into(), Arc::new(FontData::from_owned(bytes)));
                defs.families
                    .entry(family)
                    .or_default()
                    .insert(0, name.into());
            }
            Err(e) => tracing::warn!("font {file} non disponibile: {e}"),
        }
    }
    ctx.set_fonts(defs);
}

/// `HKCU\Software\Microsoft\Windows\DWM\AccentColor` (formato 0xAABBGGRR).
pub fn system_accent() -> Option<[u8; 3]> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `value` e `size` sono validi per la durata della chiamata e `size` e la
    // dimensione esatta del buffer DWORD.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\DWM"),
            w!("AccentColor"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    status.is_ok().then(|| {
        let [r, g, b, _] = value.to_le_bytes();
        [r, g, b]
    })
}

/// Barra del titolo scura (DWMWA_USE_IMMERSIVE_DARK_MODE) coerente con il tema.
pub fn set_dark_title(hwnd: isize, dark: bool) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    let value = i32::from(dark);
    // SAFETY: `value` e un BOOL a 4 byte valido per la durata della chiamata; un HWND non piu
    // valido produce solo un errore, ignorato.
    let _ = unsafe {
        DwmSetWindowAttribute(
            HWND(hwnd as *mut _),
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&value as *const i32).cast(),
            size_of::<i32>() as u32,
        )
    };
}

/// Mostra o nasconde la finestra principale (area di notifica). `ViewportCommand::Visible`
/// non basta: durante una chiusura annullata eframe/winit la lascia visibile.
pub fn show_window(hwnd: isize, show: bool) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        IsIconic, SW_HIDE, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
    };
    let h = HWND(hwnd as *mut _);
    // SAFETY: HWND della finestra dell'app; un handle non piu' valido produce solo un errore.
    unsafe {
        // SW_SHOW conserva lo stato ingrandito; SW_RESTORE solo se era ridotta a icona
        let cmd = match (show, IsIconic(h).as_bool()) {
            (false, _) => SW_HIDE,
            (true, true) => SW_RESTORE,
            (true, false) => SW_SHOW,
        };
        let _ = ShowWindow(h, cmd);
        if show {
            let _ = SetForegroundWindow(h);
        }
    }
}

/// Finestra ridotta a icona (stato reale Win32).
pub fn is_minimized(hwnd: isize) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::IsIconic;
    // SAFETY: sola lettura dello stato di una finestra; handle non valido = false.
    unsafe { IsIconic(HWND(hwnd as *mut _)).as_bool() }
}

/// Finestra a icona: rilascia la RAM fisica del processo UI (le pagine rientrano su richiesta).
pub fn trim_own_working_set() {
    use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
    use windows::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: pseudo-handle del processo corrente, sempre valido e da non chiudere.
    let _ = unsafe { EmptyWorkingSet(GetCurrentProcess()) };
}

/// Angoli arrotondati e ombra nativa DWM di Windows 11 per finestra senza barra del titolo OS.
pub fn set_rounded_corners(hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
    };
    let pref = DWMWCP_ROUND;
    // SAFETY: `pref` (4 byte) valido per la durata della chiamata; ignorato su Windows 10.
    let _ = unsafe {
        DwmSetWindowAttribute(
            HWND(hwnd as *mut _),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&pref).cast(),
            size_of_val(&pref) as u32,
        )
    };
}
