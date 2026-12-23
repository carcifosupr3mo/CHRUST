//! Finestre native di Windows: selezione file (`GetOpenFileNameW`), "Salva con nome"
//! (`GetSaveFileNameW`), selezione cartella
//! (`SHBrowseForFolderW`) e riporto del focus tastiera sulla finestra principale.

use std::path::PathBuf;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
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
            // gli appunti li scrive qualunque programma: il testo puo' non finire con uno zero,
            // quindi si legge al massimo quanto e' grande il blocco
            let units = (GlobalSize(hg) / std::mem::size_of::<u16>()).min(1_048_576);
            let ptr = GlobalLock(hg) as *const u16;
            if ptr.is_null() {
                return None;
            }
            // SAFETY: il blocco resta degli appunti finche' sono aperti e contiene `units` unita'.
            let block = std::slice::from_raw_parts(ptr, units);
            let text = String::from_utf16_lossy(utf16_until_nul(block));
            let _ = GlobalUnlock(hg);
            (units > 0).then_some(text)
        })();
        let _ = CloseClipboard();
        out
    }
}

/// Il testo fino al primo zero, senza mai uscire da `block`.
fn utf16_until_nul(block: &[u16]) -> &[u16] {
    let end = block.iter().position(|&c| c == 0).unwrap_or(block.len());
    &block[..end]
}

/// Mette `data` negli appunti aperti, nel formato `format`.
///
/// # Safety
/// Gli appunti devono essere aperti da questo thread.
unsafe fn put_format(format: u32, data: &[u8]) -> bool {
    // SAFETY: memoria GMEM_MOVEABLE grande `data.len()`, trasferita a SetClipboardData in caso
    // di successo.
    unsafe {
        let Ok(hg) = GlobalAlloc(GMEM_MOVEABLE, data.len()) else {
            return false;
        };
        let dst = GlobalLock(hg) as *mut u8;
        if dst.is_null() {
            return false;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), dst, data.len());
        let _ = GlobalUnlock(hg);
        SetClipboardData(format, Some(HANDLE(hg.0))).is_ok()
    }
}

fn put_clipboard(hwnd: isize, text: &str, secret: bool) -> bool {
    let owner = (hwnd != 0).then_some(HWND(hwnd as *mut _));
    let bytes: Vec<u8> = text
        .encode_utf16()
        .chain(Some(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    // SAFETY: appunti aperti e chiusi qui; `put_format` li usa solo da aperti.
    unsafe {
        if OpenClipboard(owner).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let done = put_format(CF_UNICODETEXT_FMT, &bytes);
        if done && secret {
            // i formati con cui i gestori di password chiedono a Windows di non tenere il
            // contenuto nella cronologia (Win+V) e di non mandarlo agli altri dispositivi
            let no = 0u32.to_le_bytes();
            for (name, data) in [
                (
                    windows::core::w!("ExcludeClipboardContentFromMonitorProcessing"),
                    &no[..1],
                ),
                (windows::core::w!("CanIncludeInClipboardHistory"), &no[..]),
                (windows::core::w!("CanUploadToCloudClipboard"), &no[..]),
            ] {
                let format = RegisterClipboardFormatW(name);
                if format != 0 {
                    put_format(format, data);
                }
            }
        }
        let _ = CloseClipboard();
        done
    }
}

/// Scrive `text` direttamente negli appunti di sistema Windows (UTF-16).
pub fn write_clipboard_text(hwnd: isize, text: &str) {
    put_clipboard(hwnd, text, false);
}

/// Scrive una password negli appunti senza che Windows la conservi nella cronologia o la mandi
/// agli appunti degli altri dispositivi. Restituisce il numero che gli appunti hanno adesso:
/// serve a `clear_clipboard_if_unchanged`.
pub fn write_clipboard_secret(hwnd: isize, text: &str) -> Option<u32> {
    // SAFETY: chiamata senza argomenti.
    put_clipboard(hwnd, text, true).then(|| unsafe { GetClipboardSequenceNumber() })
}

/// Svuota gli appunti se contengono ancora cio' che c'era quando avevano il numero `seq`
/// (cioe' se nessuno ha copiato altro nel frattempo). Funziona anche a finestra nascosta.
pub fn clear_clipboard_if_unchanged(seq: u32) {
    // SAFETY: appunti aperti senza finestra proprietaria, svuotati e chiusi qui.
    unsafe {
        if GetClipboardSequenceNumber() == seq && OpenClipboard(None).is_ok() {
            let _ = EmptyClipboard();
            let _ = CloseClipboard();
        }
    }
}

#[cfg(test)]
mod clipboard_tests {
    use super::utf16_until_nul;

    #[test]
    fn text_without_terminator_stays_inside_the_block() {
        assert_eq!(utf16_until_nul(&[104, 105]), &[104, 105]);
        assert_eq!(utf16_until_nul(&[104, 0, 105]), &[104]);
        assert!(utf16_until_nul(&[]).is_empty());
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
