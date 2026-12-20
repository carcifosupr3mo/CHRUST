//! Finestre native di Windows: selezione file (`GetOpenFileNameW`), "Salva con nome"
//! (`GetSaveFileNameW`), selezione cartella
//! (`SHBrowseForFolderW`) e riporto del focus tastiera sulla finestra principale.

use std::path::PathBuf;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
    OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::Shell::{
    BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, SHBrowseForFolderW, SHGetPathFromIDListW,
};
use windows::Win32::UI::WindowsAndMessaging::IsChild;
use windows::core::{PCWSTR, PWSTR};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn path_from_buf(buf: &[u16]) -> Option<PathBuf> {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    (end > 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..end])))
}

/// Finestra "Apri file". `filters`: (descrizione, modello es. "*.png;*.jpg").
pub fn open_file(owner: isize, title: &str, filters: &[(&str, &str)]) -> Option<PathBuf> {
    let mut file = vec![0u16; 2048];
    let mut filter: Vec<u16> = Vec::new();
    for (name, pattern) in filters {
        filter.extend(name.encode_utf16());
        filter.push(0);
        filter.extend(pattern.encode_utf16());
        filter.push(0);
    }
    filter.push(0);
    let title_w = wide(title);
    let mut ofn = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: HWND(owner as *mut _),
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        lpstrTitle: PCWSTR(title_w.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..Default::default()
    };
    // SAFETY: `ofn` punta a buffer (`file`, `filter`, `title_w`) che restano vivi fino al
    // ritorno della chiamata; `nMaxFile` e la lunghezza esatta di `file`.
    let ok = unsafe { GetOpenFileNameW(&mut ofn) }.as_bool();
    if ok { path_from_buf(&file) } else { None }
}

/// Filtro della finestra "Salva con nome": prima il tipo del file proposto, poi tutti i file.
/// Formato Win32: coppie descrizione/modello separate da NUL, chiuse da un NUL doppio.
fn save_filter(ext: Option<&str>) -> Vec<u16> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(e) = ext.filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric())) {
        parts.push(format!("File {} (*.{e})", e.to_uppercase()));
        parts.push(format!("*.{e}"));
    }
    parts.push("Tutti i file (*.*)".into());
    parts.push("*.*".into());
    let mut out: Vec<u16> = Vec::new();
    for p in parts {
        out.extend(p.encode_utf16());
        out.push(0);
    }
    out.push(0);
    out
}

/// Finestra "Salva con nome" di Windows, aperta su `suggested` (cartella + nome proposto).
/// `None` se l'utente annulla.
pub fn save_file(owner: isize, title: &str, suggested: &std::path::Path) -> Option<PathBuf> {
    let mut file = vec![0u16; 2048];
    let name: Vec<u16> = suggested
        .file_name()
        .map(|n| n.to_string_lossy().encode_utf16().collect())
        .unwrap_or_default();
    let n = name.len().min(file.len() - 1);
    file[..n].copy_from_slice(&name[..n]);
    let dir = suggested
        .parent()
        .map(|d| wide(&d.to_string_lossy()))
        .unwrap_or_else(|| vec![0]);
    let ext = suggested
        .extension()
        .map(|e| e.to_string_lossy().into_owned());
    let filter = save_filter(ext.as_deref());
    let def_ext = wide(ext.as_deref().unwrap_or(""));
    let title_w = wide(title);
    let mut ofn = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: HWND(owner as *mut _),
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        lpstrInitialDir: PCWSTR(dir.as_ptr()),
        lpstrTitle: PCWSTR(title_w.as_ptr()),
        lpstrDefExt: PCWSTR(def_ext.as_ptr()),
        Flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..Default::default()
    };
    // SAFETY: `ofn` punta a buffer (`file`, `filter`, `dir`, `def_ext`, `title_w`) vivi fino
    // al ritorno della chiamata; `nMaxFile` e' la lunghezza esatta di `file`.
    let ok = unsafe { GetSaveFileNameW(&mut ofn) }.as_bool();
    if ok { path_from_buf(&file) } else { None }
}

/// Selftest: preme OK/Annulla sulla finestra di dialogo visibile di questo processo con
/// quel titolo, riprovando finche' si chiude (appena creata ignora i comandi).
/// False se la finestra non c'e' (ancora) o non si e' chiusa.
pub fn press_dialog_button(title: &str, ok: bool) -> bool {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowThreadProcessId, IDCANCEL, IDOK, IsWindow, IsWindowVisible,
        PostMessageW, WM_COMMAND,
    };
    let class = wide("#32770");
    let title_w = wide(title);
    // SAFETY: stringhe UTF-16 terminate vive per la durata delle chiamate; l'HWND trovato
    // viene usato solo se appartiene a questo processo.
    unsafe {
        let Ok(hwnd) = FindWindowW(PCWSTR(class.as_ptr()), PCWSTR(title_w.as_ptr())) else {
            return false;
        };
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != std::process::id() || !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        let id = if ok { IDOK } else { IDCANCEL };
        for _ in 0..10 {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let _ = PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(id.0 as usize), LPARAM(0));
            for _ in 0..10 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                if !IsWindow(Some(hwnd)).as_bool() {
                    return true;
                }
            }
        }
        false
    }
}

