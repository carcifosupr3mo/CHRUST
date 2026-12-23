//! Icona nell'area di notifica: clic = riapri, tasto destro = menu (Apri / Esci) e notifiche
//! come balloon, che su Windows 10/11 diventano notifiche di sistema senza AppUserModelID.
//! Avvio automatico con Windows tramite la chiave `Run` dell'utente.

use crossbeam_channel::{Receiver, Sender, unbounded};
use std::cell::RefCell;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_USER, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIN_BALLOONUSERCLICK, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, GetCursorPos, GetSystemMetrics, HICON, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW,
    MF_SEPARATOR, MF_STRING, PostMessageW, RegisterClassW, RegisterWindowMessageW, SM_CXSMICON,
    SM_CYSMICON, SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CONTEXTMENU, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL,
    WM_RBUTTONUP, WNDCLASSW,
};
use windows::core::{PCWSTR, w};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    Open,
    Quit,
    NotificationClicked,
}

const WM_TRAY: u32 = WM_APP + 1;
const ID_OPEN: usize = 1;
const ID_QUIT: usize = 2;

struct Sink {
    tx: Sender<TrayEvent>,
    wake: Box<dyn Fn()>,
    /// Explorer riavviato: l'icona va aggiunta di nuovo.
    taskbar_created: u32,
    data: NOTIFYICONDATAW,
    /// `NIM_ADD` riuscito: senza icona non si puo' nascondere la finestra.
    shown: bool,
}

thread_local! {
    static SINK: RefCell<Option<Sink>> = const { RefCell::new(None) };
}

pub struct Tray {
    hwnd: HWND,
    icon: HICON,
    pub rx: Receiver<TrayEvent>,
}

impl Tray {
    /// Crea l'icona (finestra nascosta sul thread UI: i messaggi passano dal loop di winit).
    pub fn new(wake: impl Fn() + 'static) -> Option<Self> {
        let (tx, rx) = unbounded();
        // SAFETY: chiamate Win32 sul thread UI con argomenti validi; la classe e la finestra
        // vivono finche' vive `Tray` (distrutte in `Drop`).
        unsafe {
            let hinst = HINSTANCE(GetModuleHandleW(PCWSTR::null()).ok()?.0);
            let class = w!("ChrustTrayWindow");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: hinst,
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassW(&wc); // gia' registrata: errore innocuo
            // finestra di primo livello mai mostrata (una message-only non riceve TaskbarCreated)
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                w!("Chrust"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                None,
                None,
                Some(hinst),
                None,
            )
            .ok()?;
            // icona 1 delle risorse dell'exe (assets/chrust.rc)
            let icon = LoadImageW(
                Some(hinst),
                PCWSTR(std::ptr::without_provenance(1)), // MAKEINTRESOURCE(1)
                IMAGE_ICON,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                LR_DEFAULTCOLOR,
            )
            .map(|h| HICON(h.0))
            .unwrap_or_default();
            let mut data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: WM_TRAY,
                hIcon: icon,
                ..Default::default()
            };
            copy_wide(&mut data.szTip, common::APP_NAME);
            let shown = Shell_NotifyIconW(NIM_ADD, &data).as_bool();
            if !shown {
                tracing::warn!("icona area di notifica non aggiunta (ritento piu' tardi)");
            }
            SINK.with(|s| {
                *s.borrow_mut() = Some(Sink {
                    tx,
                    wake: Box::new(wake),
                    taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
                    data,
                    shown,
                });
            });
            Some(Self { hwnd, icon, rx })
        }
    }

    /// Notifica di sistema (balloon). Testi troncati ai limiti di Windows (64/256 caratteri).
    pub fn notify(&self, title: &str, body: &str) {
        SINK.with(|s| {
            let Some(sink) = s.borrow().as_ref().map(|k| k.data) else {
                return;
            };
            let mut data = sink;
            data.uFlags = NIF_INFO;
            data.dwInfoFlags = NIIF_USER;
            copy_wide(&mut data.szInfoTitle, title);
            copy_wide(&mut data.szInfo, if body.is_empty() { " " } else { body });
            // SAFETY: `data` e' una struttura completa e valida per la durata della chiamata.
            let ok = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool();
            tracing::debug!("notifica di sistema inviata: {ok}");
        });
    }

    /// Vero se l'icona e' nell'area di notifica (se manca, ritenta l'aggiunta).
    pub fn ensure_shown(&self) -> bool {
        let shown = SINK.with(|s| s.borrow().as_ref().is_some_and(|k| k.shown));
        shown || add_icon()
    }
}

/// `NIM_ADD` dell'icona (anche dopo il riavvio di Explorer); aggiorna `shown`.
fn add_icon() -> bool {
    SINK.with(|s| {
        let mut b = s.borrow_mut();
        let Some(sink) = b.as_mut() else {
            return false;
        };
        // SAFETY: dati dell'icona validi (handle posseduti da `Tray`).
        sink.shown = unsafe { Shell_NotifyIconW(NIM_ADD, &sink.data) }.as_bool();
        sink.shown
    })
}

