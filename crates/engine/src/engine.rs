//! Tab/WebView registry living on the main thread.

use crate::EngineError;
use crate::keys::{KeyPress, Mods, Reserved, reserved};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::raw_window_handle::HasWindowHandle;
use wry::{
    PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows,
    WebViewExtWindows,
};

pub type TabId = u64;

/// Decides whether a network request must be blocked (implemented by the ad blocker).
pub trait RequestFilter: Send + Sync {
    fn should_block(&self, url: &str, source_url: &str, kind: &str) -> bool;
}

/// Per-tab creation options.
#[derive(Debug, Clone, Default)]
pub struct TabOptions {
    /// WebView2 profile (Workspace): isolated cookies and storage inside the shared environment.
    pub profile: String,
    /// Profilo in memoria: cookie e dati spariscono con l'ultima scheda che lo usa.
    pub private: bool,
    /// `Some(true)` asks sites for their dark theme, `Some(false)` light, `None` follows the OS.
    pub dark: Option<bool>,
    /// Copia salvata: niente script, niente rete, nessuno script di Chrust.
    pub offline: bool,
}

/// Rectangle in physical pixels, relative to the main window client area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PxRect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl PxRect {
    fn to_wry(self) -> Rect {
        Rect {
            position: PhysicalPosition::new(self.x, self.y).into(),
            size: PhysicalSize::new(self.w.max(1), self.h.max(1)).into(),
        }
    }
}

/// Events produced by WebViews, drained by the UI once per frame.
#[derive(Debug, Clone)]
pub enum EngineEvent {
    Navigated {
        tab: TabId,
        url: String,
    },
    Title {
        tab: TabId,
        title: String,
    },
    Loading {
        tab: TabId,
        loading: bool,
    },
    /// A page asked for a new window (`target=_blank`, `window.open`).
    /// Clic su un collegamento dentro una copia salvata: fermato, decide l'utente.
    OfflineLink {
        url: String,
    },
    NewTab {
        from: TabId,
        url: String,
    },
    /// La pagina ha chiesto una finestra senza che la persona facesse nulla: non si e' aperta.
    PopupBlocked {
        tab: TabId,
        url: String,
    },
    /// Durante un'azione di Claude la scheda voleva passare a un sito non consentito: fermata.
    AgentBlocked {
        tab: TabId,
        host: String,
    },
    /// Il certificato del sito non e' valido (la pagina di avviso e' di WebView2).
    CertError {
        tab: TabId,
        url: String,
    },
    DownloadStarted {
        tab: TabId,
        url: String,
        path: PathBuf,
    },
    DownloadFinished {
        url: String,
        path: Option<PathBuf>,
        success: bool,
    },
    /// Download di un file eseguibile sospeso: rispondere con `Engine::answer_download`
    /// (o `Engine::answer_download_to` dopo aver chiesto dove salvarlo).
    DownloadConfirm {
        tab: TabId,
        id: u64,
        url: String,
        name: String,
        /// Percorso proposto (cartella download + nome libero).
        path: PathBuf,
    },
    /// "Chiedi dove salvare ogni file": download sospeso finche' l'utente sceglie il
    /// percorso; rispondere con `Engine::answer_download_to`.
    DownloadSaveAs {
        tab: TabId,
        id: u64,
        url: String,
        path: PathBuf,
    },
    /// Message from the injected page script (max 64 KB, see §6).
    Ipc {
        tab: TabId,
        msg: String,
        /// URL del frame che ha inviato il messaggio.
        source: String,
    },
    /// Number of requests blocked so far in this tab.
    Blocked {
        tab: TabId,
        count: u32,
    },
    /// Result of `eval_cb`.
    Eval {
        tab: TabId,
        tag: u64,
        json: String,
    },
    /// Clic destro su un'immagine: Chrust mostra il suo menu (`menu-contestuale-immagine.png`).
    /// `commands` sono i comandi nativi di WebView2 disponibili (es. `copyImage`, `saveImageAs`).
    ImageMenu {
        tab: TabId,
        src: String,
        commands: Vec<String>,
        /// Punto del clic rispetto all'angolo della WebView.
        at: (i32, i32),
    },
    /// Audio started/stopped in the page (`IsDocumentPlayingAudio`).
    Audio {
        tab: TabId,
        playing: bool,
    },
    /// Scroll position and dirty-form state requested with `request_state`.
    State {
        tab: TabId,
        json: String,
    },
    /// Immagine JPEG della pagina chiesta con `capture_preview` (vuota se non riuscita).
    Preview {
        tab: TabId,
        jpeg: Vec<u8>,
    },
    /// Renderer or browser process failed (§3.12): the UI shows the "tab crashed" page.
    Crashed {
        tab: TabId,
        kind: i32,
    },
    /// Il processo di un riquadro (iframe) e' terminato: il resto della pagina e' vivo.
    FrameCrashed {
        tab: TabId,
    },
    /// La pagina non risponde ai comandi da alcuni secondi (si ripete finche' resta bloccata).
    Unresponsive {
        tab: TabId,
    },
    /// An element (video) entered/left HTML fullscreen (§3.14).
    FullScreen {
        tab: TabId,
        on: bool,
    },
    /// Browser shortcut pressed while the page had the focus.
    Key {
        tab: TabId,
        key: KeyPress,
        /// Combinazione con due tasti (`Reserved::with`).
        chord: bool,
    },
    /// Notifica web (`new Notification(...)` / service worker) intercettata: l'app la mostra
    /// come notifica di Windows; il clic va riportato con `Engine::click_notification`.
    WebNotification {
        tab: TabId,
        origin: String,
        title: String,
        body: String,
    },
    /// Un sito chiede di inviare notifiche: rispondere con `Engine::answer_notification_permission`.
    NotificationPermission {
        tab: TabId,
        origin: String,
    },
    /// Risultato di `probe_google_session`: nel profilo c'e' (o no) un login Google valido.
    GoogleSession {
        profile: String,
        signed_in: bool,
    },
    /// Navigazione fermata verso un sito che ha una destinazione propria (`Engine::set_routes`):
    /// aprirlo altrove, oppure `allow_navigation` e ricaricarlo.
    Reroute {
        tab: TabId,
        url: String,
    },
    /// Risposta a `Engine::devtools` (JSON, o l'errore).
    DevTools {
        tab: TabId,
        tag: u64,
        result: Result<String, String>,
    },
    /// Messaggio dal mondo isolato (`Engine::listen_isolated`).
    Binding {
        tab: TabId,
        name: String,
        payload: String,
    },
    /// Risposta a `Engine::ask_permissions`: (tipo, consentito).
    Permissions {
        tab: TabId,
        origin: String,
        list: Vec<(i32, bool)>,
    },
    /// Esito di `Engine::add_extension`.
    ExtensionAdded {
        profile: String,
        dir: PathBuf,
        result: Result<crate::ExtensionInfo, String>,
    },
    /// Risposta a `Engine::list_extensions`.
    Extensions {
        profile: String,
        list: Vec<crate::ExtensionInfo>,
    },
    /// "Solo HTTPS": una navigazione http:// e' stata fermata; aprire `url` (https).
    HttpsUpgrade {
        tab: TabId,
        url: String,
    },
    /// Il sito non risponde in HTTPS (errore o rimando a http): chiedere se aprire `url` in http.
    HttpsUnavailable {
        tab: TabId,
        url: String,
        host: String,
    },
}

/// Al posto di un profilo in `Engine::set_routes`: va bene qualunque identita' temporanea.
pub const ANY_TEMPORARY: &str = "tmp-*";

/// Siti da aprire in un profilo preciso, condivisi con i gestori di navigazione.
#[derive(Default)]
struct Routes {
    /// (dominio, profilo atteso)
    list: RefCell<Vec<(String, String)>>,
    /// Ultimo sito di ogni scheda: dentro lo stesso sito non si ferma piu' nulla.
    last: RefCell<HashMap<TabId, String>>,
    /// Navigazioni gia' valutate, da lasciar passare una volta.
    allowed: RefCell<std::collections::HashSet<(TabId, String)>>,
}

impl Routes {
    fn domain_of(&self, host: &str) -> Option<(String, String)> {
        self.list
            .borrow()
            .iter()
            .find(|(d, _)| {
                host == d
                    || host
                        .strip_suffix(d.as_str())
                        .is_some_and(|h| h.ends_with('.'))
            })
            .cloned()
    }

    /// `url` appartiene a un sito che deve aprirsi in un altro profilo.
    fn elsewhere(&self, profile: &str, url: &str) -> bool {
        self.domain_of(&host_of(url)).is_some_and(|(_, want)| {
            want != profile && !(want == ANY_TEMPORARY && profile.starts_with("tmp-"))
        })
    }

    /// Vero se la navigazione va fermata e valutata: si entra in un sito che ha una
    /// destinazione propria da una scheda che usa un altro profilo.
    fn intercept(&self, tab: TabId, profile: &str, url: &str) -> bool {
        let host = host_of(url);
        let before = self.last.borrow().get(&tab).cloned().unwrap_or_default();
        let wanted = self.domain_of(&host);
        let stop = wanted.as_ref().is_some_and(|(domain, want)| {
            want != profile
                && !(want == ANY_TEMPORARY && profile.starts_with("tmp-"))
                && self.domain_of(&before).map(|b| b.0).as_ref() != Some(domain)
                && !self.allowed.borrow_mut().remove(&(tab, url.to_string()))
        });
        if !stop {
            self.last.borrow_mut().insert(tab, host);
        }
        stop
    }
}

/// Stato di "Solo HTTPS", condiviso con i gestori di navigazione delle schede.
#[derive(Default)]
pub struct HttpsGuard {
    pub on: std::cell::Cell<bool>,
    /// Selftest: questa porta di 127.0.0.1 (chiusa) viene trattata come un sito pubblico.
    pub test_port: std::cell::Cell<u16>,
    /// Siti aperti in http su scelta dell'utente (fino alla chiusura).
    allowed: RefCell<std::collections::HashSet<String>>,
    /// Scheda -> (host, indirizzo http originale) mentre si prova la versione https.
    upgrading: RefCell<HashMap<TabId, (String, String)>>,
}

/// Indirizzo da portare in https: `Some((host, url https))` per http:// verso un sito pubblico
/// sulla porta standard. Mai per indirizzi locali o di rete interna (router, NAS, intranet).
pub fn https_upgrade(url: &str, test_port: u16) -> Option<(String, String)> {
    if !url
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
    {
        return None;
    }
    let rest = &url[7..];
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    // "utente@sito": le credenziali nell'indirizzo non passano in https (mai inviate in chiaro)
    let authority = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (h, after) = v6.split_once(']')?;
        let port = after.strip_prefix(':');
        (format!("[{}]", h.to_ascii_lowercase()), port)
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_ascii_lowercase(), Some(p)),
            None => (authority.to_ascii_lowercase(), None),
        }
    };
    let host = host.trim_end_matches('.').to_string();
    if host.is_empty() || host == "[]" {
        return None;
    }
    // selftest: una sola porta locale chiusa fa da "sito senza https"
    if test_port != 0 && host == "127.0.0.1" && port == Some(test_port.to_string().as_str()) {
        return Some((host.clone(), format!("https://{host}:{test_port}{tail}")));
    }
    if is_local_host(&host) {
        return None;
    }
    match port {
        None | Some("") | Some("80") => Some((host.clone(), format!("https://{host}{tail}"))),
        Some(_) => None,
    }
}

fn is_local_host(host: &str) -> bool {
    if let Some(v6) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        return match v6.parse::<std::net::Ipv6Addr>() {
            // loopback, indirizzi locali unici (fc00::/7) e link-local (fe80::/10)
            Ok(ip) => {
                let first = ip.segments()[0];
                ip.is_loopback()
                    || ip.is_unspecified()
                    || (first & 0xfe00) == 0xfc00
                    || (first & 0xffc0) == 0xfe80
            }
            Err(_) => true,
        };
    }
    if !host.contains('.') {
        return true; // localhost, nomi intranet
    }
    const SUFFIXES: [&str; 6] = [
        ".localhost",
        ".local",
        ".lan",
        ".internal",
        ".home.arpa",
        ".test",
    ];
    if SUFFIXES.iter().any(|s| host.ends_with(s)) {
        return true;
    }
    match host.parse::<std::net::Ipv4Addr>() {
        Ok(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified(),
        Err(_) => false,
    }
}

/// Opzioni di risparmio memoria dell'ambiente WebView2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RamPolicy {
    /// "Ultra-Risparmio RAM": meno renderer e livello memoria basso anche sulla scheda attiva.
    pub ultra: bool,
    /// Accelerazione grafica: senza, niente processo GPU di WebView2 (~250-300 MB in meno).
    pub gpu: bool,
    /// Riproduzione con audio senza gesto dell'utente (default: policy standard di Chromium).
    pub autoplay: bool,
    /// RAM del PC in GB (0 = non nota): se non scarseggia, JavaScript e cache non vengono
    /// ristretti.
    pub ram_gb: u64,
}

/// Fino a questa RAM (o se non e' nota) restano tutti i risparmi.
const TIGHT_RAM_GB: u64 = 8;
/// Cache su disco dei siti gia' visti: non occupa RAM. Con 64 MB si riempie in poche visite
/// e le pagine si riscaricano da capo.
const FAST_CACHE: &str = "--disk-cache-size=536870912 --media-cache-size=268435456";
const SMALL_CACHE: &str = "--disk-cache-size=67108864 --media-cache-size=33554432";

/// Argomenti Chromium dell'ambiente condiviso (un solo browser process, meno renderer).
///
/// In Ultra-Risparmio e sui PC con poca RAM anche V8 e la cache su disco sono ristretti (heap
/// compatto: ~35 MB in meno su una web app pesante come WhatsApp). Sugli altri no: con
/// `--optimize-for-size` lo stesso JavaScript impiega circa il 50% in piu' (misurato).
pub fn browser_args(policy: RamPolicy) -> String {
    let limit = if policy.ultra { 2 } else { 4 };
    let tight = policy.ultra || policy.ram_gb <= TIGHT_RAM_GB;
    let cache = if tight { SMALL_CACHE } else { FAST_CACHE };
    let js = match (policy.ultra, tight) {
        (true, _) => " --js-flags=\"--optimize-for-size --max-lazy\"",
        (false, true) => " --js-flags=--optimize-for-size",
        (false, false) => "",
    };
    // Niente `--disable-site-isolation-trials`: l'isolamento dei siti (difesa Spectre) resta
    // attivo anche in Ultra. SmartScreen (reputazione download/phishing) resta attivo.
    let ultra = if policy.ultra {
        " --enable-low-end-device-mode --disable-gpu-shader-disk-cache \
          --enable-features=MemorySaverModeAggressive"
    } else {
        ""
    };
    let gpu = if policy.gpu { "" } else { " --disable-gpu" };
    let autoplay = if policy.autoplay {
        " --autoplay-policy=no-user-gesture-required"
    } else {
        ""
    };
    format!(
        "--disable-features=msWebOOUI,msPdfOOUI,SpareRendererForSitePerProcess,BackForwardCache,Prerender2,Translate \
         --process-per-site --renderer-process-limit={limit} {cache}{js}{ultra}{gpu}{autoplay}"
    )
}

/// Secondi in background dopo i quali una scheda scende al livello memoria basso.
const BACKGROUND_TRIM_SECS: u64 = 30;

type Queue = Rc<RefCell<VecDeque<EngineEvent>>>;
type Waker = std::sync::Arc<dyn Fn() + Send + Sync>;

const MAX_IPC_BYTES: usize = 64 * 1024;

/// Quanto puo' scrivere a Chrust una scheda in un secondo. Le pagine normali mandano pochi
/// messaggi (posizione, titolo, classi da nascondere): oltre questo e' una pagina che vuole
/// tenere occupato il thread che disegna tutto il browser.
const IPC_PER_SECOND: u32 = 200;
const IPC_BYTES_PER_SECOND: usize = 1024 * 1024;

#[derive(Default)]
struct IpcBudget {
    since: Option<Instant>,
    messages: u32,
    bytes: usize,
}

impl IpcBudget {
    fn allow(&mut self, now: Instant, len: usize) -> bool {
        if self
            .since
            .is_none_or(|s| now.duration_since(s) >= Duration::from_secs(1))
        {
            *self = Self {
                since: Some(now),
                ..Self::default()
            };
        }
        self.messages += 1;
        self.bytes += len;
        self.messages <= IPC_PER_SECOND && self.bytes <= IPC_BYTES_PER_SECOND
    }
}

/// La scheda su cui Claude sta agendo e gli host (minuscoli) in cui puo' andare.
pub type AgentScope = Option<(TabId, std::collections::HashSet<String>)>;

/// Vero se durante l'azione di Claude questa navigazione va fermata.
fn agent_blocks(scope: &AgentScope, tab: TabId, url: &str) -> bool {
    let Some((_, hosts)) = scope.as_ref().filter(|(t, _)| *t == tab) else {
        return false;
    };
    let low = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    (low.starts_with("https://") || low.starts_with("http://"))
        && !hosts.contains(
            host_of(url)
                .trim_end_matches('.')
                .to_ascii_lowercase()
                .as_str(),
        )
}

/// Che cosa fare di una finestra chiesta dalla pagina.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Popup {
    /// Copia salvata: i collegamenti li decide la persona.
    Offline,
    /// Nessun gesto e nessun permesso: non si apre.
    Blocked,
    /// Scheda di Chrust.
    Tab,
    /// Finestra popup vera di WebView2 (`window.open` con dimensioni: accessi, pagamenti).
    Window,
}

/// `wanted`: nata da un gesto della persona, o da un sito a cui l'ha permesso. La finestra vera
/// mantiene il legame con la pagina che l'ha aperta, ma mai nel profilo sbagliato: un sito usa
/// e getta lascerebbe li' i suoi dati.
fn popup_decision(offline: bool, wanted: bool, sized: bool, wrong_place: bool) -> Popup {
    if offline {
        Popup::Offline
    } else if !wanted {
        Popup::Blocked
    } else if sized && !wrong_place {
        Popup::Window
    } else {
        Popup::Tab
    }
}

/// `host` e' uno dei siti permessi, o un suo sottodominio.
fn popup_site_allowed(sites: &[String], host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    let host = host.split(':').next().unwrap_or("");
    !host.is_empty()
        && sites.iter().any(|s| {
            host == s || (host.ends_with(s.as_str()) && host[..host.len() - s.len()].ends_with('.'))
        })
}