/// Finestra "Scegli cartella".
pub fn pick_folder(owner: isize, title: &str) -> Option<PathBuf> {
    let title_w = wide(title);
    let mut name = vec![0u16; 260];
    let bi = BROWSEINFOW {
        hwndOwner: HWND(owner as *mut _),
        pszDisplayName: PWSTR(name.as_mut_ptr()),
        lpszTitle: PCWSTR(title_w.as_ptr()),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
        ..Default::default()
    };
    // SAFETY: `bi` referenzia buffer validi per la durata della chiamata; l'ITEMIDLIST
    // restituito viene liberato con `CoTaskMemFree` dopo la conversione in percorso.
    unsafe {
        let pidl = SHBrowseForFolderW(&bi);
        if pidl.is_null() {
            return None;
        }
        let mut path = [0u16; 260];
        let ok = SHGetPathFromIDListW(pidl, &mut path).as_bool();
        CoTaskMemFree(Some(pidl as *const _));
        if ok { path_from_buf(&path) } else { None }
    }
}

/// Riporta il focus tastiera Win32 sulla finestra principale di eframe: WebView2 lo sposta
/// sul proprio HWND figlio, e senza questo la barra URL non riceve selezione/digitazione.
pub fn focus_parent(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    // SAFETY: SetFocus con un HWND della stessa thread; un handle non valido da' solo un errore.
    let _ = unsafe { SetFocus(Some(HWND(hwnd as *mut _))) };
}

/// Vero se il focus tastiera Win32 appartiene attualmente a un HWND figlio (es. WebView2).
pub fn child_has_focus(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    // SAFETY: chiamate di sola lettura su HWND della stessa thread.
    unsafe {
        let cur = GetFocus();
        !cur.0.is_null() && cur.0 != hwnd as *mut _ && IsChild(HWND(hwnd as *mut _), cur).as_bool()
    }
}

const CF_UNICODETEXT_FMT: u32 = 13;

/// Legge il testo corrente dagli appunti di sistema Windows (UTF-16).
pub fn read_clipboard_text(hwnd: isize) -> Option<String> {
    let owner = (hwnd != 0).then_some(HWND(hwnd as *mut _));
    // SAFETY: OpenClipboard/GetClipboardData/GlobalLock usati in sequenza e chiusi prima del return.
    unsafe {
        OpenClipboard(owner).ok()?;
        let out = (|| {
            let h = GetClipboardData(CF_UNICODETEXT_FMT).ok()?;
            if h.0.is_null() {
                return None;
            }
            let hg = HGLOBAL(h.0);
            let ptr = GlobalLock(hg) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while len < 1_048_576 && *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let text = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(hg);
            Some(text)
        })();
        let _ = CloseClipboard();
        out
    }
}

/// Scrive `text` direttamente negli appunti di sistema Windows (UTF-16).
pub fn write_clipboard_text(hwnd: isize, text: &str) {
    let owner = (hwnd != 0).then_some(HWND(hwnd as *mut _));
    let buf: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let bytes = buf.len() * std::mem::size_of::<u16>();
    // SAFETY: memoria GMEM_MOVEABLE trasferita a SetClipboardData in caso di successo.
    unsafe {
        if OpenClipboard(owner).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(hg) = GlobalAlloc(GMEM_MOVEABLE, bytes)
            && !hg.0.is_null()
        {
            let dst = GlobalLock(hg) as *mut u16;
            if !dst.is_null() {
                std::ptr::copy_nonoverlapping(buf.as_ptr(), dst, buf.len());
                let _ = GlobalUnlock(hg);
                let _ = SetClipboardData(CF_UNICODETEXT_FMT, Some(HANDLE(hg.0)));
            }
        }
        let _ = CloseClipboard();
    }
}

#[cfg(test)]
mod tests {
    use super::save_filter;

    #[test]
    fn save_filter_offers_file_type_then_all_files() {
        let f = String::from_utf16_lossy(&save_filter(Some("jpg")));
        assert_eq!(f, "File JPG (*.jpg)\0*.jpg\0Tutti i file (*.*)\0*.*\0\0");
        // estensioni strane (spazi, punti) non entrano nel filtro
        let f = String::from_utf16_lossy(&save_filter(Some("a b")));
        assert_eq!(f, "Tutti i file (*.*)\0*.*\0\0");
        let f = String::from_utf16_lossy(&save_filter(None));
        assert!(f.starts_with("Tutti i file"));
    }
}
