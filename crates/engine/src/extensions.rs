//! Estensioni Chromium scompattate, tramite il supporto di WebView2.
//!
//! WebView2 le tiene per profilo: ogni identita' ha le sue. Le operazioni sono asincrone e
//! servono di una scheda viva con quel profilo; l'esito arriva come evento.

use crate::EngineError;
use crate::engine::{Engine, EngineEvent};
use std::path::Path;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2_13, ICoreWebView2BrowserExtension, ICoreWebView2BrowserExtensionList,
    ICoreWebView2Profile7,
};
use webview2_com::{
    BrowserExtensionEnableCompletedHandler, BrowserExtensionRemoveCompletedHandler,
    ProfileAddBrowserExtensionCompletedHandler, ProfileGetBrowserExtensionsCompletedHandler,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::core::{BOOL, HSTRING, Interface, PWSTR};

/// Estensione presente in un profilo.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtensionInfo {
    pub id: String,
    pub name: String,
    pub enabled: bool,
}

fn com(e: windows::core::Error) -> EngineError {
    EngineError::Com(e.to_string())
}

fn take(p: PWSTR) -> String {
    // SAFETY: stringa allocata da WebView2 con CoTaskMemAlloc, letta una volta e liberata qui.
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

fn info(e: &ICoreWebView2BrowserExtension) -> Option<ExtensionInfo> {
    let (mut id, mut name, mut on) = (PWSTR::null(), PWSTR::null(), BOOL(0));
    // SAFETY: interfaccia valida per la durata della chiamata; puntatori di uscita validi.
    unsafe {
        e.Id(&mut id).ok()?;
        e.Name(&mut name).ok()?;
        e.IsEnabled(&mut on).ok()?;
    }
    Some(ExtensionInfo {
        id: take(id),
        name: take(name),
        enabled: on.as_bool(),
    })
}

fn items(list: &ICoreWebView2BrowserExtensionList) -> Vec<ICoreWebView2BrowserExtension> {
    let mut n = 0u32;
    // SAFETY: interfaccia valida; `n` e' un puntatore di uscita valido.
    if unsafe { list.Count(&mut n) }.is_err() {
        return Vec::new();
    }
    (0..n)
        // SAFETY: indici sotto `Count`.
        .filter_map(|i| unsafe { list.GetValueAtIndex(i) }.ok())
        .collect()
}

impl Engine {
    fn profile_api(&self, profile: &str) -> Result<ICoreWebView2Profile7, EngineError> {
        let core = self
            .core_for_profile(profile)
            .ok_or_else(|| EngineError::Com("nessuna scheda aperta con questo profilo".into()))?;
        // SAFETY: interfacce COM della WebView, usate sul thread che le ha create.
        unsafe {
            core.cast::<ICoreWebView2_13>()
                .and_then(|c| c.Profile())
                .and_then(|p| p.cast::<ICoreWebView2Profile7>())
        }
        .map_err(com)
    }

    /// Esegue `f` sull'estensione `id` del profilo, se c'e'.
    fn with_extension(
        &self,
        profile: &str,
        id: &str,
        f: impl FnOnce(&ICoreWebView2BrowserExtension) -> windows::core::Result<()> + 'static,
    ) -> Result<(), EngineError> {
        let api = self.profile_api(profile)?;
        let id = id.to_string();
        let handler =
            ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |code, list| {
                code?;
                let found = list
                    .iter()
                    .flat_map(items)
                    .find(|e| info(e).is_some_and(|i| i.id == id));
                match found {
                    Some(e) => f(&e),
                    None => Ok(()),
                }
            }));
        // SAFETY: interfaccia valida; il gestore vive finche' WebView2 lo chiama.
        unsafe { api.GetBrowserExtensions(&handler) }.map_err(com)
    }

    /// Aggiunge al profilo l'estensione della cartella `dir`: arriva `ExtensionAdded`.
    pub fn add_extension(&self, profile: &str, dir: &Path) -> Result<(), EngineError> {
        let api = self.profile_api(profile)?;
        let (sink, profile, dir) = (self.sink(), profile.to_string(), dir.to_path_buf());
        let path = HSTRING::from(dir.as_os_str());
        let handler =
            ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |code, ext| {
                let result = match code {
                    Ok(()) => ext
                        .as_ref()
                        .and_then(info)
                        .ok_or_else(|| "estensione non disponibile".to_string()),
                    Err(e) => Err(e.message()),
                };
                sink(EngineEvent::ExtensionAdded {
                    profile: profile.clone(),
                    dir: dir.clone(),
                    result,
                });
                Ok(())
            }));
        // SAFETY: interfaccia e stringa valide per la chiamata; il gestore vive finche' serve.
        unsafe { api.AddBrowserExtension(&path, &handler) }.map_err(com)
    }

    /// Chiede le estensioni del profilo: arriva `Extensions`.
    pub fn list_extensions(&self, profile: &str) -> Result<(), EngineError> {
        let api = self.profile_api(profile)?;
        let (sink, profile) = (self.sink(), profile.to_string());
        let handler =
            ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |code, list| {
                code?;
                sink(EngineEvent::Extensions {
                    profile: profile.clone(),
                    list: list
                        .iter()
                        .flat_map(items)
                        .filter_map(|e| info(&e))
                        .collect(),
                });
                Ok(())
            }));
        // SAFETY: interfaccia valida; il gestore vive finche' WebView2 lo chiama.
        unsafe { api.GetBrowserExtensions(&handler) }.map_err(com)
    }

    pub fn enable_extension(&self, profile: &str, id: &str, on: bool) -> Result<(), EngineError> {
        self.with_extension(profile, id, move |e| {
            let done = BrowserExtensionEnableCompletedHandler::create(Box::new(|code| code));
            // SAFETY: interfaccia valida per la durata del gestore.
            unsafe { e.Enable(on, &done) }
        })
    }

    pub fn remove_extension(&self, profile: &str, id: &str) -> Result<(), EngineError> {
        self.with_extension(profile, id, move |e| {
            let done = BrowserExtensionRemoveCompletedHandler::create(Box::new(|code| code));
            // SAFETY: interfaccia valida per la durata del gestore.
            unsafe { e.Remove(&done) }
        })
    }
}