/// Restituisce `(user_agent, sec_ch_ua, sec_ch_ua_full)` privi di qualsiasi riferimento a Edge,
/// mantenendo la versione reale del motore Chromium e aggiungendo il brand `Chrust`.
pub fn chrust_identity(runtime_ver: Option<&str>) -> (String, String, String) {
    let full = runtime_ver
        .map(str::trim)
        .filter(|v| !v.is_empty() && v.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .unwrap_or("134.0.0.0");
    let major = full.split('.').next().unwrap_or("134");
    let ua = format!(
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Safari/537.36"
    );
    let ch_ua =
        format!("\"Chromium\";v=\"{major}\", \"Google Chrome\";v=\"{major}\", \"Chrust\";v=\"1\"");
    let ch_full = format!(
        "\"Chromium\";v=\"{full}\", \"Google Chrome\";v=\"{full}\", \"Chrust\";v=\"1.2.0\""
    );
    (ua, ch_ua, ch_full)
}

/// Script injected in every page: purges Edge Client Hints, reports location and dirty-form state.
const INIT_SCRIPT: &str = r#"(function(){
if(window.__chrust)return;window.__chrust=1;
try{var uad=navigator.userAgentData;if(uad&&uad.brands){
var m=(navigator.userAgent.match(/Chrome\/(\d+)/)||[0,'134'])[1];
var mapB=function(arr,full){var out=(arr||[]).filter(function(b){return !/Edge/i.test(b.brand)});
if(!out.some(function(b){return b.brand==='Google Chrome'}))out.push({brand:'Google Chrome',version:full?m+'.0.0.0':m});
if(!out.some(function(b){return b.brand==='Chrust'}))out.push({brand:'Chrust',version:full?'1.2.0':'1'});
return out};
var br=Object.freeze(mapB(uad.brands,false));
var origHE=uad.getHighEntropyValues?uad.getHighEntropyValues.bind(uad):null;
var proxy={brands:br,mobile:!!uad.mobile,platform:uad.platform||'Windows',
toJSON:function(){return {brands:br,mobile:!!uad.mobile,platform:uad.platform||'Windows'}},
getHighEntropyValues:function(hints){return origHE?origHE(hints).then(function(r){var c=Object.assign({},r);
if(c.brands)c.brands=mapB(c.brands,false);if(c.fullVersionList)c.fullVersionList=mapB(c.fullVersionList,true);
return c}):Promise.resolve({brands:br,mobile:false,platform:'Windows'})}};
Object.defineProperty(Navigator.prototype,'userAgentData',{get:function(){return proxy},configurable:true});
}}catch(e){}
var web=window.chrome&&window.chrome.webview,send=web?web.postMessage.bind(web):function(s){window.ipc.postMessage(s)},text=JSON.stringify,later=setTimeout.bind(window),
ask=Document.prototype.querySelector;
var post=function(o){try{send(text(o))}catch(e){}};
var loc=function(k){post({t:'loc',href:location.href,title:document.title,k:k,top:window===window.top})};
[['pushState','push'],['replaceState','replace']].forEach(function(m){var f=history[m[0]];history[m[0]]=function(){var a=location.href;var r=f.apply(this,arguments);
if(location.href!==a||m[1]==='push')post({t:'loc',href:location.href,title:document.title,k:m[1],top:window===window.top});setTimeout(function(){loc('')},0);return r}});
addEventListener('popstate',function(){loc('pop')});addEventListener('hashchange',function(){loc('pop')});
addEventListener('DOMContentLoaded',function(){loc('dom')});
var seen={};var scan=function(){var c={},i={},n=0;var all=document.querySelectorAll('[class],[id]');
for(var k=0;k<all.length&&n<4000;k++){var e=all[k];if(e.id&&!seen['#'+e.id]){seen['#'+e.id]=1;i[e.id]=1;n++}
var cl=e.classList;if(cl)for(var j=0;j<cl.length;j++){if(!seen['.'+cl[j]]){seen['.'+cl[j]]=1;c[cl[j]]=1;n++}}}
if(n)post({t:'cls',classes:Object.keys(c),ids:Object.keys(i)})};
addEventListener('DOMContentLoaded',scan);addEventListener('load',function(){setTimeout(scan,1200)});
var dirty=false,odd=false,inner=null,wasPw=new WeakSet(),wait=0;
document.addEventListener('input',function(e){var x=e.target;if(!(x instanceof HTMLInputElement||x instanceof HTMLTextAreaElement||x instanceof HTMLSelectElement))odd=true;
if(!dirty){dirty=true;post({t:'dirty',v:true})}},true);
document.addEventListener('focusin',function(e){var f=e.composedPath()[0]||e.target;if(f&&f.type==='password'){wasPw.add(f);post({t:'pw',v:true})}},true);
try{new MutationObserver(function(l){l.forEach(function(m){if(String(m.oldValue).toLowerCase()==='password')wasPw.add(m.target)})})
.observe(document,{subtree:true,attributes:true,attributeFilter:['type'],attributeOldValue:true})}catch(e){}
if(window===window.top)document.addEventListener('scroll',function(e){if(e.target!==document&&e.target.scrollHeight>e.target.clientHeight+200)inner=e.target;
clearTimeout(wait);wait=setTimeout(function(){post({t:'scroll',x:scrollX,y:scrollY})},600)},{capture:true,passive:true});
var path=function(e){var p=[];while(e&&e.nodeType===1&&p.length<14){if(e.id&&document.querySelectorAll('#'+CSS.escape(e.id)).length===1){p.unshift('#'+CSS.escape(e.id));break}
var n=1,s=e;while((s=s.previousElementSibling))n++;p.unshift(e.tagName.toLowerCase()+':nth-child('+n+')');e=e.parentElement}return p.join('>')};
var was=false;var editor=function(){var x=document.activeElement;
try{while(x&&x.tagName==='IFRAME'&&x.contentDocument)x=x.contentDocument.activeElement}catch(e){}
var v=!!x&&(x.isContentEditable||x.tagName==='TEXTAREA'||x.tagName==='IFRAME'||(x.ownerDocument&&x.ownerDocument.designMode==='on'));
if(v!==was){was=v;post({t:'edit',v:v})}};
if(window===window.top){['focusin','focusout'].forEach(function(k){document.addEventListener(k,function(){setTimeout(editor,0)},true)});
addEventListener('blur',function(){setTimeout(editor,30)})}
var secret=/pass|pwd|\bpw\b|\bpin\b|otp|cvv|cvc|csc|card|carta|iban|secret|segret|token|codice|code|ssn|fiscal|one-time|cc-/i;
var code=/pass|pwd|\bpw\b|\bpin\b|otp|cvv|cvc|csc|iban|secret|segret|one-time|cc-|card.?num|numero.?(di.?|della.?)?carta|(security|verif|auth)\w*.?code|codice.?(di.?)?(sicur|verif|acces)/i;
var pay=/stripe|adyen|braintree|paypal|checkout|squareup|saferpay|datatrans|worldpay|worldline|nexi|klarna|payment|pagament|card.?num|cvv|cvc|3ds/i;
var names=function(e){var lab=e.labels&&e.labels[0]?e.labels[0].textContent:'';
return [e.name,e.id,e.getAttribute('autocomplete'),e.placeholder,e.getAttribute('aria-label'),lab].join(' ')};
var shown=function(e){var r=e.getClientRects()[0];return !!r&&r.width>8&&r.height>8};
var luhn=function(s){if(!/^\d{12,19}$/.test(s))return false;for(var i=s.length-1,k=0,t=0;i>=0;i--,k++){var d=+s[i];if(k%2){d*=2;if(d>9)d-=9}t+=d}return t%10===0};
var hidden=function(e){var t=(e.type||'').toLowerCase();if(t==='password'||t==='hidden'||t==='file'||wasPw.has(e))return true;
return secret.test(names(e))||luhn(String(e.value).replace(/[\s-]/g,''))};
document.addEventListener('submit',function(){dirty=false;post({t:'dirty',v:false})},true);
var top=window===window.top;
var cred=function(){if(!top)return;var p=document.querySelector('input[type=password]');if(!p||!p.value)return;
var u=null,ins=document.querySelectorAll('input');
for(var i=0;i<ins.length;i++){if(ins[i]===p)break;var t=(ins[i].type||'text').toLowerCase();
if((t==='text'||t==='email'||t==='tel')&&ins[i].value)u=ins[i]}
post({t:'login',user:u?u.value:'',pass:p.value})};
document.addEventListener('submit',cred,true);
document.addEventListener('click',function(e){var b=e.target&&e.target.closest&&e.target.closest('button,input[type=submit]');
if(b&&b.form&&b.form.querySelector('input[type=password]'))cred()},true);
var pw=function(){var v=!!ask.call(document,'input[type=password]');if(top||v)post({t:'pw',v:v})};
addEventListener('DOMContentLoaded',pw);addEventListener('load',function(){later(pw,1200)});
var live=0,mediaOn=false;
var track=function(st){try{var ts=st.getTracks();live+=ts.length;if(!mediaOn&&live>0){mediaOn=true;post({t:'media',v:true})}
ts.forEach(function(t){var over=false,end=function(){if(over)return;over=true;live--;if(live<=0&&mediaOn){mediaOn=false;live=0;post({t:'media',v:false})}},stop=t.stop;
t.addEventListener('ended',end);t.stop=function(){stop.call(t);end()}})}catch(e){}return st};
if(navigator.mediaDevices){['getUserMedia','getDisplayMedia'].forEach(function(k){var f=navigator.mediaDevices[k];
if(f){navigator.mediaDevices[k]=function(){return f.apply(this,arguments).then(track)}}})}
var picked=function(e){if(e.multiple)return Array.prototype.some.call(e.options,function(o){return o.selected!==o.defaultSelected});
var d=0;for(var i=0;i<e.options.length;i++)if(e.options[i].defaultSelected)d=i;return e.selectedIndex>=0&&e.selectedIndex!==d};
window.__chrustPw=function(e){return wasPw.has(e)};
window.__chrustState=function(){var f=[],lost=odd,sens=false,all=document.querySelectorAll('input,textarea,select');
for(var i=0;i<all.length&&i<2000;i++){var e=all[i],t=(e.type||'').toLowerCase(),box=t==='checkbox'||t==='radio';
if(/^(submit|button|reset|image)$/.test(t))continue;var ac=(e.getAttribute('autocomplete')||'');
if(!box&&t!=='hidden'&&e.tagName!=='SELECT'&&shown(e)&&(t==='password'||/cc-|one-time/.test(ac)||(e.value&&(wasPw.has(e)||code.test(names(e))||luhn(String(e.value).replace(/[\s-]/g,''))))))sens=true;
var changed=box?e.checked!==e.defaultChecked:e.tagName==='SELECT'?picked(e):e.value!==e.defaultValue;
if(!changed||t==='hidden')continue;if(hidden(e)||f.length>=60||String(e.value).length>4000||e.multiple){lost=true;continue}
f.push([path(e),box?'check':'value',box?(e.checked?'1':'0'):e.value])}
var fr=document.querySelectorAll('iframe');for(var j=0;j<fr.length&&j<100;j++)if(shown(fr[j])&&pay.test([fr[j].src,fr[j].name,fr[j].title].join(' ')))sens=true;
var n=inner&&inner.isConnected&&inner.scrollTop>0?[path(inner),inner.scrollTop,inner.scrollLeft]:null;
return {x:scrollX,y:scrollY,dirty:dirty,href:location.href,inner:n,fields:f,lossless:!lost,sensitive:sens}};
var gh=/(^|\.)(google\.[a-z.]+|youtube\.com)$/.test(location.hostname);
if(top&&gh){var acct=function(){var n='',e='',lab='';
var a=document.querySelector('a[aria-label*="Account Google:"],a[aria-label*="Google Account:"],a[aria-label*="Compte Google"],a[aria-label*="Google-Konto"],a[aria-label*="Cuenta de Google"]');
if(a){var l=a.getAttribute('aria-label')||'';lab=l;var m=l.match(/:\s*([^\n(]*?)\s*[\n(]+\s*([^\s()]+@[^\s()]+)\s*\)?/);if(m){n=m[1];e=m[2]}}
if(!e){var d=document.querySelector('[data-email]');if(d)e=d.getAttribute('data-email')||''}
if(!e&&location.hostname==='myaccount.google.com'){var t=document.body?document.body.innerText:'';var mm=t.match(/([^\s@]+@[^\s@]+\.[a-z]{2,})/i);if(mm)e=mm[1];
var h=document.querySelector('h1');if(h&&!n)n=(h.innerText||'').replace(/^(Benvenuto|Welcome)[,\s]*/i,'').trim()}
if(e||lab)post({t:'gacct',name:n,email:e,label:lab})};
addEventListener('load',function(){setTimeout(acct,1500);setTimeout(acct,5000)})}
if(top&&location.hostname==='mail.google.com'){var u=function(x){return x.replace(/&lt;/g,'<').replace(/&gt;/g,'>').replace(/&quot;/g,'"').replace(/&#39;/g,"'").replace(/&amp;/g,'&')};
var feed=function(){fetch('/mail/u/0/feed/atom',{credentials:'include'}).then(function(r){return r.text()}).then(function(x){
var c=(x.match(/<fullcount>(\d+)<\/fullcount>/)||[])[1]||'0';var es=[];var re=/<entry>([\s\S]*?)<\/entry>/g,m;
while((m=re.exec(x))&&es.length<5){var t=(m[1].match(/<title>([\s\S]*?)<\/title>/)||[])[1]||'';var n=(m[1].match(/<author>[\s\S]*?<name>([\s\S]*?)<\/name>/)||[])[1]||'';es.push({f:u(n),s:u(t)})}
post({t:'gmail',unread:parseInt(c,10)||0,items:es})}).catch(function(){})};
addEventListener('load',function(){setTimeout(feed,2500)});setInterval(feed,120000)}
})();"#;

/// Contenuto intero di un flusso COM in memoria.
fn read_stream(stream: &windows::Win32::System::Com::IStream) -> windows::core::Result<Vec<u8>> {
    use windows::Win32::System::Com::{STREAM_SEEK_END, STREAM_SEEK_SET};
    let mut len = 0u64;
    // SAFETY: flusso COM valido; `len` e il buffer sono scrivibili per la lunghezza indicata.
    unsafe {
        stream.Seek(0, STREAM_SEEK_END, Some(&mut len))?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut data = vec![0u8; usize::try_from(len).unwrap_or(0).min(16 * 1024 * 1024)];
        let mut read = 0u32;
        stream
            .Read(data.as_mut_ptr().cast(), data.len() as u32, Some(&mut read))
            .ok()?;
        data.truncate(read as usize);
        Ok(data)
    }
}

/// Cosa comporta la fine di un processo WebView2 per la scheda `tab`. I processi di servizio
/// (GPU, rete, utilita') vengono riavviati da WebView2 e non toccano la pagina.
fn failure_event(
    tab: TabId,
    kind: webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_PROCESS_FAILED_KIND,
) -> Option<EngineEvent> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED as BROWSER,
        COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED as FRAME,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED as RENDERER,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE as HUNG,
    };
    match kind {
        k if k == BROWSER || k == RENDERER => Some(EngineEvent::Crashed { tab, kind: k.0 }),
        k if k == FRAME => Some(EngineEvent::FrameCrashed { tab }),
        k if k == HUNG => Some(EngineEvent::Unresponsive { tab }),
        _ => None,
    }
}

struct Tab {
    view: WebView,
    profile: String,
    blocked: Rc<std::cell::Cell<u32>>,
    visible: bool,
    frozen: bool,
    bounds: Option<PxRect>,
    /// Livello memoria WebView2 attualmente impostato su "basso".
    mem_low: bool,
    /// Da quando la scheda non e' visibile.
    hidden_since: Option<std::time::Instant>,
    /// Working set gia' ridotto dall'ultima volta che era visibile.
    trimmed: bool,
    /// Ritaglio attuale della WebView (bounds, buchi locali) sotto i popup egui.
    clip: (Option<PxRect>, Vec<PxRect>),
    /// Attiva per la pagina ma non mostrata: sotto si vede cio' che disegna egui.
    covered: bool,
    /// Lasciata dall'utente ma ancora attiva fino a qui, per fotografarla.
    /// Ha gia' il gestore dei messaggi dal mondo isolato.
    listening: bool,
    linger: Option<std::time::Instant>,
}

