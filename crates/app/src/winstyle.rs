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
        (
            "georgia",
            "georgia.ttf",
            FontFamily::Name(ui::reader::SERIF.into()),
        ),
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

/// Aspetta, senza consumare CPU, che in `dir` nasca, sparisca o venga rinominato un file e ogni
/// volta chiama `on_change`. Finisce solo con un errore.
pub fn watch_renames(dir: &std::path::Path, mut on_change: impl FnMut()) -> windows::core::Error {
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    use windows::Win32::Storage::FileSystem::{
        FILE_NOTIFY_CHANGE_FILE_NAME, FindCloseChangeNotification, FindFirstChangeNotificationW,
        FindNextChangeNotification,
    };
    use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
    let path = windows::core::HSTRING::from(dir.as_os_str());
    // SAFETY: `path` vive per tutta la chiamata; l'handle e' usato e chiuso solo qui.
    unsafe {
        let h = match FindFirstChangeNotificationW(&path, false, FILE_NOTIFY_CHANGE_FILE_NAME) {
            Ok(h) => h,
            Err(e) => return e,
        };
        let e = loop {
            // la prima volta: cio' che e' cambiato prima di mettersi in ascolto
            on_change();
            if WaitForSingleObject(h, INFINITE) != WAIT_OBJECT_0 {
                break windows::core::Error::from_thread();
            }
            if let Err(e) = FindNextChangeNotification(h) {
                break e;
            }
        };
        let _ = FindCloseChangeNotification(h);
        e
    }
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

/// Zone (pixel client) che si comportano come la barra del titolo di Windows.
static CAPTION_RECTS: std::sync::Mutex<Vec<[i32; 4]>> = std::sync::Mutex::new(Vec::new());

/// Aggiorna le zone trascinabili; vuoto = nessuna (es. con un popup aperto sopra).
pub fn set_caption_rects(rects: Vec<[i32; 4]>) {
    if let Ok(mut r) = CAPTION_RECTS.lock() {
        *r = rects;
    }
}

fn in_caption(x: i32, y: i32) -> bool {
    CAPTION_RECTS.lock().is_ok_and(|r| {
        r.iter()
            .any(|&[l, t, rr, b]| x >= l && x < rr && y >= t && y < b)
    })
}

/// Barra del titolo nativa sulle zone libere in alto: trascinamento, aggancio ai bordi
/// (Aero Snap), doppio clic per ingrandire e trascinamento da finestra ingrandita come in
/// qualsiasi app di Windows. Il clic destro resta a egui (menu della barra).
pub fn install_native_caption(hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::SetWindowSubclass;
    // SAFETY: la finestra principale vive quanto il processo; il subclass viene installato
    // una sola volta dal thread che possiede la finestra.
    let ok = unsafe { SetWindowSubclass(HWND(hwnd as *mut _), Some(caption_proc), 0xC4_0001, 0) };
    if !ok.as_bool() {
        tracing::warn!("barra del titolo nativa non disponibile");
    }
}

unsafe extern "system" fn caption_proc(
    hwnd: windows::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
    _id: usize,
    _data: usize,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::{LRESULT, POINT};
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_RBUTTON};
    use windows::Win32::UI::Shell::DefSubclassProc;
    use windows::Win32::UI::WindowsAndMessaging::{HTCAPTION, HTCLIENT, WM_NCHITTEST};
    // SAFETY: parametri inoltrati invariati alla procedura successiva della catena.
    let def = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
    if msg != WM_NCHITTEST || def.0 != HTCLIENT as isize {
        return def;
    }
    let mut pt = POINT {
        x: (lparam.0 & 0xFFFF) as i16 as i32,
        y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
    };
    // SAFETY: `pt` e' una variabile locale valida; `hwnd` e' la finestra del messaggio.
    let converted = unsafe { ScreenToClient(hwnd, &mut pt) }.as_bool();
    // SAFETY: semplice lettura dello stato del tasto.
    let right_down = unsafe { GetAsyncKeyState(i32::from(VK_RBUTTON.0)) } < 0;
    if converted && !right_down && in_caption(pt.x, pt.y) {
        LRESULT(HTCAPTION as isize)
    } else {
        def
    }
}

/// Posizione del puntatore sullo schermo (pixel fisici).
pub fn cursor_pos() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT::default();
    // SAFETY: scrive solo nella struttura locale `p`.
    unsafe { GetCursorPos(&mut p) }.ok().map(|()| (p.x, p.y))
}

/// Finestra visibile di un processo (verifica delle finestre aggiuntive nel selftest).
pub fn visible_window_of(pid: u32) -> Option<isize> {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
    };
    struct Find {
        pid: u32,
        found: isize,
    }
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> windows::core::BOOL {
        // SAFETY: `l` punta alla `Find` locale di `visible_window_of`, viva per tutta EnumWindows.
        let f = unsafe { &mut *(l.0 as *mut Find) };
        let mut owner = 0u32;
        // SAFETY: lettura di proprieta' di una finestra enumerata dal sistema.
        let visible = unsafe {
            GetWindowThreadProcessId(h, Some(&mut owner));
            IsWindowVisible(h).as_bool()
        };
        if owner == f.pid && visible {
            f.found = h.0 as isize;
            return windows::core::BOOL(0);
        }
        windows::core::BOOL(1)
    }
    let mut f = Find { pid, found: 0 };
    // SAFETY: la callback usa solo `f`, che resta valida fino al ritorno di EnumWindows.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut f as *mut Find as isize));
    }
    (f.found != 0).then_some(f.found)
}

/// Posizione del puntatore nell'area client della finestra `hwnd` (pixel fisici).
pub fn cursor_in_client(hwnd: isize) -> Option<(i32, i32)> {
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT::default();
    // SAFETY: scrive solo nella struttura locale `p`; un HWND non valido produce solo false.
    unsafe {
        GetCursorPos(&mut p).ok()?;
        ScreenToClient(HWND(hwnd as *mut _), &mut p)
            .as_bool()
            .then_some((p.x, p.y))
    }
}

/// Selftest: negli appunti c'e' un'immagine (bitmap).
pub fn clipboard_has_image() -> bool {
    use windows::Win32::System::DataExchange::IsClipboardFormatAvailable;
    // CF_DIB = 8, CF_BITMAP = 2
    // SAFETY: sola lettura dei formati disponibili negli appunti.
    unsafe { IsClipboardFormatAvailable(8).is_ok() || IsClipboardFormatAvailable(2).is_ok() }
}