impl Drop for Tray {
    fn drop(&mut self) {
        SINK.with(|s| {
            if let Some(sink) = s.borrow_mut().take() {
                // SAFETY: rimuove l'icona aggiunta in `new`; handle validi fino a qui.
                unsafe {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &sink.data);
                }
            }
        });
        // SAFETY: finestra e icona create in `new` e non piu' usate.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            if !self.icon.is_invalid() {
                let _ = DestroyIcon(self.icon);
            }
        }
    }
}

fn emit(ev: TrayEvent) {
    SINK.with(|s| {
        if let Some(sink) = s.borrow().as_ref() {
            let _ = sink.tx.send(ev);
            (sink.wake)();
        }
    });
}

/// Menu del tasto destro (nativo, modale). Ritorna la voce scelta.
fn context_menu(hwnd: HWND) -> Option<TrayEvent> {
    // SAFETY: menu creato e distrutto qui; `hwnd` e' la finestra dell'icona.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let _ = AppendMenuW(menu, MF_STRING, ID_OPEN, w!("Apri Chrust"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, ID_QUIT, w!("Esci da Chrust"));
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // senza questo il menu non si chiude cliccando altrove
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        match cmd.0 as usize {
            ID_OPEN => Some(TrayEvent::Open),
            ID_QUIT => Some(TrayEvent::Quit),
            _ => None,
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_TRAY {
        let ev = match lp.0 as u32 {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK => Some(TrayEvent::Open),
            WM_RBUTTONUP | WM_CONTEXTMENU => context_menu(hwnd),
            NIN_BALLOONUSERCLICK => Some(TrayEvent::NotificationClicked),
            _ => None,
        };
        if let Some(ev) = ev {
            emit(ev);
        }
        return LRESULT(0);
    }
    let readd = SINK.with(|s| {
        s.borrow()
            .as_ref()
            .is_some_and(|k| k.taskbar_created != 0 && k.taskbar_created == msg)
    });
    if readd {
        add_icon();
        return LRESULT(0);
    }
    // SAFETY: inoltro standard dei messaggi non gestiti.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// Copia `s` in un buffer UTF-16 a lunghezza fissa, troncando e terminando con NUL.
fn copy_wide(dst: &mut [u16], s: &str) {
    let max = dst.len().saturating_sub(1);
    let mut n = 0;
    for (d, u) in dst.iter_mut().zip(s.encode_utf16().take(max)) {
        *d = u;
        n += 1;
    }
    if n == max && s.encode_utf16().count() > max && max >= 1 {
        dst[max - 1] = '…' as u16;
    }
    dst[n] = 0;
}

/// Una copia che gira da Download o da una cartella temporanea non si avvia da sola: li' un
/// altro file potrebbe prenderne il nome ed essere eseguito a ogni accesso.
fn autostart_allowed(exe: &std::path::Path) -> bool {
    let inside_temp = exe.starts_with(std::env::temp_dir());
    let downloads = exe.parent().is_some_and(|d| {
        d.components().any(|c| {
            let c = c.as_os_str().to_string_lossy().to_lowercase();
            c == "downloads" || c == "download"
        })
    });
    !inside_temp && !downloads
}

/// Avvio automatico con Windows (HKCU\...\Run), nascosto nell'area di notifica.
pub fn set_autostart(enable: bool) -> windows::core::Result<()> {
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW,
    };
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    if enable {
        let exe = crate::install::installed_exe()
            .filter(|p| p.exists())
            .or_else(|| std::env::current_exe().ok())
            .ok_or_else(windows::core::Error::from_thread)?;
        if !autostart_allowed(&exe) {
            // toglie anche una voce scritta da una versione precedente
            set_autostart(false)?;
            return Err(windows::core::Error::new(
                windows::Win32::Foundation::E_ACCESSDENIED,
                "installa Chrust, o spostalo fuori da Download, per avviarlo con Windows",
            ));
        }
        let value: Vec<u16> = format!("\"{}\" --background", exe.display())
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: buffer UTF-16 terminato da NUL, lunghezza in byte esatta.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key,
                w!("Chrust"),
                REG_SZ.0,
                Some(value.as_ptr().cast()),
                (value.len() * 2) as u32,
            )
        }
        .ok()
    } else {
        // SAFETY: chiave e nome valore costanti; valore assente = gia' disattivato.
        let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, w!("Chrust")) };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{autostart_allowed, copy_wide};

    #[test]
    fn no_autostart_from_download_folders() {
        let p = std::path::Path::new;
        assert!(!autostart_allowed(p("C:\\Users\\a\\Downloads\\Chrust.exe")));
        assert!(!autostart_allowed(
            &std::env::temp_dir().join("x\\Chrust.exe")
        ));
        assert!(autostart_allowed(p(
            "C:\\Users\\a\\AppData\\Local\\Programs\\Chrust\\Chrust.exe"
        )));
    }

    #[test]
    fn copy_wide_truncates_and_terminates() {
        let mut b = [1u16; 6];
        copy_wide(&mut b, "ciao");
        assert_eq!(&b[..5], &[99, 105, 97, 111, 0]);
        let mut b = [1u16; 4];
        copy_wide(&mut b, "abcdef");
        assert_eq!(b, [97, 98, '…' as u16, 0]);
    }
}