pub struct Engine {
    web_context: WebContext,
    tabs: HashMap<TabId, Tab>,
    events: Queue,
    waker: Waker,
    download_dir: PathBuf,
    state_tx: crossbeam_channel::Sender<(TabId, String)>,
    state_rx: crossbeam_channel::Receiver<(TabId, String)>,
    eval_tx: crossbeam_channel::Sender<(TabId, u64, String)>,
    eval_rx: crossbeam_channel::Receiver<(TabId, u64, String)>,
    filter: Option<std::sync::Arc<dyn RequestFilter>>,
    extra_scripts: Vec<String>,
    ram: RamPolicy,
    /// Argomenti del browser imposti dall'esterno (finestra aggiuntiva: identici alla principale,
    /// altrimenti WebView2 rifiuta un secondo ambiente sullo stesso profilo).
    args_override: Option<String>,
    /// Argomenti con cui e' stato creato l'ambiente WebView2 di questo processo.
    args_used: Option<String>,
    /// Numero di processi renderer ridotti con `EmptyWorkingSet` (diagnostica/selftest).
    trimmed_total: Rc<std::cell::Cell<u32>>,
    /// Ultima notifica web mostrata per scheda (per riportare il clic alla pagina).
    notifications: Rc<RefCell<HashMap<TabId, Notification>>>,
    /// Richieste di permesso notifiche in attesa della risposta dell'utente.
    permission_requests: Rc<RefCell<HashMap<TabId, PendingPermission>>>,
    /// Download di file eseguibili sospesi in attesa della conferma dell'utente (id -> scheda).
    download_requests: Rc<RefCell<HashMap<u64, (TabId, PendingDownload)>>>,
    next_download: Rc<std::cell::Cell<u64>>,
    /// Sospende ogni download finche' l'utente non sceglie dove salvarlo.
    ask_download_path: Rc<std::cell::Cell<bool>>,
    /// Percorsi gia' assegnati a download di questa sessione (anche se ancora in corso).
    reserved_downloads: Rc<RefCell<std::collections::HashSet<PathBuf>>>,
    /// Operazioni di download vive, per percorso finale (per annullarle dall'elenco).
    download_ops: Rc<RefCell<HashMap<PathBuf, DownloadOp>>>,
    /// Tempo speso nel filtro richieste sul thread UI (misura continua, costo trascurabile).
    filter_stats: Rc<std::cell::Cell<FilterStats>>,
    /// Menu immagine in attesa della scelta dell'utente (comandi nativi + deferral WebView2).
    pending_menu: Rc<RefCell<Option<PendingMenu>>>,
    /// Motivo dell'ultimo download interrotto, per URL (letto una volta da `take_download_reason`).
    download_reasons: Rc<RefCell<HashMap<String, &'static str>>>,
    /// Cartella dati WebView2 (marker delle migrazioni per profilo).
    data_dir: PathBuf,
    routes: Rc<Routes>,
    /// Siti a cui la persona ha permesso di aprire finestre anche senza un suo gesto.
    popup_sites: Rc<RefCell<Vec<String>>>,
    /// Azione di Claude in corso: la sua scheda e i siti in cui puo' andare.
    agent_scope: Rc<RefCell<AgentScope>>,
    /// Combinazioni di tasti che spettano al browser anche dentro le pagine.
    reserved_keys: Rc<RefCell<Vec<Reserved>>>,
    /// Schede in cui si sta scrivendo in un editor della pagina.
    editing: Rc<RefCell<std::collections::HashSet<TabId>>>,
    /// "Solo HTTPS".
    https: Rc<HttpsGuard>,
    /// Protezione dal tracciamento di WebView2: 1 base, 2 bilanciata, 3 rigorosa.
    tracking_level: std::cell::Cell<i32>,
    /// Supporto alle estensioni: si decide prima di creare l'ambiente WebView2, che e' uno solo.
    extensions: bool,
    /// One WebContext per data directory is unnecessary: profiles share the environment.
    _marker: (),
}

type Notification = webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Notification;
type PendingPermission = (
    webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2PermissionRequestedEventArgs,
    webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Deferral,
);
type DownloadOp = webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DownloadOperation;

/// Menu immagine aperto da Chrust: WebView2 aspetta la scelta tramite il deferral.
struct PendingMenu {
    args: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2ContextMenuRequestedEventArgs,
    deferral: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Deferral,
    commands: Vec<(String, i32)>,
}

/// Testo per `COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON` (valori stabili dell'SDK WebView2).
pub fn interrupt_reason_text(reason: i32) -> &'static str {
    match reason {
        6 => "bloccato da SmartScreen: file pericoloso",
        8 | 9 => "bloccato dai criteri di sicurezza di Windows",
        2 => "accesso negato alla cartella dei download",
        3 => "spazio su disco insufficiente",
        4 => "nome del file troppo lungo",
        5 => "file troppo grande per il disco",
        12..=16 => "errore di rete",
        17..=25 => "il server ha rifiutato o interrotto il download",
        26 | 27 => "annullato",
        28 => "messo in pausa",
        29 => "processo di download terminato in modo anomalo",
        _ => "errore durante il salvataggio del file",
    }
}

/// Costo del gestore `WebResourceRequested` (eseguito sul thread UI per ogni richiesta).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FilterStats {
    pub requests: u64,
    pub total_us: u64,
    pub max_us: u64,
}

impl FilterStats {
    fn add(self, us: u64) -> Self {
        Self {
            requests: self.requests + 1,
            total_us: self.total_us + us,
            max_us: self.max_us.max(us),
        }
    }

    /// Tempo medio per richiesta in microsecondi.
    pub fn avg_us(&self) -> f64 {
        if self.requests == 0 {
            0.0
        } else {
            self.total_us as f64 / self.requests as f64
        }
    }
}

/// Registra la durata del gestore anche quando esce in anticipo con `?`.
struct TimedFilter<'a>(&'a std::cell::Cell<FilterStats>, std::time::Instant);

impl Drop for TimedFilter<'_> {
    fn drop(&mut self) {
        let us = u64::try_from(self.1.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.0.set(self.0.get().add(us));
    }
}
type PendingDownload = (
    webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DownloadStartingEventArgs,
    webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Deferral,
);

/// Parti di `holes` che cadono dentro `b`, in coordinate locali alla WebView.
fn local_holes(b: PxRect, holes: &[PxRect]) -> Vec<PxRect> {
    let (bx2, by2) = (b.x + b.w as i32, b.y + b.h as i32);
    holes
        .iter()
        .filter_map(|h| {
            let x1 = h.x.max(b.x);
            let y1 = h.y.max(b.y);
            let x2 = (h.x + h.w as i32).min(bx2);
            let y2 = (h.y + h.h as i32).min(by2);
            (x2 > x1 && y2 > y1).then(|| PxRect {
                x: x1 - b.x,
                y: y1 - b.y,
                w: (x2 - x1) as u32,
                h: (y2 - y1) as u32,
            })
        })
        .collect()
}

/// Regione della finestra contenitore di wry: tutta la WebView meno i buchi (nessuna
/// regione se non ci sono buchi). Anche i clic nei buchi arrivano cosi' a egui.
fn set_view_region(view: &WebView, b: PxRect, holes: &[PxRect]) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, DeleteObject, RGN_DIFF, SetWindowRgn,
    };
    use wry::WebViewExtWindows;
    let mut hwnd = HWND::default();
    // SAFETY: il controller e' un oggetto COM valido posseduto dalla WebView.
    if unsafe { view.controller().ParentWindow(&mut hwnd) }.is_err() || hwnd.is_invalid() {
        return false;
    }
    // SAFETY: le regioni GDI create qui sono distrutte (buchi) o cedute al sistema con
    // `SetWindowRgn` (che ne diventa proprietario se riesce; altrimenti la distruggiamo).
    unsafe {
        if holes.is_empty() {
            return SetWindowRgn(hwnd, None, true) != 0;
        }
        let rgn = CreateRectRgn(0, 0, b.w as i32, b.h as i32);
        for h in holes {
            let hole = CreateRectRgn(h.x, h.y, h.x + h.w as i32, h.y + h.h as i32);
            CombineRgn(Some(rgn), Some(rgn), Some(hole), RGN_DIFF);
            let _ = DeleteObject(hole.into());
        }
        if SetWindowRgn(hwnd, Some(rgn), true) == 0 {
            let _ = DeleteObject(rgn.into());
            return false;
        }
        true
    }
}

/// True se il file scaricato e' eseguibile: il download richiede conferma (come Chrome/Edge).
pub use common::files::is_risky_file as is_risky_download;

/// Primo percorso libero `dir\nome`, `dir\nome (1).ext`, ...: non sovrascrive file esistenti
/// ne' percorsi gia' assegnati ad altri download della sessione.
fn unique_download_path(
    dir: &std::path::Path,
    name: &std::ffi::OsStr,
    reserved: &mut std::collections::HashSet<PathBuf>,
) -> PathBuf {
    let first = dir.join(name);
    let free = |p: &PathBuf, r: &std::collections::HashSet<PathBuf>| !p.exists() && !r.contains(p);
    let path = if free(&first, reserved) {
        first
    } else {
        let p = std::path::Path::new(name);
        let stem = p.file_stem().map_or_else(
            || "download".to_string(),
            |s| s.to_string_lossy().into_owned(),
        );
        let ext = p
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        (1..10_000)
            .map(|i| dir.join(format!("{stem} ({i}){ext}")))
            .find(|c| free(c, reserved))
            .unwrap_or(first)
    };
    reserved.insert(path.clone());
    path
}

/// Chiude un download sospeso: `allow = false` lo annulla.
fn finish_download((args, deferral): PendingDownload, allow: bool) {
    // SAFETY: args e deferral sono oggetti COM vivi tenuti dalla mappa fino a qui.
    unsafe {
        let _ = args.SetCancel(!allow);
        let _ = deferral.Complete();
    }
}

/// Chiude una richiesta di permesso; `allow = None` lascia decidere a WebView2 (nega).
fn finish_permission((args, deferral): PendingPermission, allow: Option<bool>) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PERMISSION_STATE_ALLOW, COREWEBVIEW2_PERMISSION_STATE_DENY,
        ICoreWebView2PermissionRequestedEventArgs3,
    };
    use windows::core::Interface;
    // SAFETY: args e deferral sono oggetti COM vivi tenuti dalla mappa fino a qui.
    unsafe {
        // `None` (scheda chiusa, richiesta sostituita): no solo per questa volta. Con lo
        // stato DEFAULT WebView2 negherebbe da solo salvando il no nel profilo.
        let _ = args.SetState(if allow == Some(true) {
            COREWEBVIEW2_PERMISSION_STATE_ALLOW
        } else {
            COREWEBVIEW2_PERMISSION_STATE_DENY
        });
        // come Chrome: la scelta esplicita resta salvata nel profilo per quel sito
        if let Ok(a3) = args.cast::<ICoreWebView2PermissionRequestedEventArgs3>() {
            let _ = a3.SetSavesInProfile(allow.is_some());
        }
        let _ = deferral.Complete();
    }
}

impl Engine {
    /// `waker` is called (from the main thread) whenever an event is queued.
    pub fn new(
        data_dir: PathBuf,
        download_dir: PathBuf,
        waker: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let (state_tx, state_rx) = crossbeam_channel::unbounded();
        let (eval_tx, eval_rx) = crossbeam_channel::unbounded();
        Self {
            web_context: WebContext::new(Some(data_dir.clone())),
            data_dir,
            tabs: HashMap::new(),
            events: Rc::new(RefCell::new(VecDeque::new())),
            waker: std::sync::Arc::new(waker),
            state_tx,
            state_rx,
            eval_tx,
            eval_rx,
            filter: None,
            extra_scripts: Vec::new(),
            ram: RamPolicy::default(),
            args_override: None,
            args_used: None,
            trimmed_total: Rc::new(std::cell::Cell::new(0)),
            notifications: Rc::new(RefCell::new(HashMap::new())),
            permission_requests: Rc::new(RefCell::new(HashMap::new())),
            download_requests: Rc::new(RefCell::new(HashMap::new())),
            next_download: Rc::new(std::cell::Cell::new(1)),
            ask_download_path: Rc::new(std::cell::Cell::new(false)),
            routes: Default::default(),
            popup_sites: Default::default(),
            agent_scope: Default::default(),
            reserved_keys: Default::default(),
            editing: Default::default(),
            https: Rc::new(HttpsGuard::default()),
            tracking_level: std::cell::Cell::new(2),
            reserved_downloads: Rc::new(RefCell::new(std::collections::HashSet::new())),
            download_ops: Rc::new(RefCell::new(HashMap::new())),
            filter_stats: Rc::new(std::cell::Cell::new(FilterStats::default())),
            pending_menu: Rc::new(RefCell::new(None)),
            download_reasons: Rc::new(RefCell::new(HashMap::new())),
            extensions: false,
            _marker: (),
            download_dir,
        }
    }

    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    pub fn has_tab(&self, id: TabId) -> bool {
        self.tabs.contains_key(&id)
    }

    /// Takes all pending events.
    pub fn drain_events(&self) -> Vec<EngineEvent> {
        while let Ok((tab, json)) = self.state_rx.try_recv() {
            self.events
                .borrow_mut()
                .push_back(EngineEvent::State { tab, json });
        }
        while let Ok((tab, tag, json)) = self.eval_rx.try_recv() {
            self.events
                .borrow_mut()
                .push_back(EngineEvent::Eval { tab, tag, json });
        }
        self.events.borrow_mut().drain(..).collect()
    }

    fn push(events: &Queue, waker: &Waker, ev: EngineEvent) {
        events.borrow_mut().push_back(ev);
        waker();
    }

    /// Finche' e' impostato, la scheda puo' andare solo su quei siti: un link, uno script o un
    /// reindirizzamento non portano Claude dove la persona non l'ha consentito.
    pub fn set_agent_scope(&self, scope: AgentScope) {
        *self.agent_scope.borrow_mut() = scope;
    }

    /// Siti che possono aprire finestre senza un gesto (vale anche per i loro sottodomini).
    pub fn set_popup_sites(&self, hosts: &[String]) {
        *self.popup_sites.borrow_mut() = hosts.iter().map(|h| h.to_ascii_lowercase()).collect();
    }

    /// Finestre chieste dalla pagina (`window.open`, `target=_blank`). WebView2 non ha un blocco
    /// dei popup: decide chi lo ospita. Si aprono solo quelle nate da un gesto della persona, o
    /// da un sito a cui lei l'ha permesso; le altre diventano un avviso con il pulsante "Apri".
    fn install_popup_hook(&self, id: TabId, view: &WebView, offline: bool, profile: String) {
        use webview2_com::{NewWindowRequestedEventHandler, take_pwstr};
        use windows::core::{BOOL, PWSTR};
        let (ev, wk) = (self.events.clone(), self.waker.clone());
        let (routes, allowed) = (self.routes.clone(), self.popup_sites.clone());
        let scope = self.agent_scope.clone();
        let handler = NewWindowRequestedEventHandler::create(Box::new(move |sender, args| {
            let Some(args) = args else { return Ok(()) };
            // SAFETY: `args` e `sender` sono oggetti COM vivi per la durata della chiamata; le
            // PWSTR restituite da WebView2 sono liberate da `take_pwstr`.
            let (url, opener, by_user, sized) = unsafe {
                let mut uri = PWSTR::null();
                args.Uri(&mut uri)?;
                let mut user = BOOL(0);
                args.IsUserInitiated(&mut user)?;
                let sized = args.WindowFeatures().is_ok_and(|f| {
                    let (mut size, mut place) = (BOOL(0), BOOL(0));
                    let _ = f.HasSize(&mut size);
                    let _ = f.HasPosition(&mut place);
                    size.as_bool() || place.as_bool()
                });
                let mut from = PWSTR::null();
                let opener = match &sender {
                    Some(s) if s.Source(&mut from).is_ok() => take_pwstr(from),
                    _ => String::new(),
                };
                (take_pwstr(uri), opener, user.as_bool(), sized)
            };
            let wanted = by_user || popup_site_allowed(&allowed.borrow(), &host_of(&opener));
            let wrong_place = routes.elsewhere(&profile, &url);
            // aperta da Claude: mai una finestra fuori da Chrust, che nessuno controllerebbe
            let by_agent = scope.borrow().as_ref().is_some_and(|(tab, _)| *tab == id);
            let decision = popup_decision(offline, wanted, sized && !by_agent, wrong_place);
            // wry ha gia' risposto "gestita": l'ultima parola e' questa
            // SAFETY: come sopra.
            unsafe { args.SetHandled(decision != Popup::Window)? };
            match decision {
                Popup::Offline => Self::push(&ev, &wk, EngineEvent::OfflineLink { url }),
                Popup::Blocked => Self::push(&ev, &wk, EngineEvent::PopupBlocked { tab: id, url }),
                // link "apri in nuova scheda" e window.open semplici: scheda di Chrust
                Popup::Tab => Self::push(&ev, &wk, EngineEvent::NewTab { from: id, url }),
                Popup::Window => tracing::info!("scheda {id}: popup aperto"),
            }
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: interfaccia COM valida della WebView; gestore e token validi.
        if let Err(e) = unsafe { view.webview().add_NewWindowRequested(&handler, &mut token) } {
            tracing::warn!("NewWindowRequested hook failed: {e}");
        }
    }

    /// Un certificato non valido: WebView2 mostra il suo avviso, e se la persona prosegue il
    /// sito resta "https". Chrust se lo ricorda: li' niente lucchetto e niente password.
    fn install_cert_hook(&self, id: TabId, view: &WebView) {
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_14;
        use webview2_com::{ServerCertificateErrorDetectedEventHandler, take_pwstr};
        use windows::core::{Interface, PWSTR};
        let Ok(core14) = view.webview().cast::<ICoreWebView2_14>() else {
            return;
        };
        let (ev, wk) = (self.events.clone(), self.waker.clone());
        let handler =
            ServerCertificateErrorDetectedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut uri = PWSTR::null();
                // SAFETY: `args` e' un oggetto COM vivo durante la chiamata; la PWSTR e' liberata
                // da `take_pwstr`. L'azione resta quella predefinita (avviso di WebView2).
                let url = unsafe {
                    args.RequestUri(&mut uri)?;
                    take_pwstr(uri)
                };
                Self::push(&ev, &wk, EngineEvent::CertError { tab: id, url });
                Ok(())
            }));
        let mut token = 0i64;
        // SAFETY: interfaccia COM valida; gestore e token validi.
        if let Err(e) = unsafe { core14.add_ServerCertificateErrorDetected(&handler, &mut token) } {
            tracing::warn!("ServerCertificateErrorDetected hook failed: {e}");
        }
    }

