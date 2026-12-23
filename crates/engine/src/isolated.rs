//! Script di Chrust in un mondo isolato della pagina.
//!
//! Il sito non vede queste funzioni ne' puo' sostituirle: condivide con loro solo il documento.
//! Serve a cio' che decide per conto dell'utente (registratore di azioni), dove una pagina ostile
//! non deve poter falsificare ne' le domande ne' le risposte.

use crate::EngineError;
use crate::engine::{Engine, EngineEvent, TabId};
use serde_json::{Value, json};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use webview2_com::{
    CallDevToolsProtocolMethodCompletedHandler, DevToolsProtocolEventReceivedEventHandler,
    take_pwstr,
};
use windows::core::{HSTRING, PWSTR};

const WORLD: &str = "chrust";
/// Oltre il massimo che serve davvero (60 campi da 4000 caratteri, con gli escape).
const MAX_REPLY: usize = 8 * 1024 * 1024;

type Done = Box<dyn FnOnce(Result<Value, String>)>;

/// Un comando del DevTools Protocol, con la risposta gia' letta.
fn call(core: &ICoreWebView2, method: &str, params: &Value, done: Done) {
    let slot = std::rc::Rc::new(std::cell::Cell::new(Some(done)));
    let in_answer = slot.clone();
    let handler =
        CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |code, text| {
            if let Some(done) = in_answer.take() {
                done(match code {
                    // si legge sul thread che disegna tutto: una pagina non deve poterlo occupare
                    Ok(()) if text.len() > MAX_REPLY => Err("risposta troppo grande".into()),
                    Ok(()) => serde_json::from_str(&text).map_err(|e| e.to_string()),
                    Err(e) => Err(e.message()),
                });
            }
            Ok(())
        }));
    // SAFETY: interfaccia e stringhe valide per la chiamata; il gestore vive finche' serve.
    let sent = unsafe {
        core.CallDevToolsProtocolMethod(
            &HSTRING::from(method),
            &HSTRING::from(params.to_string()),
            &handler,
        )
    };
    if let Err(e) = sent
        && let Some(done) = slot.take()
    {
        done(Err(e.message()));
    }
}

impl Engine {
    /// Esegue `js` nel mondo della pagina; `done` riceve il risultato come testo JSON ("null" se
    /// non c'e'). Non si usa `ExecuteScript`: per WebView2 vale come un clic della persona, e una
    /// pagina ne approfitterebbe per aprire finestre o passare a schermo intero.
    pub(crate) fn eval_page(
        &self,
        id: TabId,
        js: &str,
        done: impl FnOnce(String) + 'static,
    ) -> Result<(), EngineError> {
        let ask = json!({"expression": js, "returnByValue": true, "userGesture": false});
        call(
            &self.core(id)?,
            "Runtime.evaluate",
            &ask,
            Box::new(move |r| {
                let v = r.map(|mut v| v["result"]["value"].take());
                done(v.unwrap_or_default().to_string());
            }),
        );
        Ok(())
    }

    /// Esegue `js` nel mondo isolato della pagina principale: arriva `DevTools` con lo stesso
    /// `tag` e la risposta di `Runtime.evaluate`. Tra una chiamata e l'altra il mondo resta lo
    /// stesso, finche' la pagina non cambia.
    pub fn eval_isolated(&self, id: TabId, js: &str, tag: u64) -> Result<(), EngineError> {
        self.eval_isolated_with(id, js, tag, false, false)
    }

    /// Come `eval_isolated`; `wait`: aspetta la promessa restituita; `gesture`: come se nascesse
    /// da un gesto della persona (che e' avvenuto in Chrust).
    pub fn eval_isolated_with(
        &self,
        id: TabId,
        js: &str,
        tag: u64,
        wait: bool,
        gesture: bool,
    ) -> Result<(), EngineError> {
        let core = self.core(id)?;
        let sink = self.sink();
        let js = js.to_string();
        let answer = move |r: Result<Value, String>| {
            sink(EngineEvent::DevTools {
                tab: id,
                tag,
                result: r.map(|v| v.to_string()),
            });
        };
        let (c2, c3) = (core.clone(), core.clone());
        call(
            &core,
            "Page.getFrameTree",
            &json!({}),
            Box::new(move |r| {
                let frame = match r {
                    Ok(v) => v["frameTree"]["frame"]["id"].clone(),
                    Err(e) => return answer(Err(e)),
                };
                call(
                    &c2,
                    "Page.createIsolatedWorld",
                    &json!({"frameId": frame, "worldName": WORLD}),
                    Box::new(move |r| {
                        let context = match r {
                            Ok(v) => v["executionContextId"].clone(),
                            Err(e) => return answer(Err(e)),
                        };
                        call(
                            &c3,
                            "Runtime.evaluate",
                            &json!({"expression": js, "contextId": context, "returnByValue": true,
                                "awaitPromise": wait, "userGesture": gesture}),
                            Box::new(answer),
                        );
                    }),
                );
            }),
        );
        Ok(())
    }

    /// Da adesso `window.<name>(testo)`, che esiste solo nel mondo isolato, manda
    /// `EngineEvent::Binding`.
    pub fn listen_isolated(&mut self, id: TabId, name: &str) -> Result<(), EngineError> {
        let core = self.core(id)?;
        if self.listening(id) {
            return Ok(());
        }
        let com = |e: windows::core::Error| EngineError::Com(e.to_string());
        let sink = self.sink();
        // SAFETY: interfaccia valida; il gestore resta registrato finche' vive la pagina.
        unsafe {
            let events = core
                .GetDevToolsProtocolEventReceiver(&HSTRING::from("Runtime.bindingCalled"))
                .map_err(com)?;
            let handler =
                DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let mut text = PWSTR::null();
                        args.ParameterObjectAsJson(&mut text)?;
                        let v: Value = serde_json::from_str(&take_pwstr(text)).unwrap_or_default();
                        sink(EngineEvent::Binding {
                            tab: id,
                            name: v["name"].as_str().unwrap_or("").to_string(),
                            payload: v["payload"].as_str().unwrap_or("").to_string(),
                        });
                    }
                    Ok(())
                }));
            let mut token = 0i64;
            events
                .add_DevToolsProtocolEventReceived(&handler, &mut token)
                .map_err(com)?;
        }
        self.set_listening(id);
        call(&core, "Runtime.enable", &json!({}), Box::new(|_| {}));
        call(
            &core,
            "Runtime.addBinding",
            &json!({"name": name, "executionContextName": WORLD}),
            Box::new(|_| {}),
        );
        Ok(())
    }
}
