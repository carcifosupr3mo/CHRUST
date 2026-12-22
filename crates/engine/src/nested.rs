//! Riconosce se si sta girando dentro una chiamata di WebView2.
//!
//! Durante una sua chiamata COM, WebView2 lascia passare le richieste di ridisegno: un frame di
//! Chrust puo' quindi girare "dentro" WebView2. Creare una pagina in quel momento si blocca: la
//! risposta arriverebbe solo dopo la fine della chiamata esterna, che aspetta noi. Chi crea pagine
//! lo chiede prima e, se serve, rimanda al frame dopo.

use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleHandleExW, GetModuleHandleW,
};
use windows::core::{PCWSTR, w};

const DEEP: usize = 400;

/// Vero se sulla pila delle chiamate c'e' WebView2 o un'attesa di COM.
pub(crate) fn inside_webview_call() -> bool {
    // SAFETY: nomi costanti terminati da zero; gli handle servono solo per il confronto.
    let outer = unsafe {
        [
            GetModuleHandleW(w!("EmbeddedBrowserWebView.dll")),
            GetModuleHandleW(w!("combase.dll")),
        ]
    };
    let outer: Vec<HMODULE> = outer.into_iter().flatten().collect();
    if outer.is_empty() {
        return false;
    }
    let mut frames = [std::ptr::null_mut(); DEEP];
    // SAFETY: il vettore ha posto per tutti gli indirizzi richiesti.
    let n = usize::from(unsafe { RtlCaptureStackBackTrace(0, &mut frames, None) });
    frames[..n.min(DEEP)].iter().any(|f| {
        let mut m = HMODULE::default();
        let flags =
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        // SAFETY: con FROM_ADDRESS il "nome" e' un indirizzo qualsiasi e non viene letto; il
        // conteggio dei riferimenti del modulo non cambia.
        let found = unsafe { GetModuleHandleExW(flags, PCWSTR(f.cast()), &mut m) }.is_ok();
        found && outer.contains(&m)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ordinary_call_is_not_nested() {
        assert!(!inside_webview_call());
    }
}