    /// Creates the WebView of tab `id` (ids are owned by the UI model; hidden until `layout`).
    pub fn create_tab(
        &mut self,
        id: TabId,
        parent: &impl HasWindowHandle,
        url: &str,
        bounds: PxRect,
        opts: &TabOptions,
    ) -> Result<(), EngineError> {
        let (ev, wk) = (self.events.clone(), self.waker.clone());
        let environment = self.tabs.values().next().map(|t| t.view.environment());
        let (ua, _, _) = chrust_identity(wry::webview_version().ok().as_deref());
        let mut builder = WebViewBuilder::new_with_web_context(&mut self.web_context)
            .with_user_agent(&ua)
            .with_devtools(true)
            .with_autoplay(self.ram.autoplay)
            .with_visible(false)
            .with_bounds(bounds.to_wry());
        if opts.offline {
            builder = builder.with_javascript_disabled();
        } else {
            builder = builder.with_initialization_script(INIT_SCRIPT);
        }
        // niente indirizzi nei log: restano su disco, anche per le schede temporanee, e non si
        // cancellano con la cronologia
        tracing::info!(
            "tab {id}: {} extra scripts, profilo {:?}",
            self.extra_scripts.len(),
            opts.profile
        );
        for script in self.extra_scripts.iter().filter(|_| !opts.offline) {
            builder = builder.with_initialization_script(script.clone());
        }
        if !opts.profile.is_empty() {
            builder = builder.with_profile_name(opts.profile.clone());
        }
        if opts.private {
            builder = builder.with_incognito(true);
        }
        if let Some(dark) = opts.dark {
            builder = builder.with_theme(if dark {
                wry::Theme::Dark
            } else {
                wry::Theme::Light
            });
        }
        if let Some(env) = environment {
            // One shared environment = one browser process (§3.10).
            builder = builder.with_environment(env);
        } else {
            // Il primo WebView crea l'ambiente: gli argomenti valgono per tutti i profili.
            let args = self
                .args_override
                .clone()
                .unwrap_or_else(|| browser_args(self.ram));
            self.args_used = Some(args.clone());
            builder = builder
                .with_additional_browser_args(args)
                .with_browser_extensions_enabled(self.extensions);
        }
        // "Solo HTTPS" sull'indirizzo iniziale: la scheda nasce gia' in https (fermare una
        // navigazione mentre WebView2 crea la scheda la lascerebbe appesa)
        let upgraded = self
            .https
            .on
            .get()
            .then(|| https_upgrade(url, self.https.test_port.get()))
            .flatten()
            .filter(|(host, _)| !self.https.allowed.borrow().contains(host));
        let url = match upgraded {
            Some((host, https)) => {
                self.https
                    .upgrading
                    .borrow_mut()
                    .insert(id, (host, url.to_string()));
                https
            }
            None => url.to_string(),
        };
        if !url.is_empty() {
            builder = builder.with_url(&url);
        }
        let (e1, w1) = (ev.clone(), wk.clone());
        builder = builder.with_on_page_load_handler(move |event, url| {
            let loading = matches!(event, PageLoadEvent::Started);
            Self::push(&e1, &w1, EngineEvent::Navigated { tab: id, url });
            Self::push(&e1, &w1, EngineEvent::Loading { tab: id, loading });
        });
        let (e2, w2) = (ev.clone(), wk.clone());
        builder = builder.with_document_title_changed_handler(move |title| {
            Self::push(&e2, &w2, EngineEvent::Title { tab: id, title });
        });
        // le finestre chieste dalla pagina: vedi `install_popup_hook`
        let (e4, w4) = (ev.clone(), wk.clone());
        let budget = RefCell::new(IpcBudget::default());
        builder = builder.with_ipc_handler(move |req| {
            let source = req.uri().to_string();
            let msg = req.into_body();
            // una pagina che scrive a raffica viene ignorata, senza svegliare l'interfaccia
            if msg.len() <= MAX_IPC_BYTES && budget.borrow_mut().allow(Instant::now(), msg.len()) {
                Self::push(
                    &e4,
                    &w4,
                    EngineEvent::Ipc {
                        tab: id,
                        msg,
                        source,
                    },
                );
            }
        });
        let (e5, w5) = (ev.clone(), wk.clone());
        let dl_dir = self.download_dir.clone();
        let reserved = self.reserved_downloads.clone();
        builder = builder.with_download_started_handler(move |url, path| {
            let name = path
                .file_name()
                .map(|n| n.to_os_string())
                .unwrap_or_else(|| "download".into());
            // mai sovrascrivere un file esistente (o un altro download in corso con lo stesso nome)
            *path = unique_download_path(&dl_dir, &name, &mut reserved.borrow_mut());
            Self::push(
                &e5,
                &w5,
                EngineEvent::DownloadStarted {
                    tab: id,
                    url,
                    path: path.clone(),
                },
            );
            true
        });
        let (e7, w7, guard) = (ev.clone(), wk.clone(), self.https.clone());
        let (routes, profile) = (self.routes.clone(), opts.profile.clone());
        let scope = self.agent_scope.clone();
        let own = opts.offline.then(|| url.to_string());
        builder = builder.with_navigation_handler(move |url| {
            if let Some(own) = &own {
                let here = |u: &str| u.split('#').next().unwrap_or(u).to_lowercase();
                if here(&url) == here(own) {
                    return true;
                }
                Self::push(&e7, &w7, EngineEvent::OfflineLink { url });
                return false;
            }
            // scatta anche a ogni salto di un reindirizzamento, prima che la richiesta parta
            if agent_blocks(&scope.borrow(), id, &url) {
                let host = host_of(&url);
                Self::push(&e7, &w7, EngineEvent::AgentBlocked { tab: id, host });
                return false;
            }
            if routes.intercept(id, &profile, &url) {
                Self::push(&e7, &w7, EngineEvent::Reroute { tab: id, url });
                return false;
            }
            if !guard.on.get() {
                return true;
            }
            let Some((host, https)) = https_upgrade(&url, guard.test_port.get()) else {
                return true;
            };
            if guard.allowed.borrow().contains(&host) {
                return true;
            }
            let mut up = guard.upgrading.borrow_mut();
            if up.get(&id).is_some_and(|(h, _)| *h == host) {
                // la versione https rimanda di nuovo a http: il sito non supporta HTTPS
                up.remove(&id);
                Self::push(
                    &e7,
                    &w7,
                    EngineEvent::HttpsUnavailable { tab: id, url, host },
                );
            } else {
                up.insert(id, (host, url));
                Self::push(
                    &e7,
                    &w7,
                    EngineEvent::HttpsUpgrade {
                        tab: id,
                        url: https,
                    },
                );
            }
            false
        });
        let (e6, w6) = (ev, wk);
        builder = builder.with_download_completed_handler(move |url, path, success| {
            Self::push(
                &e6,
                &w6,
                EngineEvent::DownloadFinished { url, path, success },
            );
        });
        let started = std::time::Instant::now();
        tracing::debug!("tab {id}: creo la WebView, {} gia' vive", self.tabs.len());
        let view = {
            let _awake = crate::pulse::Pulse::start();
            builder.build_as_child(parent)?
        };
        tracing::info!(
            "tab {id:?}: WebView pronta in {} ms",
            started.elapsed().as_millis()
        );
        let blocked = Rc::new(std::cell::Cell::new(0u32));
        let only = opts.offline.then(|| url.to_ascii_lowercase());
        self.install_filter_hook(id, &view, blocked.clone(), only);
        self.install_accelerator_hook(id, &view);
        self.install_popup_hook(id, &view, opts.offline, opts.profile.clone());
        self.install_cert_hook(id, &view);
        self.install_com_hooks(id, &view);
        self.install_download_guard(id, &view);
        self.install_audio_hook(id, &view);
        self.install_context_menu_hook(id, &view);
        self.install_https_hook(id, &view);
        self.apply_tracking_level(&view);
        self.reset_auto_denied_notifications(&view, &opts.profile);
        self.tabs.insert(
            id,
            Tab {
                view,
                profile: opts.profile.clone(),
                blocked,
                visible: false,
                frozen: false,
                bounds: Some(bounds),
                mem_low: false,
                hidden_since: None,
                trimmed: false,
                clip: (None, Vec::new()),
                covered: false,
                linger: None,
                listening: false,
            },
        );
        if opts.offline {
            // secondo sbarramento, dentro il motore: per questa pagina la rete non esiste
            self.devtools(id, "Network.enable", "{}", 0)?;
            self.devtools(
                id,
                "Network.emulateNetworkConditions",
                r#"{"offline":true,"latency":0,"downloadThroughput":0,"uploadThroughput":0}"#,
                0,
            )?;
        }
        Ok(())
    }

    /// ProcessFailed and ContainsFullScreenElementChanged events (§3.12, §3.14).
    fn install_com_hooks(&self, id: TabId, view: &WebView) {
        use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED;
        use webview2_com::{
            ContainsFullScreenElementChangedEventHandler, ProcessFailedEventHandler,
        };
        let core = view.webview();

        let (ev, wk) = (self.events.clone(), self.waker.clone());
        let failed = ProcessFailedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED;
            // SAFETY: `args` is a live COM object for the duration of the callback.
            unsafe { args.ProcessFailedKind(&mut kind)? };
            if let Some(event) = failure_event(id, kind) {
                Self::push(&ev, &wk, event);
            }
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: `core` is a valid COM interface owned by the WebView; handler and token are valid.
        if let Err(e) = unsafe { core.add_ProcessFailed(&failed, &mut token) } {
            tracing::warn!("ProcessFailed hook failed: {e}");
        }

        let (ev, wk) = (self.events.clone(), self.waker.clone());
        let core2 = core.clone();
        let fs = ContainsFullScreenElementChangedEventHandler::create(Box::new(move |_, _| {
            let mut on = windows::core::BOOL(0);
            // SAFETY: `core2` is a valid COM interface; `on` is a valid out pointer.
            unsafe { core2.ContainsFullScreenElement(&mut on)? };
            Self::push(
                &ev,
                &wk,
                EngineEvent::FullScreen {
                    tab: id,
                    on: on.as_bool(),
                },
            );
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: as above.
        if let Err(e) = unsafe { core.add_ContainsFullScreenElementChanged(&fs, &mut token) } {
            tracing::warn!("ContainsFullScreenElementChanged hook failed: {e}");
        }
        self.install_notification_hook(id, view);
        self.install_permission_hook(id, view);
    }

    /// Una tantum per profilo: le versioni precedenti non gestivano il permesso notifiche e
    /// WebView2 salvava un "nega" automatico (es. WhatsApp) mai scelto dall'utente. Lo riporta a
    /// "chiedi", cosi' compare la barra Consenti/Blocca.
    fn reset_auto_denied_notifications(&self, view: &WebView, profile: &str) {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
            COREWEBVIEW2_PERMISSION_STATE, COREWEBVIEW2_PERMISSION_STATE_DEFAULT,
            COREWEBVIEW2_PERMISSION_STATE_DENY, ICoreWebView2_13, ICoreWebView2Profile4,
        };
        use webview2_com::{
            GetNonDefaultPermissionSettingsCompletedHandler, SetPermissionStateCompletedHandler,
            take_pwstr,
        };
        use windows::core::{HSTRING, Interface, PWSTR};
        let safe: String = profile
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let marker = self.data_dir.join(format!("notif-reset-{safe}"));
        if marker.exists() {
            return;
        }
        let _ = std::fs::create_dir_all(&self.data_dir);
        let _ = std::fs::write(&marker, b"1");
        let Ok(core13) = view.webview().cast::<ICoreWebView2_13>() else {
            return;
        };
        // SAFETY: valid COM interfaces owned by the WebView.
        let Some(p4) = unsafe { core13.Profile() }
            .ok()
            .and_then(|p| p.cast::<ICoreWebView2Profile4>().ok())
        else {
            return;
        };
        let p4c = p4.clone();
        let handler =
            GetNonDefaultPermissionSettingsCompletedHandler::create(Box::new(move |hr, list| {
                let Some(list) = list.filter(|_| hr.is_ok()) else {
                    return Ok(());
                };
                let mut n = 0u32;
                // SAFETY: live COM collection during the callback; PWSTR freed by take_pwstr.
                unsafe {
                    list.Count(&mut n)?;
                    for i in 0..n {
                        let s = list.GetValueAtIndex(i)?;
                        let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                        let mut state = COREWEBVIEW2_PERMISSION_STATE::default();
                        s.PermissionKind(&mut kind)?;
                        s.PermissionState(&mut state)?;
                        if kind != COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS
                            || state != COREWEBVIEW2_PERMISSION_STATE_DENY
                        {
                            continue;
                        }
                        let mut o = PWSTR::null();
                        s.PermissionOrigin(&mut o)?;
                        let origin = HSTRING::from(take_pwstr(o));
                        let done = SetPermissionStateCompletedHandler::create(Box::new(|_| Ok(())));
                        let _ = p4c.SetPermissionState(
                            kind,
                            &origin,
                            COREWEBVIEW2_PERMISSION_STATE_DEFAULT,
                            &done,
                        );
                    }
                }
                Ok(())
            }));
        // SAFETY: valid interface and handler.
        if let Err(e) = unsafe { p4.GetNonDefaultPermissionSettings(&handler) } {
            tracing::debug!("GetNonDefaultPermissionSettings: {e}");
        }
    }

    /// Notifiche web: invece della UI di WebView2 (visibile solo a finestra aperta) l'app le
    /// mostra come notifiche di Windows. Runtime troppo vecchio: resta il comportamento di default.
    fn install_notification_hook(&self, id: TabId, view: &WebView) {
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_24;
        use webview2_com::{NotificationReceivedEventHandler, take_pwstr};
        use windows::core::{Interface, PWSTR};
        let Ok(core24) = view.webview().cast::<ICoreWebView2_24>() else {
            return;
        };
        let (ev, wk, store) = (
            self.events.clone(),
            self.waker.clone(),
            self.notifications.clone(),
        );
        let handler = NotificationReceivedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            // SAFETY: `args` and the notification are live COM objects during the callback;
            // PWSTR values returned by WebView2 are freed by `take_pwstr`.
            let (origin, title, body, n) = unsafe {
                let (mut o, mut t, mut b) = (PWSTR::null(), PWSTR::null(), PWSTR::null());
                args.SenderOrigin(&mut o)?;
                let n = args.Notification()?;
                n.Title(&mut t)?;
                n.Body(&mut b)?;
                args.SetHandled(true)?;
                let _ = n.ReportShown();
                (take_pwstr(o), take_pwstr(t), take_pwstr(b), n)
            };
            store.borrow_mut().insert(id, n);
            Self::push(
                &ev,
                &wk,
                EngineEvent::WebNotification {
                    tab: id,
                    origin,
                    title,
                    body,
                },
            );
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: valid COM interface owned by the WebView; handler and token are valid.
        if let Err(e) = unsafe { core24.add_NotificationReceived(&handler, &mut token) } {
            tracing::warn!("NotificationReceived hook failed: {e}");
        }
    }

    /// Permesso notifiche: WebView2 senza handler lo nega in silenzio. Qui si rinvia la
    /// risposta (deferral) e l'app chiede all'utente con una barra come Chrome. Gli altri
    /// permessi (camera, microfono...) restano al prompt nativo di WebView2.
    fn install_permission_hook(&self, id: TabId, view: &WebView) {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
        };
        use webview2_com::{PermissionRequestedEventHandler, take_pwstr};
        use windows::core::PWSTR;
        let (ev, wk, pending) = (
            self.events.clone(),
            self.waker.clone(),
            self.permission_requests.clone(),
        );
        let handler = PermissionRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
            // SAFETY: `args` is a live COM object during the callback; the PWSTR is freed by
            // `take_pwstr`; the deferral keeps the request open after the callback returns.
            let (origin, deferral) = unsafe {
                args.PermissionKind(&mut kind)?;
                if kind != COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS {
                    return Ok(());
                }
                let mut uri = PWSTR::null();
                args.Uri(&mut uri)?;
                (take_pwstr(uri), args.GetDeferral()?)
            };
            if let Some(old) = pending.borrow_mut().insert(id, (args, deferral)) {
                finish_permission(old, None);
            }
            Self::push(
                &ev,
                &wk,
                EngineEvent::NotificationPermission { tab: id, origin },
            );
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: valid COM interface owned by the WebView; handler and token are valid.
        if let Err(e) = unsafe { view.webview().add_PermissionRequested(&handler, &mut token) } {
            tracing::warn!("PermissionRequested hook failed: {e}");
        }
    }

    /// Risposta dell'utente alla barra "vuole inviarti notifiche" (salvata nel profilo);
    /// `None` = barra chiusa senza scegliere (negata solo per questa volta).
    pub fn answer_notification_permission(&self, id: TabId, allow: Option<bool>) {
        if let Some(p) = self.permission_requests.borrow_mut().remove(&id) {
            finish_permission(p, allow);
        }
    }

    /// Risposta dell'utente alla barra "file eseguibile": `allow = false` annulla il download.
    /// Restituisce false se la richiesta non esiste piu' (scheda chiusa, gia' risposta).
    pub fn answer_download(&self, id: u64, allow: bool) -> bool {
        let pending = self.download_requests.borrow_mut().remove(&id);
        match pending {
            Some((_, p)) => {
                finish_download(p, allow);
                true
            }
            None => false,
        }
    }

    /// Annulla un download in corso (pulsante "Annulla" dell'elenco). False se non e' piu' vivo.
    pub fn cancel_download(&self, path: &std::path::Path) -> bool {
        use webview2_com::take_pwstr;
        use windows::core::PWSTR;
        let mut ops = self.download_ops.borrow_mut();
        // chiave registrata all'avvio; in alternativa il percorso attuale dell'operazione
        let key = if ops.contains_key(path) {
            Some(path.to_path_buf())
        } else {
            ops.iter()
                .find(|(_, op)| {
                    let mut p = PWSTR::null();
                    // SAFETY: interfaccia COM valida; la PWSTR e' liberata da `take_pwstr`.
                    unsafe { op.ResultFilePath(&mut p) }.is_ok()
                        && std::path::Path::new(&take_pwstr(p)) == path
                })
                .map(|(k, _)| k.clone())
        };
        let op = key.and_then(|k| ops.remove(&k));
        drop(ops);
        // SAFETY: interfaccia COM valida tenuta dalla mappa fino a qui.
        op.is_some_and(|op| unsafe { op.Cancel() }.is_ok())
    }

    /// Attiva/disattiva "Chiedi dove salvare ogni file" (vale per i download successivi).
    pub fn set_ask_download_path(&self, on: bool) {
        self.ask_download_path.set(on);
    }

    /// Risposta alla finestra "Salva con nome": `Some(percorso)` salva li', `None` annulla.
    /// Restituisce false se la richiesta non esiste piu' (scheda chiusa, gia' risposta).
    pub fn answer_download_to(&self, id: u64, path: Option<&std::path::Path>) -> bool {
        use windows::core::{HSTRING, PWSTR};
        let pending = self.download_requests.borrow_mut().remove(&id);
        let Some((_, (args, deferral))) = pending else {
            return false;
        };
        let Some(new) = path else {
            finish_download((args, deferral), false);
            return true;
        };
        // SAFETY: `args` e' l'oggetto COM vivo della richiesta sospesa (deferral non ancora
        // completato): WebView2 permette di cambiare il percorso finche' il deferral e' aperto.
        let old = unsafe {
            let mut p = PWSTR::null();
            args.ResultFilePath(&mut p)
                .ok()
                .map(|_| PathBuf::from(webview2_com::take_pwstr(p)))
        };
        let set = unsafe { args.SetResultFilePath(&HSTRING::from(new.as_os_str())) };
        if let Err(e) = set {
            tracing::warn!("percorso download non impostato: {e}");
            finish_download((args, deferral), false);
            return true;
        }
        if let Some(old) = old {
            let mut ops = self.download_ops.borrow_mut();
            if let Some(op) = ops.remove(&old) {
                ops.insert(new.to_path_buf(), op);
            }
            let mut reserved = self.reserved_downloads.borrow_mut();
            reserved.remove(&old);
            reserved.insert(new.to_path_buf());
        }
        finish_download((args, deferral), true);
        true
    }

    /// Motivo dell'interruzione di un download appena fallito (se WebView2 l'ha riportato).
    pub fn take_download_reason(&self, url: &str) -> Option<&'static str> {
        self.download_reasons.borrow_mut().remove(url)
    }

    /// Statistiche del filtro richieste (AdBlock + Client Hints) da quando e' partito il motore.
    pub fn filter_stats(&self) -> FilterStats {
        self.filter_stats.get()
    }

    /// Dimentica le operazioni di download non piu' in corso (chiamata a ogni fine download).
    pub fn prune_downloads(&self) {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_DOWNLOAD_STATE, COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
        };
        self.download_ops.borrow_mut().retain(|_, op| {
            let mut st = COREWEBVIEW2_DOWNLOAD_STATE::default();
            // SAFETY: interfaccia COM valida tenuta dalla mappa.
            unsafe { op.State(&mut st) }.is_ok() && st == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS
        });
    }

    /// Avanzamento dei download in corso: (percorso, URL, byte ricevuti, byte totali se noti).
    pub fn download_progress(&self) -> Vec<(PathBuf, String, u64, Option<u64>)> {
        use webview2_com::take_pwstr;
        use windows::core::PWSTR;
        self.download_ops
            .borrow()
            .iter()
            .map(|(key, op)| {
                let (mut got, mut total) = (0i64, 0i64);
                let (mut u, mut p) = (PWSTR::null(), PWSTR::null());
                // SAFETY: interfaccia COM valida tenuta dalla mappa; le PWSTR sono liberate da
                // `take_pwstr`.
                let (url, path) = unsafe {
                    let _ = op.BytesReceived(&mut got);
                    let _ = op.TotalBytesToReceive(&mut total);
                    let url = if op.Uri(&mut u).is_ok() {
                        take_pwstr(u)
                    } else {
                        String::new()
                    };
                    let path = if op.ResultFilePath(&mut p).is_ok() {
                        take_pwstr(p)
                    } else {
                        String::new()
                    };
                    (url, path)
                };
                let path = if path.is_empty() {
                    key.clone()
                } else {
                    PathBuf::from(path)
                };
                (
                    path,
                    url,
                    got.max(0) as u64,
                    (total > 0).then_some(total as u64),
                )
            })
            .collect()
    }

    /// Download in attesa di conferma (diagnostica/selftest).
    pub fn pending_downloads(&self) -> usize {
        self.download_requests.borrow().len()
    }

    /// Sospende (deferral) i download di file eseguibili finche' l'utente non conferma.
    /// Registrato dopo il gestore di wry, quindi `ResultFilePath` e' gia' quello definitivo.
    fn install_download_guard(&self, id: TabId, view: &WebView) {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON, COREWEBVIEW2_DOWNLOAD_STATE,
            COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED, ICoreWebView2_4, ICoreWebView2Settings8,
        };
        use webview2_com::{DownloadStartingEventHandler, StateChangedEventHandler, take_pwstr};
        use windows::core::{Interface, PWSTR};
        // SmartScreen esplicito (reputazione di siti e download), indipendente dai default.
        // SAFETY: interfacce COM valide possedute dalla WebView.
        let reputation = unsafe { view.webview().Settings() }
            .and_then(|s| s.cast::<ICoreWebView2Settings8>())
            .and_then(|s| unsafe { s.SetIsReputationCheckingRequired(true) });
        if let Err(e) = reputation {
            tracing::warn!("SmartScreen (IsReputationCheckingRequired) non impostato: {e}");
        }
        let Ok(core4) = view.webview().cast::<ICoreWebView2_4>() else {
            tracing::warn!("ICoreWebView2_4 non disponibile: nessuna conferma download");
            return;
        };
        let (ev, wk) = (self.events.clone(), self.waker.clone());
        let (pending, next) = (self.download_requests.clone(), self.next_download.clone());
        let ops = self.download_ops.clone();
        let reasons = self.download_reasons.clone();
        let ask = self.ask_download_path.clone();
        let handler = DownloadStartingEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            // SAFETY: `args` e' un oggetto COM vivo durante il callback; le PWSTR sono liberate
            // da `take_pwstr`; il deferral tiene aperta la richiesta dopo il callback.
            let (path, url, op) = unsafe {
                let mut p = PWSTR::null();
                args.ResultFilePath(&mut p)?;
                let op = args.DownloadOperation()?;
                let mut u = PWSTR::null();
                op.Uri(&mut u)?;
                (take_pwstr(p), take_pwstr(u), op)
            };
            // motivo dell'interruzione (SmartScreen, rete, disco...) letto da WebView2: wry passa
            // solo "non riuscito". Il gestore di wry e' registrato prima, ma l'app legge il motivo
            // solo dopo la fine del callback, quando entrambi sono gia' stati eseguiti.
            let (reasons_cb, url_cb) = (reasons.clone(), url.clone());
            let on_state = StateChangedEventHandler::create(Box::new(move |op, _| {
                let Some(op) = op else { return Ok(()) };
                let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
                let mut why = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
                // SAFETY: oggetto COM vivo durante il callback.
                unsafe {
                    op.State(&mut state)?;
                    let mut map = reasons_cb.borrow_mut();
                    if state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
                        op.InterruptReason(&mut why)?;
                        if map.len() >= 64 {
                            map.clear(); // mai crescita illimitata
                        }
                        map.insert(url_cb.clone(), interrupt_reason_text(why.0));
                    } else {
                        // ripreso o completato: nessun motivo vecchio resta in memoria
                        map.remove(&url_cb);
                    }
                }
                Ok(())
            }));
            let mut tok = 0i64;
            // SAFETY: interfaccia COM valida; handler e token validi.
            if let Err(e) = unsafe { op.add_StateChanged(&on_state, &mut tok) } {
                tracing::debug!("StateChanged download non registrato: {e}");
            }
            ops.borrow_mut().insert(PathBuf::from(&path), op);
            let name = std::path::Path::new(&path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let risky = is_risky_download(&name);
            if !risky && !ask.get() {
                return Ok(());
            }
            // SAFETY: come sopra.
            let deferral = unsafe { args.GetDeferral()? };
            let did = next.get();
            next.set(did + 1);
            pending.borrow_mut().insert(did, (id, (args, deferral)));
            let path = PathBuf::from(path);
            let event = if risky {
                EngineEvent::DownloadConfirm {
                    tab: id,
                    id: did,
                    url,
                    name,
                    path,
                }
            } else {
                EngineEvent::DownloadSaveAs {
                    tab: id,
                    id: did,
                    url,
                    path,
                }
            };
            Self::push(&ev, &wk, event);
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: interfaccia COM valida posseduta dalla WebView; handler e token validi.
        if let Err(e) = unsafe { core4.add_DownloadStarting(&handler, &mut token) } {
            tracing::warn!("DownloadStarting hook failed: {e}");
        }
    }

    /// L'utente ha cliccato la notifica di Windows: la pagina riceve `notification.onclick`
    /// (es. WhatsApp apre la chat giusta).
    pub fn click_notification(&self, id: TabId) {
        if let Some(n) = self.notifications.borrow_mut().remove(&id) {
            // SAFETY: valid COM interface kept alive by the map until now.
            let _ = unsafe { n.ReportClicked() };
        }
    }

    /// Network request filter (ad blocking + Sec-CH-UA Chrust Client Hints): `WebResourceRequested` on every request.
    fn install_filter_hook(
        &self,
        id: TabId,
        view: &WebView,
        blocked: Rc<std::cell::Cell<u32>>,
        only: Option<String>,
    ) {
        use webview2_com::Microsoft::Web::WebView2::Win32::*;
        use webview2_com::{WebResourceRequestedEventHandler, take_pwstr};
        use windows::Win32::System::Com::IStream;
        use windows::core::{PCWSTR, PWSTR, w};
        let filter = self.filter.clone();
        let (_, ch_ua_s, ch_full_s) = chrust_identity(wry::webview_version().ok().as_deref());
        let ch_ua_w: Vec<u16> = ch_ua_s.encode_utf16().chain(std::iter::once(0)).collect();
        let ch_full_w: Vec<u16> = ch_full_s.encode_utf16().chain(std::iter::once(0)).collect();
        let core = view.webview();
        let env = view.environment();
        let (ev, wk) = (self.events.clone(), self.waker.clone());
        let core_cb = core.clone();
        let stats = self.filter_stats.clone();
        let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
            let _timed = TimedFilter(&stats, std::time::Instant::now());
            let Some(args) = args else { return Ok(()) };
            // SAFETY: all COM objects are live for the duration of the callback; PWSTR values
            // returned by WebView2 are freed by `take_pwstr`.
            unsafe {
                let request = args.Request()?;
                if let Ok(headers) = request.Headers() {
                    let mut has_ch = windows::core::BOOL(0);
                    if headers.Contains(w!("Sec-CH-UA"), &mut has_ch).is_ok() && has_ch.as_bool() {
                        let _ = headers.SetHeader(w!("Sec-CH-UA"), PCWSTR(ch_ua_w.as_ptr()));
                    }
                    let mut has_full = windows::core::BOOL(0);
                    if headers
                        .Contains(w!("Sec-CH-UA-Full-Version-List"), &mut has_full)
                        .is_ok()
                        && has_full.as_bool()
                    {
                        let _ = headers.SetHeader(
                            w!("Sec-CH-UA-Full-Version-List"),
                            PCWSTR(ch_full_w.as_ptr()),
                        );
                    }
                }
                let mut uri = PWSTR::null();
                request.Uri(&mut uri)?;
                let url = take_pwstr(uri);
                // una copia salvata chiede solo il proprio file: ne' rete, ne' altri file del PC
                let same = |own: &String| {
                    let asked = url.to_ascii_lowercase();
                    asked.split('#').next().unwrap_or("") == own
                };
                if only.as_ref().is_some_and(|own| !same(own)) {
                    let resp = env.CreateWebResourceResponse(
                        None::<&IStream>,
                        403,
                        w!("Offline"),
                        w!(""),
                    )?;
                    args.SetResponse(&resp)?;
                    return Ok(());
                }
                let Some(filter) = &filter else {
                    return Ok(());
                };
                let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
                args.ResourceContext(&mut ctx)?;
                let mut src = PWSTR::null();
                core_cb.Source(&mut src)?;
                let source = take_pwstr(src);
                let kind = match ctx {
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => "document",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST
                    | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => "xmlhttprequest",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
                    _ => "other",
                };
                if kind != "document" && filter.should_block(&url, &source, kind) {
                    let resp = env.CreateWebResourceResponse(
                        None::<&IStream>,
                        403,
                        w!("Blocked"),
                        w!(""),
                    )?;
                    args.SetResponse(&resp)?;
                    blocked.set(blocked.get() + 1);
                    tracing::debug!("blocked {kind} {url}");
                    Self::push(
                        &ev,
                        &wk,
                        EngineEvent::Blocked {
                            tab: id,
                            count: blocked.get(),
                        },
                    );
                }
            }
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: valid COM interface, handler and token; the filter pattern is a static string.
        let r = unsafe {
            core.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
                .and_then(|()| core.add_WebResourceRequested(&handler, &mut token))
        };
        if let Err(e) = r {
            tracing::warn!("WebResourceRequested hook failed: {e}");
        }
    }

    /// "Solo HTTPS": se la versione https di un sito non si carica, chiede se aprirlo in http.
    fn install_https_hook(&self, id: TabId, view: &WebView) {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_WEB_ERROR_STATUS, COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED,
        };
        use webview2_com::NavigationCompletedEventHandler;
        let (ev, wk, guard) = (self.events.clone(), self.waker.clone(), self.https.clone());
        let h = NavigationCompletedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut ok = windows::core::BOOL(0);
            let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
            // SAFETY: argomenti COM vivi durante il callback; puntatori di uscita validi.
            unsafe {
                args.IsSuccess(&mut ok)?;
                args.WebErrorStatus(&mut status)?;
            }
            // la navigazione http fermata da "Solo HTTPS" finisce come "annullata": si ignora
            if !ok.as_bool() && status == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
                return Ok(());
            }
            let pending = guard.upgrading.borrow_mut().remove(&id);
            if let Some((host, url)) = pending.filter(|_| !ok.as_bool()) {
                tracing::info!("scheda {id}: https non disponibile (errore {})", status.0);
                Self::push(
                    &ev,
                    &wk,
                    EngineEvent::HttpsUnavailable { tab: id, url, host },
                );
            }
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: interfaccia, gestore e token validi.
        if let Err(e) = unsafe { view.webview().add_NavigationCompleted(&h, &mut token) } {
            tracing::warn!("hook https non registrato: {e}");
        }
    }

    /// Imposta sul profilo della scheda il livello di protezione dal tracciamento.
    fn apply_tracking_level(&self, view: &WebView) {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_TRACKING_PREVENTION_LEVEL, ICoreWebView2_13, ICoreWebView2Profile3,
        };
        use windows::core::Interface;
        let level = COREWEBVIEW2_TRACKING_PREVENTION_LEVEL(self.tracking_level.get());
        let Ok(core13) = view.webview().cast::<ICoreWebView2_13>() else {
            return;
        };
        // SAFETY: interfacce COM valide possedute dalla WebView.
        let res = unsafe { core13.Profile() }
            .and_then(|p| p.cast::<ICoreWebView2Profile3>())
            .and_then(|p| unsafe { p.SetPreferredTrackingPreventionLevel(level) });
        if let Err(e) = res {
            tracing::warn!("protezione dal tracciamento non impostata: {e}");
        }
    }

    /// Livello effettivo di protezione dal tracciamento letto da WebView2 (selftest).
    pub fn tracking_level_in_use(&self, id: TabId) -> Option<i32> {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_TRACKING_PREVENTION_LEVEL, ICoreWebView2_13, ICoreWebView2Profile3,
        };
        use windows::core::Interface;
        let tab = self.tabs.get(&id)?;
        let core13 = tab.view.webview().cast::<ICoreWebView2_13>().ok()?;
        let mut level = COREWEBVIEW2_TRACKING_PREVENTION_LEVEL::default();
        // SAFETY: interfacce COM valide; puntatore di uscita valido.
        unsafe {
            let p3 = core13
                .Profile()
                .ok()?
                .cast::<ICoreWebView2Profile3>()
                .ok()?;
            p3.PreferredTrackingPreventionLevel(&mut level).ok()?;
        }
        Some(level.0)
    }

    /// 1 base, 2 bilanciata, 3 rigorosa: vale subito per tutte le schede aperte.
    pub fn set_tracking_level(&self, level: i32) {
        self.tracking_level.set(level.clamp(1, 3));
        for t in self.tabs.values() {
            self.apply_tracking_level(&t.view);
        }
    }

    pub fn set_https_only(&self, on: bool) {
        self.https.on.set(on);
        if !on {
            self.https.upgrading.borrow_mut().clear();
        }
    }

    /// Selftest: questa porta chiusa di 127.0.0.1 si comporta come un sito senza HTTPS.
    pub fn set_https_test_port(&self, port: u16) {
        self.https.test_port.set(port);
    }

    /// Sito gia' consentito in http (selftest).
    pub fn http_allowed(&self, host: &str) -> bool {
        self.https
            .allowed
            .borrow()
            .contains(&host.to_ascii_lowercase())
    }

    /// L'utente ha scelto di aprire il sito in http (vale fino alla chiusura del browser).
    pub fn allow_http(&self, host: &str) {
        self.https
            .allowed
            .borrow_mut()
            .insert(host.to_ascii_lowercase());
    }

    /// Audio-playing events (`ICoreWebView2_8`), used to protect tabs from suspension.
    /// Clic destro sulle immagini: menu di Chrust al posto di quello di WebView2; gli altri
    /// elementi della pagina mantengono il menu predefinito.
    fn install_context_menu_hook(&self, id: TabId, view: &WebView) {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND, COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE,
            ICoreWebView2_11,
        };
        use webview2_com::{ContextMenuRequestedEventHandler, take_pwstr};
        use windows::core::{Interface, PWSTR};
        let Ok(core11) = view.webview().cast::<ICoreWebView2_11>() else {
            return;
        };
        let (ev, wk) = (self.events.clone(), self.waker.clone());
        let pending = self.pending_menu.clone();
        let h = ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            // SAFETY: COM objects valid for the duration of the callback; PWSTR values are
            // freed by `take_pwstr`; the deferral is completed later on this same thread.
            let (src, commands, deferral, at) = unsafe {
                let target = args.ContextMenuTarget()?;
                let mut kind = COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND::default();
                target.Kind(&mut kind)?;
                tracing::debug!("tab {id:?}: menu contestuale richiesto (tipo {})", kind.0);
                if kind != COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE {
                    return Ok(());
                }
                // `HasSourceUri` puo' dire false anche per una <img> con src: si legge l'indirizzo
                let mut s = PWSTR::null();
                let src = if target.SourceUri(&mut s).is_ok() {
                    take_pwstr(s)
                } else {
                    String::new()
                };
                if src.is_empty() {
                    tracing::debug!("tab {id:?}: immagine senza indirizzo");
                    return Ok(());
                }
                let items = args.MenuItems()?;
                let mut n = 0u32;
                items.Count(&mut n)?;
                let mut commands = Vec::new();
                for i in 0..n {
                    let item = items.GetValueAtIndex(i)?;
                    let mut name = PWSTR::null();
                    item.Name(&mut name)?;
                    let mut cid = 0i32;
                    item.CommandId(&mut cid)?;
                    commands.push((take_pwstr(name), cid));
                }
                let mut pt = windows::Win32::Foundation::POINT::default();
                let _ = args.Location(&mut pt);
                let deferral = args.GetDeferral()?;
                args.SetHandled(true)?;
                (src, commands, deferral, (pt.x, pt.y))
            };
            tracing::debug!(
                "tab {id:?}: menu immagine con {} comandi nativi",
                commands.len()
            );
            let names = commands.iter().map(|(n, _)| n.clone()).collect();
            let old = pending.borrow_mut().replace(PendingMenu {
                args: args.clone(),
                deferral,
                commands,
            });
            if let Some(old) = old {
                // SAFETY: deferral valido, completato una sola volta.
                let _ = unsafe { old.deferral.Complete() };
            }
            Self::push(
                &ev,
                &wk,
                EngineEvent::ImageMenu {
                    tab: id,
                    src,
                    commands: names,
                    at,
                },
            );
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: valid interface, handler and token.
        match unsafe { core11.add_ContextMenuRequested(&h, &mut token) } {
            Ok(()) => tracing::debug!("tab {id:?}: menu immagine di Chrust attivo"),
            Err(e) => tracing::warn!("context menu hook failed: {e}"),
        }
    }

    /// Esegue un comando nativo del menu immagine in attesa (`copyImage`, `saveImageAs`).
    /// Restituisce false se non c'e' un menu in attesa o il comando non e' disponibile.
    pub fn context_command(&mut self, name: &str) -> bool {
        let Some(p) = self.pending_menu.borrow_mut().take() else {
            return false;
        };
        let id = p.commands.iter().find(|(n, _)| n == name).map(|(_, c)| *c);
        // SAFETY: args e deferral validi finche' il deferral non viene completato (qui).
        unsafe {
            if let Some(id) = id {
                let r = p.args.SetSelectedCommandId(id);
                tracing::debug!("comando {name} ({id}) del menu immagine: {r:?}");
            }
            let r = p.deferral.Complete();
            tracing::debug!("menu immagine completato: {r:?}");
        }
        id.is_some()
    }

    /// Chiude il menu immagine in attesa senza eseguire nulla.
    pub fn dismiss_context_menu(&mut self) {
        if let Some(p) = self.pending_menu.borrow_mut().take() {
            // SAFETY: deferral valido, completato una sola volta.
            let _ = unsafe { p.deferral.Complete() };
        }
    }

    pub fn has_context_menu(&self) -> bool {
        self.pending_menu.borrow().is_some()
    }

    fn install_audio_hook(&self, id: TabId, view: &WebView) {
        use webview2_com::IsDocumentPlayingAudioChangedEventHandler;
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_8;
        use windows::core::Interface;
        let Ok(core8) = view.webview().cast::<ICoreWebView2_8>() else {
            return;
        };
        let (ev, wk) = (self.events.clone(), self.waker.clone());
        let c8 = core8.clone();
        let h = IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |_, _| {
            let mut on = windows::core::BOOL(0);
            // SAFETY: `c8` is a valid COM interface; `on` is a valid out pointer.
            unsafe { c8.IsDocumentPlayingAudio(&mut on)? };
            Self::push(
                &ev,
                &wk,
                EngineEvent::Audio {
                    tab: id,
                    playing: on.as_bool(),
                },
            );
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: valid interface, handler and token.
        if let Err(e) = unsafe { core8.add_IsDocumentPlayingAudioChanged(&h, &mut token) } {
            tracing::warn!("audio hook failed: {e}");
        }
    }

    /// Forwards browser shortcuts typed inside the page to the UI (§3.5).
    fn install_accelerator_hook(&self, id: TabId, view: &WebView) {
        use webview2_com::AcceleratorKeyPressedEventHandler;
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_PHYSICAL_KEY_STATUS,
        };
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            GetKeyState, VK_CONTROL, VK_MENU, VK_RMENU, VK_SHIFT,
        };
        let (list, editing) = (self.reserved_keys.clone(), self.editing.clone());
        let (ev, wk) = (self.events.clone(), self.waker.clone());
        let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN;
            let mut vk = 0u32;
            // SAFETY: `args` is a live COM object handed to us by WebView2 for this callback;
            // the out pointers refer to valid stack locals.
            unsafe {
                args.KeyEventKind(&mut kind)?;
                args.VirtualKey(&mut vk)?;
            }
            // SAFETY: GetKeyState has no preconditions.
            let down = |k: u16| unsafe { GetKeyState(k as i32) } < 0;
            let key = KeyPress {
                vk,
                mods: Mods {
                    ctrl: down(VK_CONTROL.0),
                    shift: down(VK_SHIFT.0),
                    alt: down(VK_MENU.0),
                },
            };
            if (kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                || kind
                    == webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN)
                && let Some(hit) = reserved(
                    &list.borrow(),
                    key,
                    editing.borrow().contains(&id),
                    down(VK_RMENU.0),
                    |vk| down(vk as u16),
                )
            {
                let chord = hit.with.is_some();
                let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
                // SAFETY: same live `args` object as above; `status` is a valid out pointer.
                unsafe {
                    args.SetHandled(true)?;
                    args.PhysicalKeyStatus(&mut status)?;
                }
                // tenere giu' i due tasti non ripete il comando
                if !(chord && status.WasKeyDown.as_bool()) {
                    Self::push(
                        &ev,
                        &wk,
                        EngineEvent::Key {
                            tab: id,
                            key,
                            chord,
                        },
                    );
                }
            }
            Ok(())
        }));
        let controller = view.controller();
        let mut token = 0i64;
        // SAFETY: `controller` is a valid COM interface owned by the WebView; `handler`
        // is a valid event handler and `token` a valid out pointer.
        let r = unsafe { controller.add_AcceleratorKeyPressed(&handler, &mut token) };
        if let Err(e) = r {
            tracing::warn!("AcceleratorKeyPressed hook failed: {e}");
        }
    }

    /// Shows the given tabs at the given rectangles and hides all the others.
    /// Bounds are only pushed to WebView2 when they changed (§3.3).
    pub fn layout(&mut self, placements: &[(TabId, PxRect)]) {
        for (id, tab) in self.tabs.iter_mut() {
            let want = placements.iter().find(|(t, _)| t == id).map(|(_, r)| *r);
            match want {
                Some(r) => {
                    if tab.bounds != Some(r) && tab.view.set_bounds(r.to_wry()).is_ok() {
                        tab.bounds = Some(r);
                    }
                    if tab.frozen {
                        thaw_view(&tab.view);
                        tab.frozen = false;
                        tab.mem_low = false;
                    }
                    if !tab.visible && tab.view.set_visible(true).is_ok() {
                        tab.visible = true;
                    }
                    if tab.linger.take().is_some() {
                        tab.covered = false;
                    }
                    tab.hidden_since = None;
                    tab.trimmed = false;
                    // In primo piano: livello normale (basso solo con Ultra-Risparmio).
                    if tab.mem_low != self.ram.ultra && set_memory_target(&tab.view, self.ram.ultra)
                    {
                        tab.mem_low = self.ram.ultra;
                    }
                }
                None => {
                    if tab.linger.is_some_and(|t| std::time::Instant::now() < t) {
                        continue;
                    }
                    if tab.linger.take().is_some() {
                        tab.covered = false;
                    }
                    if tab.visible && tab.view.set_visible(false).is_ok() {
                        tab.visible = false;
                    }
                    tab.hidden_since.get_or_insert_with(std::time::Instant::now);
                }
            }
        }
    }

    /// Hides every WebView (used while a modal egui panel covers the page, §3.4 fallback).
    pub fn hide_all(&mut self) {
        self.layout(&[]);
    }

    /// Ritaglia le WebView visibili sotto i rettangoli `holes` (popup, menu, avvisi egui, in
    /// pixel della finestra): la pagina resta visibile intorno e i popup si vedono sopra.
    /// Chiama Win32 solo quando il ritaglio cambia.
    pub fn clip_views(&mut self, holes: &[PxRect]) {
        for tab in self.tabs.values_mut() {
            let Some(b) = tab.bounds.filter(|_| tab.visible) else {
                continue;
            };
            let local = if tab.covered {
                local_holes(b, &[b])
            } else {
                local_holes(b, holes)
            };
            let want = (Some(b), local);
            if tab.clip == want {
                continue;
            }
            if set_view_region(&tab.view, b, &want.1) {
                tab.clip = want;
            }
        }
    }

    pub fn set_routes(&self, list: Vec<(String, String)>) {
        *self.routes.list.borrow_mut() = list;
    }

    /// La prossima navigazione di `id` verso `url` e' gia' stata valutata.
    pub fn allow_navigation(&self, id: TabId, url: &str) {
        self.routes
            .allowed
            .borrow_mut()
            .insert((id, url.to_string()));
    }

    pub fn set_reserved_keys(&self, list: Vec<Reserved>) {
        *self.reserved_keys.borrow_mut() = list;
    }

    /// La pagina segnala che il cursore e' (o non e' piu') in un editor di testo.
    pub fn set_editing(&self, id: TabId, on: bool) {
        if on {
            self.editing.borrow_mut().insert(id);
        } else {
            self.editing.borrow_mut().remove(&id);
        }
    }

    pub fn visible_tabs(&self) -> Vec<TabId> {
        self.tabs
            .iter()
            .filter(|(_, t)| t.visible && t.linger.is_none())
            .map(|(id, _)| *id)
            .collect()
    }

    /// Nasconde la pagina senza fermarla (`true`) o la mostra: al suo posto si vede egui.
    pub fn set_covered(&mut self, id: TabId, on: bool) {
        let Some(tab) = self.tabs.get_mut(&id) else {
            return;
        };
        tab.covered = on;
        // subito, prima che la WebView diventi visibile: nessun lampo bianco
        if on && let Some(b) = tab.bounds {
            let want = (Some(b), local_holes(b, &[b]));
            if tab.clip != want && set_view_region(&tab.view, b, &want.1) {
                tab.clip = want;
            }
        }
    }

    /// Tiene viva (ma coperta) per `time` una scheda che si sta lasciando.
    pub fn linger(&mut self, id: TabId, time: std::time::Duration) {
        if let Some(t) = self.tabs.get_mut(&id) {
            t.linger = Some(std::time::Instant::now() + time);
        }
        self.set_covered(id, true);
    }

    pub fn end_linger(&mut self, id: TabId) {
        if let Some(t) = self.tabs.get_mut(&id).filter(|t| t.linger.is_some()) {
            t.linger = Some(std::time::Instant::now());
        }
    }

    /// Fotografa la pagina; il risultato arriva come `EngineEvent::Preview`.
    pub fn capture_preview(&self, id: TabId) -> Result<(), EngineError> {
        use webview2_com::CapturePreviewCompletedHandler;
        use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG;
        let core = self.tab(id)?.view.webview();
        // SAFETY: crea un flusso in memoria vuoto, senza parametri di ingresso.
        let stream = unsafe { windows::Win32::UI::Shell::SHCreateMemStream(None) }
            .ok_or_else(|| EngineError::Capture("flusso in memoria non creato".into()))?;
        let (ev, wk, image) = (self.events.clone(), self.waker.clone(), stream.clone());
        let done = CapturePreviewCompletedHandler::create(Box::new(move |hr| {
            let jpeg = match hr {
                Ok(()) => read_stream(&image).unwrap_or_default(),
                Err(_) => Vec::new(),
            };
            Self::push(&ev, &wk, EngineEvent::Preview { tab: id, jpeg });
            Ok(())
        }));
        // SAFETY: interfaccia valida posseduta dalla WebView; flusso e gestore restano vivi
        // finche' WebView2 li usa (conteggio dei riferimenti COM).
        unsafe {
            core.CapturePreview(
                COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG,
                &stream,
                &done,
            )
        }
        .map_err(|e| EngineError::Capture(e.to_string()))
    }

    fn tab(&self, id: TabId) -> Result<&Tab, EngineError> {
        self.tabs.get(&id).ok_or(EngineError::NoSuchTab(id))
    }

    pub fn load_url(&self, id: TabId, url: &str) -> Result<(), EngineError> {
        Ok(self.tab(id)?.view.load_url(url)?)
    }
    pub fn reload(&self, id: TabId) -> Result<(), EngineError> {
        Ok(self.tab(id)?.view.reload()?)
    }
    pub fn eval(&self, id: TabId, js: &str) -> Result<(), EngineError> {
        self.eval_page(id, js, |_| {})
    }
    pub fn can_go_back(&self, id: TabId) -> bool {
        let Ok(t) = self.tab(id) else {
            return false;
        };
        let mut can = Default::default();
        // SAFETY: `webview()` is a valid ICoreWebView2 owned by `t.view`.
        let _ = unsafe { t.view.webview().CanGoBack(&mut can) };
        can.as_bool()
    }
    pub fn can_go_forward(&self, id: TabId) -> bool {
        let Ok(t) = self.tab(id) else {
            return false;
        };
        let mut can = Default::default();
        // SAFETY: `webview()` is a valid ICoreWebView2 owned by `t.view`.
        let _ = unsafe { t.view.webview().CanGoForward(&mut can) };
        can.as_bool()
    }
    pub fn go_back(&self, id: TabId) -> Result<(), EngineError> {
        let t = self.tab(id)?;
        // SAFETY: `webview()` is a valid ICoreWebView2 owned by `t.view`.
        unsafe { t.view.webview().GoBack() }.map_err(|e| EngineError::Com(e.to_string()))
    }
    pub fn go_forward(&self, id: TabId) -> Result<(), EngineError> {
        let t = self.tab(id)?;
        // SAFETY: `webview()` is a valid ICoreWebView2 owned by `t.view`.
        unsafe { t.view.webview().GoForward() }.map_err(|e| EngineError::Com(e.to_string()))
    }
    pub fn stop(&self, id: TabId) -> Result<(), EngineError> {
        let t = self.tab(id)?;
        // SAFETY: `webview()` is a valid ICoreWebView2 owned by `t.view`.
        unsafe { t.view.webview().Stop() }.map_err(|e| EngineError::Com(e.to_string()))
    }
    pub fn zoom(&self, id: TabId, factor: f64) -> Result<(), EngineError> {
        Ok(self.tab(id)?.view.zoom(factor)?)
    }
    /// Selftest: clic destro simulato nella pagina (punto in pixel CSS) via DevTools Protocol.
    pub fn debug_right_click(&self, id: TabId, x: i32, y: i32) -> Result<(), EngineError> {
        use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
        use windows::core::HSTRING;
        let core = self.tab(id)?.view.webview();
        for kind in ["mousePressed", "mouseReleased"] {
            let params = HSTRING::from(format!(
                r#"{{"type":"{kind}","x":{x},"y":{y},"button":"right","buttons":2,"clickCount":1}}"#
            ));
            let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
            // SAFETY: valid ICoreWebView2, HSTRING parameters live for the call, handler owned.
            unsafe {
                core.CallDevToolsProtocolMethod(
                    &HSTRING::from("Input.dispatchMouseEvent"),
                    &params,
                    &done,
                )
            }
            .map_err(|e| EngineError::Com(e.to_string()))?;
        }
        Ok(())
    }

    /// Selftest: preme davvero una combinazione, ma solo se la finestra in primo piano e' di
    /// questo processo (mai tasti ad altri programmi). Restituisce false se non lo e'.
    pub fn debug_key(&self, id: TabId, ctrl: bool, shift: bool, alt: bool, vk: u16) -> bool {
        self.debug_keys(id, ctrl, shift, alt, &[vk])
    }

    /// Come `debug_key`, con piu' tasti giu' insieme.
    pub fn debug_keys(&self, id: TabId, ctrl: bool, shift: bool, alt: bool, vks: &[u16]) -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
            SendInput, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GA_ROOT, GetAncestor, GetForegroundWindow, GetWindowThreadProcessId,
            SetForegroundWindow,
        };
        let Ok(tab) = self.tab(id) else { return false };
        let mut hwnd = windows::Win32::Foundation::HWND::default();
        // SAFETY: controller valido; le funzioni di finestra accettano qualunque HWND.
        let ours = unsafe {
            if tab.view.controller().ParentWindow(&mut hwnd).is_err() {
                return false;
            }
            let _ = SetForegroundWindow(GetAncestor(hwnd, GA_ROOT));
            let mut pid = 0u32;
            GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
            pid == std::process::id()
        };
        if !ours || self.focus(id).is_err() {
            return false;
        }
        let mut keys: Vec<u16> = Vec::new();
        for (on, k) in [(ctrl, VK_CONTROL), (shift, VK_SHIFT), (alt, VK_MENU)] {
            if on {
                keys.push(k.0);
            }
        }
        keys.extend(vks);
        let event = |k: u16, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(k),
                    dwFlags: if up {
                        KEYEVENTF_KEYUP
                    } else {
                        KEYBD_EVENT_FLAGS(0)
                    },
                    ..Default::default()
                },
            },
        };
        let mut list: Vec<INPUT> = keys.iter().map(|k| event(*k, false)).collect();
        list.extend(keys.iter().rev().map(|k| event(*k, true)));
        // SAFETY: elenco di INPUT ben formati, con la dimensione corretta della struttura.
        let sent = unsafe { SendInput(&list, size_of::<INPUT>() as i32) };
        sent as usize == list.len()
    }

    /// Selftest: termina il renderer che ospita soltanto riquadri di `host`, come un crash.
    pub fn debug_kill_renderer(&self, id: TabId, host: &str) -> Result<(), EngineError> {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
        let host = host.to_string();
        visit_processes(
            &self.tab(id)?.view.environment(),
            move |renderer, pid, hosts| {
                if renderer && !hosts.is_empty() && hosts.iter().all(|h| *h == host) {
                    // SAFETY: handle aperto con il solo diritto di terminare e chiuso subito dopo.
                    unsafe {
                        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                            let _ = TerminateProcess(h, 1);
                            let _ = CloseHandle(h);
                        }
                    }
                }
            },
        );
        Ok(())
    }

    pub fn open_devtools(&self, id: TabId) -> Result<(), EngineError> {
        self.tab(id)?.view.open_devtools();
        Ok(())
    }
    pub fn print(&self, id: TabId) -> Result<(), EngineError> {
        Ok(self.tab(id)?.view.print()?)
    }
    pub fn focus(&self, id: TabId) -> Result<(), EngineError> {
        Ok(self.tab(id)?.view.focus()?)
    }
    pub fn focus_parent(&self, id: TabId) -> Result<(), EngineError> {
        Ok(self.tab(id)?.view.focus_parent()?)
    }
    pub fn url(&self, id: TabId) -> Result<String, EngineError> {
        Ok(self.tab(id)?.view.url()?)
    }
    pub fn cookies(&self, id: TabId) -> Result<Vec<(String, String)>, EngineError> {
        let _awake = crate::pulse::Pulse::start();
        Ok(self
            .tab(id)?
            .view
            .cookies()?
            .into_iter()
            .map(|c| (c.name().to_string(), c.value().to_string()))
            .collect())
    }
    pub fn current_bounds(&self, id: TabId) -> Option<PxRect> {
        self.tabs.get(&id).and_then(|t| t.bounds)
    }
    /// Bounds as reported by WebView2 itself (not the cached value), for verification.
    pub fn actual_bounds(&self, id: TabId) -> Option<PxRect> {
        let b = self.tabs.get(&id)?.view.bounds().ok()?;
        let p = b.position.to_physical::<i32>(1.0);
        let s = b.size.to_physical::<u32>(1.0);
        Some(PxRect {
            x: p.x,
            y: p.y,
            w: s.width,
            h: s.height,
        })
    }
    pub fn is_visible(&self, id: TabId) -> bool {
        self.tabs.get(&id).is_some_and(|t| t.visible)
    }

    /// Installs the request filter used by tabs created from now on.
    /// Cartella dei download per le schede create da ora in poi.
    /// Cartella in cui finiscono i download (salvo "Salva con nome").
    pub fn download_dir(&self) -> &std::path::Path {
        &self.download_dir
    }

    pub fn set_download_dir(&mut self, dir: PathBuf) {
        self.download_dir = dir;
    }

    /// Cancella cache e cookie del profilo (serve una WebView di quel profilo: mai di un altro).
    pub fn clear_browsing_data(&self, profile: &str) -> Result<(), EngineError> {
        let tab = self
            .tabs
            .values()
            .find(|t| t.profile == profile)
            .ok_or(EngineError::NoSuchTab(0))?;
        Ok(tab.view.clear_all_browsing_data()?)
    }

    pub fn set_filter(&mut self, f: std::sync::Arc<dyn RequestFilter>) {
        self.filter = Some(f);
    }

    /// Userscripts / custom CSS registered as "document created" scripts of new tabs.
    pub fn set_extra_scripts(&mut self, scripts: Vec<String>) {
        self.extra_scripts = scripts;
    }

    pub fn blocked_count(&self, id: TabId) -> u32 {
        self.tabs.get(&id).map_or(0, |t| t.blocked.get())
    }

    pub fn reset_blocked(&self, id: TabId) {
        if let Some(t) = self.tabs.get(&id) {
            t.blocked.set(0);
        }
    }

    /// Switches the preferred color scheme of a live tab (`None` = follow the OS).
    pub fn set_dark(&self, id: TabId, dark: Option<bool>) -> Result<(), EngineError> {
        let theme = match dark {
            Some(true) => wry::Theme::Dark,
            Some(false) => wry::Theme::Light,
            None => wry::Theme::Auto,
        };
        Ok(self.tab(id)?.view.set_theme(theme)?)
    }

    /// Evaluates `js` and delivers the JSON result as `EngineEvent::Eval { tag }`.
    pub fn eval_cb(&self, id: TabId, js: &str, tag: u64) -> Result<(), EngineError> {
        let tx = self.eval_tx.clone();
        let wk = self.waker.clone();
        self.eval_page(id, js, move |json| {
            let _ = tx.send((id, tag, json));
            wk();
        })
    }

    /// Soft suspend (§3.9): the tab must be hidden; TrySuspend then low memory target.
    pub fn freeze(&mut self, id: TabId) -> Result<(), EngineError> {
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
        use webview2_com::TrySuspendCompletedHandler;
        use windows::core::Interface;
        let tab = self.tabs.get_mut(&id).ok_or(EngineError::NoSuchTab(id))?;
        if tab.visible {
            return Err(EngineError::Capture("cannot suspend a visible tab".into()));
        }
        if tab.frozen {
            return Ok(());
        }
        let core3 = tab
            .view
            .webview()
            .cast::<ICoreWebView2_3>()
            .map_err(|e| EngineError::Capture(e.to_string()))?;
        let done = TrySuspendCompletedHandler::create(Box::new(|_hr, _ok| Ok(())));
        // SAFETY: valid COM interface and completion handler; the controller is hidden.
        unsafe { core3.TrySuspend(&done) }.map_err(|e| EngineError::Capture(e.to_string()))?;
        let _ = tab.view.set_memory_usage_level(wry::MemoryUsageLevel::Low);
        tab.mem_low = true;
        tab.frozen = true;
        Ok(())
    }

    pub fn is_frozen(&self, id: TabId) -> bool {
        self.tabs.get(&id).is_some_and(|t| t.frozen)
    }

    pub fn set_muted(&self, id: TabId, muted: bool) -> Result<(), EngineError> {
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_8;
        use windows::core::Interface;
        let core8 = self
            .tab(id)?
            .view
            .webview()
            .cast::<ICoreWebView2_8>()
            .map_err(|e| EngineError::Capture(e.to_string()))?;
        // SAFETY: valid COM interface.
        unsafe { core8.SetIsMuted(muted) }.map_err(|e| EngineError::Capture(e.to_string()))
    }

    /// Asks the page for scroll position and dirty state; answer arrives as `EngineEvent::State`.
    pub fn request_state(&self, id: TabId) -> Result<(), EngineError> {
        let tx = self.state_tx.clone();
        let wk = self.waker.clone();
        self.eval_page(
            id,
            "window.__chrustState ? window.__chrustState() : null",
            move |json| {
                let _ = tx.send((id, json));
                wk();
            },
        )
    }

    /// Imposta la politica RAM. Gli argomenti del browser valgono solo per l'ambiente ancora da
    /// creare; il livello memoria delle schede si aggiorna subito.
    pub fn set_browser_args(&mut self, args: Option<String>) {
        self.args_override = args.filter(|a| !a.trim().is_empty());
    }

    /// Argomenti del browser in uso (o che verranno usati) da questo processo.
    pub fn browser_args_in_use(&self) -> String {
        self.args_used
            .clone()
            .or_else(|| self.args_override.clone())
            .unwrap_or_else(|| browser_args(self.ram))
    }

    pub fn set_ram_policy(&mut self, policy: RamPolicy) {
        self.ram = policy;
        for tab in self.tabs.values_mut() {
            let want = policy.ultra || !tab.visible && tab.hidden_since.is_some() && tab.mem_low;
            if tab.mem_low != want && set_memory_target(&tab.view, want) {
                tab.mem_low = want;
            }
        }
    }

    /// Vale solo prima della prima scheda; tutte le finestre devono usare lo stesso valore.
    pub fn set_extensions(&mut self, on: bool) {
        self.extensions = on;
    }

    pub fn extensions_on(&self) -> bool {
        self.extensions
    }

    pub(crate) fn core_for_profile(
        &self,
        profile: &str,
    ) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2> {
        self.tabs
            .values()
            .find(|t| t.profile == profile)
            .map(|t| t.view.webview())
    }

    /// Chiama un metodo del DevTools Protocol sulla scheda: arriva `DevTools` con lo stesso `tag`.
    pub fn devtools(
        &self,
        id: TabId,
        method: &str,
        params: &str,
        tag: u64,
    ) -> Result<(), EngineError> {
        use windows::core::HSTRING;
        let core = self.tab(id)?.view.webview();
        let sink = self.sink();
        let handler = webview2_com::CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
            move |code, json| {
                sink(EngineEvent::DevTools {
                    tab: id,
                    tag,
                    result: code.map(|()| json).map_err(|e| e.message()),
                });
                Ok(())
            },
        ));
        // SAFETY: interfaccia e stringhe valide per la chiamata; il gestore vive finche' serve.
        unsafe {
            core.CallDevToolsProtocolMethod(
                &HSTRING::from(method),
                &HSTRING::from(params),
                &handler,
            )
        }
        .map_err(|e| EngineError::Com(e.to_string()))
    }

    /// Processo principale di WebView2 (uno per profilo di Chrust), se c'e' almeno una scheda.
    pub fn browser_pid(&self) -> Option<u32> {
        let core = self.tabs.values().next()?.view.webview();
        let mut pid = 0u32;
        // SAFETY: interfaccia COM valida; `pid` e' un puntatore di uscita valido.
        unsafe { core.BrowserProcessId(&mut pid) }.ok()?;
        (pid != 0).then_some(pid)
    }

    /// Consegna eventi dai gestori asincroni di WebView2.
    pub(crate) fn sink(&self) -> impl Fn(EngineEvent) + 'static {
        let (events, waker) = (self.events.clone(), self.waker.clone());
        move |e| Self::push(&events, &waker, e)
    }

    pub fn ram_policy(&self) -> RamPolicy {
        self.ram
    }

    /// Livello memoria di una scheda letto da WebView2 (`true` = basso).
    pub fn memory_target_is_low(&self, id: TabId) -> Option<bool> {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
            ICoreWebView2_19,
        };
        use windows::core::Interface;
        let core = self
            .tabs
            .get(&id)?
            .view
            .webview()
            .cast::<ICoreWebView2_19>()
            .ok()?;
        let mut level = COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL(0);
        // SAFETY: valid COM interface; `level` is a valid out pointer.
        unsafe { core.MemoryUsageTargetLevel(&mut level) }.ok()?;
        Some(level == COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW)
    }

    /// Forza il livello memoria di una scheda (`true` = basso). Ritorna false se non supportato.
    pub fn set_memory_low(&mut self, id: TabId, low: bool) -> bool {
        let Some(tab) = self.tabs.get_mut(&id) else {
            return false;
        };
        let ok = set_memory_target(&tab.view, low);
        if ok {
            tab.mem_low = low;
        }
        ok
    }

    /// Finestra ridotta a icona o nascosta nell'area di notifica: le schede visibili diventano
    /// "in background" per la pagina (`document.hidden`, cosi' le chat inviano notifiche) e
    /// scendono al livello memoria basso; al ripristino tornano normali salvo Ultra.
    pub fn set_window_hidden(&mut self, hidden: bool) {
        let want = hidden || self.ram.ultra;
        for tab in self.tabs.values_mut().filter(|t| t.visible) {
            let _ = tab.view.set_visible(!hidden);
            if tab.mem_low != want && set_memory_target(&tab.view, want) {
                tab.mem_low = want;
            }
        }
        // nessun renderer e' in primo piano: libera subito la RAM fisica (le pagine che
        // servono, es. notifiche, rientrano su richiesta)
        if hidden && let Some(env) = self.tabs.values().next().map(|t| t.view.environment()) {
            trim_renderers(&env, None, Vec::new(), self.trimmed_total.clone());
        }
    }

    pub fn trimmed_total(&self) -> u32 {
        self.trimmed_total.get()
    }

    /// Manutenzione periodica (ogni ~5 s): schede in background oltre 30 s -> livello memoria
    /// basso e `EmptyWorkingSet` sui renderer che servono solo schede nascoste o congelate.
    pub fn housekeeping(&mut self) {
        let now = std::time::Instant::now();
        let mut hidden_hosts: Vec<String> = Vec::new();
        let mut visible_hosts: Vec<String> = Vec::new();
        for tab in self.tabs.values_mut() {
            let host = tab.view.url().ok().map(|u| host_of(&u)).unwrap_or_default();
            if tab.visible {
                visible_hosts.push(host);
                continue;
            }
            let since = *tab.hidden_since.get_or_insert(now);
            let aged = now.duration_since(since).as_secs() >= BACKGROUND_TRIM_SECS;
            if (aged || tab.frozen) && !tab.mem_low && set_memory_target(&tab.view, true) {
                tab.mem_low = true;
            }
            if (aged || tab.frozen) && !tab.trimmed {
                tab.trimmed = true;
                hidden_hosts.push(host);
            } else {
                visible_hosts.push(host); // ancora "calda": i suoi renderer non si toccano
            }
        }
        hidden_hosts.retain(|h| !h.is_empty() && !visible_hosts.contains(h));
        if hidden_hosts.is_empty() {
            return;
        }
        let Some(env) = self.tabs.values().next().map(|t| t.view.environment()) else {
            return;
        };
        trim_renderers(
            &env,
            Some(hidden_hosts),
            visible_hosts,
            self.trimmed_total.clone(),
        );
    }

    /// Verifica se il profilo ha un login Google (cookie di sessione). Il risultato arriva come
    /// `EngineEvent::GoogleSession`. Ritorna false se il profilo non ha schede WebView.
    pub fn probe_google_session(&self, profile: &str) -> bool {
        use webview2_com::GetCookiesCompletedHandler;
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_2;
        use windows::core::{Interface, PWSTR, w};
        let Some(tab) = self.tabs.values().find(|t| t.profile == profile) else {
            return false;
        };
        let Ok(core2) = tab.view.webview().cast::<ICoreWebView2_2>() else {
            return false;
        };
        // SAFETY: valid COM interface owned by the WebView.
        let Ok(manager) = (unsafe { core2.CookieManager() }) else {
            return false;
        };
        let (ev, wk) = (self.events.clone(), self.waker.clone());
        let profile_name = profile.to_string();
        let handler = GetCookiesCompletedHandler::create(Box::new(move |hr, list| {
            let mut signed_in = false;
            if hr.is_ok()
                && let Some(list) = list
            {
                let mut n = 0u32;
                // SAFETY: `list` is a live COM object for the duration of the callback.
                unsafe { list.Count(&mut n)? };
                for i in 0..n {
                    // SAFETY: index < Count; out strings are released by `take_pwstr`.
                    unsafe {
                        let cookie = list.GetValueAtIndex(i)?;
                        let mut name = PWSTR::null();
                        cookie.Name(&mut name)?;
                        let name = webview2_com::take_pwstr(name);
                        if matches!(
                            name.as_str(),
                            "SID" | "__Secure-1PSID" | "__Secure-3PSID" | "SAPISID"
                        ) {
                            signed_in = true;
                        }
                    }
                }
            }
            Self::push(
                &ev,
                &wk,
                EngineEvent::GoogleSession {
                    profile: profile_name.clone(),
                    signed_in,
                },
            );
            Ok(())
        }));
        // SAFETY: valid manager, static URI and handler.
        unsafe { manager.GetCookies(w!("https://accounts.google.com"), &handler) }.is_ok()
    }

    pub fn profile_of(&self, id: TabId) -> Option<&str> {
        self.tabs.get(&id).map(|t| t.profile.as_str())
    }

    pub(crate) fn core(
        &self,
        id: TabId,
    ) -> Result<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2, EngineError> {
        Ok(self.tab(id)?.view.webview())
    }

    pub(crate) fn listening(&self, id: TabId) -> bool {
        self.tabs.get(&id).is_some_and(|t| t.listening)
    }

    pub(crate) fn set_listening(&mut self, id: TabId) {
        if let Some(t) = self.tabs.get_mut(&id) {
            t.listening = true;
        }
    }

    fn permissions_of(
        &self,
        id: TabId,
    ) -> Result<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Profile4, EngineError>
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_13;
        use windows::core::Interface;
        let core = self.tab(id)?.view.webview();
        // SAFETY: interfacce COM valide possedute dalla WebView, sul thread che le ha create.
        unsafe {
            core.cast::<ICoreWebView2_13>()
                .and_then(|c| c.Profile())
                .and_then(|p| p.cast())
        }
        .map_err(|e| EngineError::Com(e.to_string()))
    }

    /// Permessi concessi o negati a `origin` nel profilo della scheda: arriva `Permissions`.
    pub fn ask_permissions(&self, id: TabId, origin: &str) -> Result<(), EngineError> {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_STATE,
            COREWEBVIEW2_PERMISSION_STATE_ALLOW,
        };
        use webview2_com::{GetNonDefaultPermissionSettingsCompletedHandler, take_pwstr};
        use windows::core::PWSTR;
        let p4 = self.permissions_of(id)?;
        let (sink, wanted) = (self.sink(), origin.trim_end_matches('/').to_string());
        let handler =
            GetNonDefaultPermissionSettingsCompletedHandler::create(Box::new(move |hr, list| {
                let mut found = Vec::new();
                if let Some(list) = list.filter(|_| hr.is_ok()) {
                    let mut n = 0u32;
                    // SAFETY: raccolta viva durante la risposta; le stringhe le libera take_pwstr.
                    unsafe {
                        list.Count(&mut n)?;
                        for i in 0..n {
                            let s = list.GetValueAtIndex(i)?;
                            let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                            let mut state = COREWEBVIEW2_PERMISSION_STATE::default();
                            s.PermissionKind(&mut kind)?;
                            s.PermissionState(&mut state)?;
                            let mut o = PWSTR::null();
                            s.PermissionOrigin(&mut o)?;
                            if take_pwstr(o).trim_end_matches('/') == wanted {
                                found.push((kind.0, state == COREWEBVIEW2_PERMISSION_STATE_ALLOW));
                            }
                        }
                    }
                }
                sink(EngineEvent::Permissions {
                    tab: id,
                    origin: wanted.clone(),
                    list: found,
                });
                Ok(())
            }));
        // SAFETY: interfaccia e gestore validi.
        unsafe { p4.GetNonDefaultPermissionSettings(&handler) }
            .map_err(|e| EngineError::Com(e.to_string()))
    }

    /// Imposta un permesso per l'origine di `url`: `None` = torna a chiedere.
    pub fn set_permission(
        &self,
        id: TabId,
        url: &str,
        kind: i32,
        allow: Option<bool>,
    ) -> Result<(), EngineError> {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_STATE_ALLOW,
            COREWEBVIEW2_PERMISSION_STATE_DEFAULT, COREWEBVIEW2_PERMISSION_STATE_DENY,
        };
        use webview2_com::SetPermissionStateCompletedHandler;
        use windows::core::HSTRING;
        let p4 = self.permissions_of(id)?;
        let origin = HSTRING::from(url.splitn(4, '/').take(3).collect::<Vec<_>>().join("/"));
        let state = match allow {
            Some(true) => COREWEBVIEW2_PERMISSION_STATE_ALLOW,
            Some(false) => COREWEBVIEW2_PERMISSION_STATE_DENY,
            None => COREWEBVIEW2_PERMISSION_STATE_DEFAULT,
        };
        let done = SetPermissionStateCompletedHandler::create(Box::new(|_| Ok(())));
        // SAFETY: interfaccia, stringa e gestore validi per la chiamata.
        unsafe { p4.SetPermissionState(COREWEBVIEW2_PERMISSION_KIND(kind), &origin, state, &done) }
            .map_err(|e| EngineError::Com(e.to_string()))
    }

    /// Il frame in corso gira dentro una chiamata di WebView2: ora non si puo' creare una pagina.
    pub fn busy(&self) -> bool {
        crate::nested::inside_webview_call()
    }

    /// Pagina vuota e invisibile nel profilo `profile`, per lavori che WebView2 fa solo da li'.
    pub fn helper_tab(
        &mut self,
        parent: &impl HasWindowHandle,
        id: TabId,
        profile: &str,
    ) -> Result<(), EngineError> {
        let px = PxRect {
            x: 0,
            y: 0,
            w: 1,
            h: 1,
        };
        let opts = TabOptions {
            profile: profile.to_string(),
            ..Default::default()
        };
        self.create_tab(id, parent, "about:blank", px, &opts)
    }

    /// Elimina dal disco il profilo WebView2 `profile` (cookie, accessi, dati dei siti). Serve
    /// una scheda viva che lo usa; le sue schede vengono chiuse da WebView2.
    pub fn delete_profile(&self, profile: &str) -> Result<(), EngineError> {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_13, ICoreWebView2Profile8,
        };
        use windows::core::Interface;
        let tab = self
            .tabs
            .values()
            .find(|t| t.profile == profile)
            .ok_or_else(|| EngineError::Com("nessuna scheda aperta con questo profilo".into()))?;
        // SAFETY: interfacce COM valide possedute dalla WebView, usate sul thread che le ha create.
        unsafe {
            tab.view
                .webview()
                .cast::<ICoreWebView2_13>()
                .and_then(|c| c.Profile())
                .and_then(|p| p.cast::<ICoreWebView2Profile8>())
                .and_then(|p| p.Delete())
        }
        .map_err(|e| EngineError::Com(e.to_string()))
    }

    /// Destroys the WebView of a tab (drop closes the controller).
    pub fn close_tab(&mut self, id: TabId) -> bool {
        tracing::debug!(
            "tab {id}: chiudo la WebView ({})",
            self.tabs.contains_key(&id)
        );
        self.notifications.borrow_mut().remove(&id);
        self.editing.borrow_mut().remove(&id);
        self.routes.last.borrow_mut().remove(&id);
        self.routes.allowed.borrow_mut().retain(|(t, _)| *t != id);
        if let Some(p) = self.permission_requests.borrow_mut().remove(&id) {
            finish_permission(p, None);
        }
        // download eseguibili ancora da confermare: annullati con la scheda
        let orphans: Vec<u64> = self
            .download_requests
            .borrow()
            .iter()
            .filter(|(_, (tab, _))| *tab == id)
            .map(|(k, _)| *k)
            .collect();
        for k in orphans {
            self.answer_download(k, false);
        }
        self.tabs.remove(&id).is_some()
    }
}

/// Resume + normal memory target (§3.9). Best effort: the view may not be suspended.
fn thaw_view(view: &WebView) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
    use windows::core::Interface;
    if let Ok(core3) = view.webview().cast::<ICoreWebView2_3>() {
        // SAFETY: valid COM interface.
        if let Err(e) = unsafe { core3.Resume() } {
            tracing::debug!("Resume: {e}");
        }
    }
    let _ = view.set_memory_usage_level(wry::MemoryUsageLevel::Normal);
}

fn host_of(url: &str) -> String {
    let place = url
        .split("://")
        .nth(1)
        .unwrap_or("")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .split('@')
        .next_back()
        .unwrap_or("");
    let host = match place.find(']') {
        Some(end) if place.starts_with('[') => &place[..=end],
        _ => place.split(':').next().unwrap_or(""),
    };
    // `sito.com.` e' lo stesso sito di `sito.com`
    host.trim_end_matches('.').to_ascii_lowercase()
}

/// `ICoreWebView2_19::SetMemoryUsageTargetLevel`; false se il runtime e' troppo vecchio.
fn set_memory_target(view: &WebView, low: bool) -> bool {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        ICoreWebView2_19,
    };
    use windows::core::Interface;
    let Ok(core) = view.webview().cast::<ICoreWebView2_19>() else {
        return false;
    };
    let level = if low {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
    } else {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
    };
    // SAFETY: valid COM interface owned by the WebView.
    unsafe { core.SetMemoryUsageTargetLevel(level) }.is_ok()
}

/// Visita i processi WebView2: `(renderer?, pid, siti dei riquadri ospitati)`. Asincrono.
fn visit_processes(
    env: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment,
    visit: impl Fn(bool, u32, &[String]) + 'static,
) {
    use webview2_com::GetProcessExtendedInfosCompletedHandler;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PROCESS_KIND, COREWEBVIEW2_PROCESS_KIND_RENDERER, ICoreWebView2Environment13,
    };
    use windows::core::{BOOL, Interface, PWSTR};
    let Ok(env13) = env.cast::<ICoreWebView2Environment13>() else {
        return;
    };
    let handler = GetProcessExtendedInfosCompletedHandler::create(Box::new(move |hr, list| {
        let Some(list) = list.filter(|_| hr.is_ok()) else {
            return Ok(());
        };
        let mut n = 0u32;
        // SAFETY: `list` is a live COM collection for the duration of the callback.
        unsafe { list.Count(&mut n)? };
        for i in 0..n {
            // SAFETY: index < Count; every COM object below is live during the callback.
            let (renderer, pid, hosts) = unsafe {
                let info = list.GetValueAtIndex(i)?;
                let process = info.ProcessInfo()?;
                let mut kind = COREWEBVIEW2_PROCESS_KIND(0);
                process.Kind(&mut kind)?;
                let mut pid = 0i32;
                process.ProcessId(&mut pid)?;
                let renderer = kind == COREWEBVIEW2_PROCESS_KIND_RENDERER;
                let mut hosts = Vec::new();
                if renderer {
                    let it = info.AssociatedFrameInfos()?.GetIterator()?;
                    let mut has = BOOL(0);
                    it.HasCurrent(&mut has)?;
                    while has.as_bool() && hosts.len() < 64 {
                        let frame = it.GetCurrent()?;
                        let mut src = PWSTR::null();
                        frame.Source(&mut src)?;
                        hosts.push(host_of(&webview2_com::take_pwstr(src)));
                        let mut more = BOOL(0);
                        it.MoveNext(&mut more)?;
                        has = more;
                    }
                }
                (renderer, pid, hosts)
            };
            if let Ok(pid) = u32::try_from(pid) {
                visit(renderer, pid, &hosts);
            }
        }
        Ok(())
    }));
    // SAFETY: valid interface and handler.
    if let Err(e) = unsafe { env13.GetProcessExtendedInfos(&handler) } {
        tracing::debug!("GetProcessExtendedInfos: {e}");
    }
}

/// Riduce il working set dei renderer che ospitano solo siti in `hidden` (nessuno visibile), o
/// di ogni processo WebView2 se `hidden` e' `None` (finestra a icona).
fn trim_renderers(
    env: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment,
    hidden: Option<Vec<String>>,
    visible: Vec<String>,
    counter: Rc<std::cell::Cell<u32>>,
) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_SET_QUOTA,
    };
    visit_processes(env, move |renderer, pid, hosts| {
        let trim = hidden.as_ref().is_none_or(|hidden| {
            renderer
                && !hosts.is_empty()
                && hosts
                    .iter()
                    .all(|h| hidden.contains(h) && !visible.contains(h))
        });
        if !trim {
            return;
        }
        // SAFETY: handle opened with the minimum rights and closed right after.
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_SET_QUOTA, false, pid) {
                if EmptyWorkingSet(h).is_ok() {
                    counter.set(counter.get() + 1);
                }
                let _ = CloseHandle(h);
            }
        }
    });
}

#[cfg(test)]
mod popup_tests {
    use super::*;

    #[test]
    fn a_window_needs_a_gesture_or_a_permission() {
        // (copia offline, voluta, con dimensioni, profilo sbagliato)
        assert_eq!(popup_decision(false, false, false, false), Popup::Blocked);
        assert_eq!(popup_decision(false, false, true, false), Popup::Blocked);
        assert_eq!(popup_decision(false, true, false, false), Popup::Tab);
        assert_eq!(popup_decision(false, true, true, false), Popup::Window);
        assert_eq!(popup_decision(false, true, true, true), Popup::Tab);
        assert_eq!(popup_decision(true, true, true, false), Popup::Offline);
        let sites = ["banca.it".to_string()];
        for yes in ["banca.it", "WWW.banca.it", "a.b.banca.it", "banca.it:8443"] {
            assert!(popup_site_allowed(&sites, yes), "{yes}");
        }
        for no in ["falsabanca.it", "banca.it.evil.example", "", "it"] {
            assert!(!popup_site_allowed(&sites, no), "{no}");
        }
    }

    #[test]
    fn claude_stays_on_the_allowed_sites() {
        let hosts = ["posta.example".to_string(), "127.0.0.1".into()].into();
        let scope: AgentScope = Some((7, hosts));
        for bad in [
            "https://truffa.example/?dati=1",
            "HTTP://truffa.example/",
            "https://posta.example@truffa.example/",
            "https://altra.posta.example/",
        ] {
            assert!(agent_blocks(&scope, 7, bad), "{bad}");
            assert!(!agent_blocks(&scope, 8, bad), "altra scheda: {bad}");
            assert!(!agent_blocks(&None, 7, bad));
        }
        for ok in [
            "https://posta.example/a",
            "https://Posta.Example./a",
            "http://127.0.0.1:8080/x",
            "about:blank",
        ] {
            assert!(!agent_blocks(&scope, 7, ok), "{ok}");
        }
    }

    #[test]
    fn a_noisy_page_is_ignored_for_a_while() {
        let t0 = Instant::now();
        let mut b = IpcBudget::default();
        let ok = (0..1000).filter(|_| b.allow(t0, 100)).count();
        assert_eq!(ok, IPC_PER_SECOND as usize);
        assert!(b.allow(t0 + Duration::from_secs(1), 100));
        // pochi messaggi ma enormi
        let mut b = IpcBudget::default();
        let ok = (0..100).filter(|_| b.allow(t0, MAX_IPC_BYTES)).count();
        assert_eq!(ok, IPC_BYTES_PER_SECOND / MAX_IPC_BYTES);
    }
}

#[cfg(test)]
mod tests {
    use super::{browser_args, chrust_identity, unique_download_path};

    #[test]
    fn only_a_dead_page_process_closes_the_tab() {
        use super::{EngineEvent, failure_event};
        use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_PROCESS_FAILED_KIND as K;
        let ev = |k: i32| failure_event(7, K(k));
        assert!(matches!(ev(0), Some(EngineEvent::Crashed { tab: 7, .. })));
        assert!(matches!(ev(1), Some(EngineEvent::Crashed { tab: 7, .. })));
        assert!(matches!(ev(2), Some(EngineEvent::Unresponsive { tab: 7 })));
        assert!(matches!(ev(3), Some(EngineEvent::FrameCrashed { tab: 7 })));
        for service in 4..=9 {
            assert!(ev(service).is_none());
        }
    }

    #[test]
    fn only_entering_a_routed_site_from_another_profile_is_stopped() {
        let r = super::Routes::default();
        *r.list.borrow_mut() = vec![("lavoro.example".into(), "id-1".into())];
        assert!(!r.intercept(1, "personale", "https://altro.example/"));
        assert!(r.intercept(1, "personale", "https://git.lavoro.example/a"));
        // valutata e lasciata passare: da li' in poi si naviga liberamente nel sito
        r.allowed
            .borrow_mut()
            .insert((1, "https://git.lavoro.example/a".into()));
        assert!(!r.intercept(1, "personale", "https://git.lavoro.example/a"));
        assert!(!r.intercept(1, "personale", "https://lavoro.example/b"));
        // uscita e nuovo ingresso: si valuta di nuovo
        assert!(!r.intercept(1, "personale", "https://altro.example/"));
        assert!(r.intercept(1, "personale", "https://lavoro.example/"));
        // gia' nel profilo giusto: mai fermata (accessi aziendali con moduli POST)
        assert!(!r.intercept(2, "id-1", "https://lavoro.example/"));
        assert!(!r.intercept(3, "personale", "https://nonlavoro.example/"));
    }

    #[test]
    fn download_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("chrust-dl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.pdf"), b"x").unwrap();
        let mut reserved = std::collections::HashSet::new();
        let p1 = unique_download_path(&dir, "a.pdf".as_ref(), &mut reserved);
        assert_eq!(p1, dir.join("a (1).pdf"));
        // stesso nome mentre il primo e' ancora in corso (file non ancora creato)
        let p2 = unique_download_path(&dir, "a.pdf".as_ref(), &mut reserved);
        assert_eq!(p2, dir.join("a (2).pdf"));
        let p3 = unique_download_path(&dir, "new.txt".as_ref(), &mut reserved);
        assert_eq!(p3, dir.join("new.txt"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn popup_holes_are_clipped_to_the_view() {
        use super::{PxRect, local_holes};
        let view = PxRect {
            x: 300,
            y: 100,
            w: 800,
            h: 600,
        };
        let holes = [
            // menu che sborda dalla barra laterale dentro la pagina
            PxRect {
                x: 200,
                y: 150,
                w: 250,
                h: 100,
            },
            // popup del tutto fuori dalla pagina
            PxRect {
                x: 0,
                y: 0,
                w: 100,
                h: 50,
            },
        ];
        let local = local_holes(view, &holes);
        assert_eq!(
            local,
            vec![PxRect {
                x: 0,
                y: 50,
                w: 150,
                h: 100
            }]
        );
        assert!(local_holes(view, &[]).is_empty());
    }

    #[test]
    fn browser_args_keep_security_features() {
        for ultra in [false, true] {
            for gpu in [false, true] {
                for ram_gb in [0, 8, 12, 32] {
                    let a = browser_args(super::RamPolicy {
                        ultra,
                        gpu,
                        autoplay: false,
                        ram_gb,
                    });
                    assert!(!a.contains("autoplay"), "{a}");
                    assert!(!a.contains("SmartScreen"), "{a}");
                    assert!(!a.contains("site-isolation"), "{a}");
                    assert!(!a.contains("  "), "{a}");
                }
            }
        }
    }

    fn args(ultra: bool, ram_gb: u64) -> String {
        browser_args(super::RamPolicy {
            ultra,
            gpu: true,
            autoplay: false,
            ram_gb,
        })
    }

    /// Con poca RAM, o se non e' nota, restano esattamente i risparmi di sempre.
    #[test]
    fn browser_args_save_memory_on_small_pcs() {
        let legacy = "--disable-features=msWebOOUI,msPdfOOUI,SpareRendererForSitePerProcess,\
                      BackForwardCache,Prerender2,Translate --process-per-site \
                      --renderer-process-limit=4 --disk-cache-size=67108864 \
                      --media-cache-size=33554432 --js-flags=--optimize-for-size";
        assert_eq!(args(false, 0), legacy);
        assert_eq!(args(false, 8), legacy);
    }

    /// L'Ultra-Risparmio non cambia con la RAM del PC.
    #[test]
    fn browser_args_ultra_ignores_ram() {
        let ultra = "--disable-features=msWebOOUI,msPdfOOUI,SpareRendererForSitePerProcess,\
                     BackForwardCache,Prerender2,Translate --process-per-site \
                     --renderer-process-limit=2 --disk-cache-size=67108864 \
                     --media-cache-size=33554432 --js-flags=\"--optimize-for-size --max-lazy\" \
                     --enable-low-end-device-mode --disable-gpu-shader-disk-cache \
                     --enable-features=MemorySaverModeAggressive";
        assert_eq!(args(true, 0), ultra);
        assert_eq!(args(true, 64), ultra);
    }

    /// Sopra gli 8 GB cambiano solo V8 e la cache su disco: i processi restano gli stessi.
    #[test]
    fn browser_args_keep_javascript_fast_when_ram_is_not_tight() {
        let fast = "--disable-features=msWebOOUI,msPdfOOUI,SpareRendererForSitePerProcess,\
                    BackForwardCache,Prerender2,Translate --process-per-site \
                    --renderer-process-limit=4 --disk-cache-size=536870912 \
                    --media-cache-size=268435456";
        for ram_gb in [9, 16, 32] {
            assert_eq!(args(false, ram_gb), fast);
        }
    }

    #[test]
    fn identity_has_no_edge_and_includes_chrust() {
        let (ua, ch, full) = chrust_identity(Some("143.0.3650.96"));
        assert!(!ua.contains("Edg"));
        assert!(!ch.contains("Edge"));
        assert!(!full.contains("Edge"));
        assert!(ua.contains("Chrome/143.0.0.0"));
        assert!(ch.contains("\"Chrust\";v=\"1\""));
        assert!(full.contains("\"Chrust\";v=\"1.2.0\""));
    }
}

#[cfg(test)]
mod https_tests {
    use super::https_upgrade;

    #[test]
    fn https_only_upgrades_public_sites_but_never_local_ones() {
        assert_eq!(
            https_upgrade("http://Example.com/a?b=1#c", 0),
            Some(("example.com".into(), "https://example.com/a?b=1#c".into()))
        );
        assert_eq!(
            https_upgrade("http://example.com:80", 0),
            Some(("example.com".into(), "https://example.com".into()))
        );
        for url in [
            "https://example.com/",
            "http://localhost:3000/",
            "http://192.168.1.1/",
            "http://10.0.0.5/admin",
            "http://127.0.0.1:8080/",
            "http://nas/",
            "http://stampante.local/",
            "http://example.com:8080/",
            "http://[::1]/",
            "http://[fe80::1]/",
            "http://[fd00::5]/",
            "chrust://newtab",
        ] {
            assert_eq!(https_upgrade(url, 0), None, "{url}");
        }
        assert_eq!(
            https_upgrade("http://user@Example.com./a", 0),
            Some(("example.com".into(), "https://example.com/a".into()))
        );
        assert_eq!(
            https_upgrade("http://example.com:/a", 0),
            Some(("example.com".into(), "https://example.com/a".into()))
        );
        assert_eq!(
            https_upgrade("http://[2001:db8::1]/", 0),
            Some(("[2001:db8::1]".into(), "https://[2001:db8::1]/".into()))
        );
        assert_eq!(https_upgrade("http\u{e9}://x", 0), None);
        assert_eq!(https_upgrade("httpé://example.com/", 0), None);
        assert_eq!(
            https_upgrade("http://127.0.0.1:7675/x", 7675),
            Some(("127.0.0.1".into(), "https://127.0.0.1:7675/x".into()))
        );
        assert_eq!(https_upgrade("http://127.0.0.1:7676/x", 7675), None);
        assert_eq!(https_upgrade("http://127.0.0.1:7675/x", 0), None);
    }
}
