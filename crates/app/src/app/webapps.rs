//! Siti come app: la pagina `chrust://apps`, la creazione e la rimozione dalla finestra
//! principale, e il comportamento della finestra di un'app.

use super::BrowserApp;
use crate::webapps::{self, WebApp};
use common::settings::{IdentityDef, WorkspaceDef};
use engine::TabId;
use std::time::{Duration, Instant};
use ui::Action;
use ui::model::Tool;
use ui::sheet::{Button, Card, Part, Row, Sheet, Tone};

/// Etichetta della risposta con l'icona del sito.
pub(super) const TAG_ICON: u64 = 9_120;
/// Icona grande quanto basta per 256 px, in base64.
/// Finestre in piu' che un'app puo' avere aperte insieme.
const MAX_WINDOWS: usize = 5;
const MAX_ICON: usize = 4 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct WebApps {
    pub(crate) list: Vec<WebApp>,
    pub(crate) error: String,
    /// App in attesa dell'icona chiesta alla pagina: (scheda, app).
    waiting: Option<(TabId, WebApp)>,
    /// Altre finestre aperte da questa.
    opened: Vec<(Instant, std::process::Child)>,
    /// Finestra dell'app: ultima misura salvata.
    size: Option<(u32, u32)>,
}

/// L'icona migliore del sito: manifest, poi "apple-touch-icon", poi quella della scheda.
const ICON_JS: &str = r#"(async()=>{
const out=[];const add=(u,s)=>{try{out.push([new URL(u,document.baseURI).href,s])}catch{}};
const side=v=>Math.max(0,...String(v||'').split(/\s+/).map(x=>parseInt(x)||0));
const get=(u,o)=>fetch(u,{signal:AbortSignal.timeout(4000),...o});
const m=document.querySelector('link[rel="manifest"]');
if(m){try{const j=await(await get(m.href)).json();
for(const i of (j.icons||[]).slice(0,20))if(!i.purpose||/any/.test(i.purpose))add(new URL(i.src,m.href).href,side(i.sizes)||64)}catch{}}
for(const l of [...document.querySelectorAll('link[rel~="icon"],link[rel^="apple-touch-icon"]')].slice(0,20))
add(l.href,side(l.sizes&&l.sizes.value)||(/apple/.test(l.rel)?180:32));
add('/favicon.ico',16);
out.sort((a,b)=>Math.abs(256-Math.min(a[1],256))-Math.abs(256-Math.min(b[1],256)));
for(const [u] of out.slice(0,6)){try{
const r=await get(u);if(!r.ok)continue;const b=await r.blob();if(b.size>2e6)continue;
const img=await new Promise((ok,no)=>{const i=new Image();i.onload=()=>ok(i);i.onerror=no;i.src=URL.createObjectURL(b)});
const c=document.createElement('canvas');c.width=c.height=256;const w=img.naturalWidth||256,h=img.naturalHeight||256,k=256/Math.max(w,h);
c.getContext('2d').drawImage(img,(256-w*k)/2,(256-h*k)/2,w*k,h*k);
const d=c.toDataURL('image/png');if(d.length>200)return d}catch{}}
return ''})()"#;

/// Finestra di un'app: un clic su un collegamento verso un altro sito passa a Chrust, che decide
/// dove aprirlo. Le pagine di accesso restano nell'app, o non si potrebbe entrare.
pub(crate) const LINKS_JS: &str = r#"(()=>{if(window!==top)return;
const tail=h=>h.split('.').slice(-2).join('.');
addEventListener('click',e=>{
if(e.defaultPrevented||!e.isTrusted||e.button!==0)return;
const a=e.composedPath().find(n=>n&&n.tagName==='A'&&n.href);if(!a)return;
let u;try{u=new URL(a.href)}catch{return}
if(!/^https?:$/.test(u.protocol)||tail(u.host)===tail(location.host))return;
if(/oauth|openid|saml|sso|\/(login|signin|sign-in|authorize|auth)\b/i.test(u.pathname+u.host))return;
e.preventDefault();window.open(a.href,'_blank')},false)})()"#;

impl BrowserApp {
    /// All'avvio: elenco delle app e, nella finestra di un'app, la sua barra.
    pub(super) fn load_webapps(&mut self) {
        self.webapps.list = webapps::load(&self.paths);
        let Some(app) = webapps::current() else {
            return;
        };
        if !app.identity.is_empty() && self.model.identity(&app.identity).is_none() {
            self.shell.notice = Some(
                "L'identita' di questa app non c'e' piu': si apre con gli accessi del workspace"
                    .into(),
            );
        }
        self.shell.app_bar = Some(ui::shell::AppBar {
            name: app.name.clone(),
            ..Default::default()
        });
    }

    fn save_webapps(&mut self) {
        if let Err(e) = webapps::save(&self.paths, &self.webapps.list) {
            self.webapps.error = format!("Elenco non salvato: {e}");
        }
        crate::health::keep(&self.paths, "apps.json");
        self.tool_changed(Tool::Apps);
    }

    pub(super) fn apps_command(&mut self, name: &str, arg: &str) {
        self.webapps.error.clear();
        match name {
            "app_enabled" => {
                self.feat.settings.web_apps = arg == "true";
                self.feat.save();
                self.refresh_settings_view();
            }
            "app_create" => self.app_create(arg),
            "app_open" => self.app_open(arg),
            "app_link" => {
                let app = self.webapps.list.iter().find(|a| a.id == arg).cloned();
                if let Some(app) = app {
                    match webapps::write_link(&self.paths, &app) {
                        Ok(_) => {
                            self.shell.notice =
                                Some(format!("\"{}\" e' di nuovo nel menu Start", app.link));
                        }
                        Err(e) => self.webapps.error = format!("Collegamento non creato: {e:#}"),
                    }
                }
            }
            "app_remove" => self.app_remove(arg, false),
            "app_wipe" => self.app_remove(arg, true),
            _ => {}
        }
        self.tool_changed(Tool::Apps);
    }

    /// La pagina da trasformare in app: la scheda attiva o, dalla pagina delle app, l'ultima
    /// pagina web usata.
    pub(super) fn last_web_tab(&self) -> Option<TabId> {
        let web = |t: &&ui::model::TabModel| !t.is_native() && webapps::is_web(&t.url);
        self.model.active_tab().filter(web).map_or_else(
            || {
                let tabs = self.model.tabs.iter().filter(web);
                tabs.max_by_key(|t| t.last_used_ms).map(|t| t.id)
            },
            |t| Some(t.id),
        )
    }

    /// `arg`: modulo della pagina (`app_name`, `app_identity`) o niente (nome dal titolo).
    fn app_create(&mut self, arg: &str) {
        if !self.feat.settings.web_apps {
            self.webapps.error = "I siti come app sono spenti".into();
            return;
        }
        let form: serde_json::Value = serde_json::from_str(arg).unwrap_or_default();
        let field = |k: &str| form[k].as_str().unwrap_or("").trim().to_string();
        let Some(tab) = self
            .last_web_tab()
            .and_then(|id| self.model.tab(id))
            .map(|t| (t.id, t.url.clone(), t.identity.clone(), t.is_temporary()))
        else {
            self.webapps.error = "Apri prima il sito da trasformare in app".into();
            return;
        };
        let (id, url, identity, temporary) = tab;
        let host = crate::features::host_of(&url);
        let name = match field("app_name") {
            n if n.is_empty() => host.strip_prefix("www.").unwrap_or(&host).to_string(),
            n => n.chars().take(48).collect(),
        };
        let own = field("app_identity") != "same" || temporary;
        let identity = if own {
            let n = self.feat.settings.identities.len();
            let color = WorkspaceDef::COLORS[(n + 1) % WorkspaceDef::COLORS.len()];
            let i = IdentityDef::new(&name, color);
            let new = i.id.clone();
            self.feat.settings.identities.push(i);
            self.feat.save();
            self.sync_identities();
            self.refresh_settings_view();
            new
        } else {
            identity
        };
        let app = WebApp {
            id: common::new_uid()
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .take(16)
                .collect(),
            link: webapps::free_link(&self.webapps.list, &name),
            name,
            url: super::strip_userinfo(&url),
            identity,
            own_identity: own,
        };
        self.webapps.waiting = Some((id, app));
        let params = serde_json::json!({
            "expression": ICON_JS, "awaitPromise": true, "returnByValue": true
        });
        let method = "Runtime.evaluate";
        if self
            .engine
            .devtools(id, method, &params.to_string(), TAG_ICON)
            .is_err()
        {
            // la pagina dorme: l'app nasce con l'icona di Chrust
            self.app_icon(id, "");
        }
    }

    /// Risposta con l'icona (vuota se il sito non ne da'): l'app si crea adesso.
    pub(super) fn app_icon(&mut self, tab: TabId, json: &str) {
        let Some((_, app)) = self.webapps.waiting.take_if(|w| w.0 == tab) else {
            return;
        };
        let reply: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
        let png = reply["result"]["value"]
            .as_str()
            .filter(|v| v.len() <= MAX_ICON)
            .and_then(|v| v.strip_prefix("data:image/png;base64,"))
            .and_then(|b| {
                use base64::Engine as _;
                base64::engine::general_purpose::STANDARD.decode(b).ok()
            });
        let made = webapps::write_icon(&self.paths, &app.id, png.as_deref())
            .and_then(|()| webapps::write_link(&self.paths, &app));
        match made {
            Ok(_) => {
                self.shell.notice = Some(format!(
                    "\"{}\" e' ora un'app: la trovi nel menu Start",
                    app.link
                ));
                self.webapps.list.push(app);
                self.save_webapps();
            }
            Err(e) => {
                let _ = webapps::remove_files(&self.paths, &app);
                if app.own_identity {
                    self.feat
                        .settings
                        .identities
                        .retain(|i| i.id != app.identity);
                    self.feat.save();
                    self.sync_identities();
                }
                self.webapps.error = format!("App non creata: {e:#}");
                self.tool_changed(Tool::Apps);
            }
        }
    }

    fn app_open(&mut self, id: &str) {
        if !self.webapps.list.iter().any(|a| a.id == id) {
            return;
        }
        match webapps::spawn(self.paths.root(), id, None) {
            Ok(c) => self.detached.push(c),
            Err(e) => self.webapps.error = format!("App non aperta: {e}"),
        }
    }

    /// `wipe`: elimina anche l'identita' nata con l'app, con cookie e accessi.
    fn app_remove(&mut self, id: &str, wipe: bool) {
        let Some(app) = self.webapps.list.iter().find(|a| a.id == id).cloned() else {
            return;
        };
        // la sua finestra si chiude prima: userebbe un'identita' che non c'e' piu'
        let lock = webapps::lock_name(id);
        let open = crate::single_instance::send(&self.paths, &lock, "close");
        let pid = crate::single_instance::owner(&self.paths, &lock).filter(|_| open);
        if wipe && app.own_identity && self.model.identity(&app.identity).is_some() {
            let shared = self
                .webapps
                .list
                .iter()
                .any(|a| a.id != id && a.identity == app.identity);
            if shared {
                self.webapps.error =
                    "Un'altra app usa la stessa identita': dati non toccati".into();
                return;
            }
            self.wipe_identity(&app.identity, pid);
        }
        if let Err(e) = webapps::remove_files(&self.paths, &app) {
            self.webapps.error = format!("Collegamento non rimosso: {e}");
            return;
        }
        self.webapps.list.retain(|a| a.id != id);
        self.shell.notice = Some(format!("App \"{}\" rimossa", app.name));
        self.save_webapps();
    }

    pub(super) fn apps_sheet(&mut self) -> Sheet {
        let on = self.feat.settings.web_apps;
        let mut first = Card::new("", "").with(Part::Toggle {
            cmd: "app_enabled".into(),
            label: "Siti come app".into(),
            hint: "Spenti, i collegamenti gia' creati aprono il sito in una scheda normale".into(),
            on,
        });
        if !self.webapps.error.is_empty() {
            first = first.with(Part::Lines(vec![(Tone::Bad, self.webapps.error.clone())]));
        }
        let mut cards = vec![first];
        if on {
            let source = self.last_web_tab().and_then(|id| self.model.tab(id));
            cards.push(match source {
                Some(t) => {
                    let host = crate::features::host_of(&t.url);
                    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
                    Card::new("Nuova app", &format!("Dal sito aperto per ultimo: {host}"))
                        .field("app_name", "Nome", "Come apparira' nel menu Start", &host)
                        .with(Part::Choice {
                            id: "app_identity".into(),
                            label: "Accessi".into(),
                            options: vec![
                                ("new".into(), "Nuovi, solo di questa app".into()),
                                ("same".into(), "Gli stessi della scheda".into()),
                            ],
                            value: "new".into(),
                        })
                        .with(Part::Buttons(vec![
                            Button::cmd("Crea app", "app_create", "").primary().form(),
                        ]))
                }
                None => Card::new(
                    "Nuova app",
                    "Apri il sito in una scheda, poi torna qui per trasformarlo in app.",
                ),
            });
        }
        let mut mine = Card::new("Le tue app", "");
        if self.webapps.list.is_empty() {
            mine = mine.with(Part::Note("Nessuna app per ora.".into()));
        }
        for a in &self.webapps.list {
            let identity = self.model.identity(&a.identity);
            let mut buttons = vec![
                Button::cmd("Apri", "app_open", &a.id),
                Button::cmd("Rimetti nel menu Start", "app_link", &a.id),
                Button::cmd("Rimuovi", "app_remove", &a.id).confirm(&format!(
                    "Rimuovere \"{}\" dal menu Start? Gli accessi restano nella sua identita'.",
                    a.name
                )),
            ];
            if a.own_identity && identity.is_some() {
                buttons.push(
                    Button::cmd("Rimuovi con i dati", "app_wipe", &a.id).confirm(&format!(
                        "Rimuovere \"{}\" ed eliminare per sempre cookie, accessi e dati dei siti della sua identita'? Dovrai accedere di nuovo.",
                        a.name
                    )),
                );
            }
            mine = mine.row(Row {
                label: a.name.clone(),
                hint: format!(
                    "{} · {}",
                    crate::features::host_of(&a.url),
                    identity.map_or("accessi del workspace".into(), |i| format!(
                        "identita' {}",
                        i.name
                    ))
                ),
                color: identity.map(|i| i.color),
                buttons,
                ..Default::default()
            });
        }
        cards.push(mine);
        Sheet {
            intro: "Un sito diventa un'app di Windows: finestra sua, icona nel menu Start e accessi separati. L'indirizzo vero resta sempre scritto in alto.".into(),
            cards,
        }
    }

    // ---- finestra di un'app ------------------------------------------------------------------

    /// La barra dell'app dice sempre dove si e' davvero.
    pub(super) fn app_window_tick(&mut self) {
        let Some(app) = webapps::current() else {
            return;
        };
        let Some((id, url, loading)) = self
            .model
            .active_tab()
            .map(|t| (t.id, t.url.clone(), t.loading))
        else {
            return;
        };
        let host = crate::features::host_of(&url);
        self.shell.app_bar = Some(ui::shell::AppBar {
            name: app.name.clone(),
            secure: url.starts_with("https://"),
            outside: !host.is_empty() && !webapps::in_scope(&app.url, &url),
            can_back: self.engine.can_go_back(id),
            host,
            loading,
        });
        if self.window_px != (0, 0)
            && self.webapps.size != Some(self.window_px)
            && !self.ctx.input(|i| {
                let v = i.viewport();
                v.maximized.unwrap_or(false) || v.minimized.unwrap_or(false)
            })
        {
            self.webapps.size = Some(self.window_px);
            let k = self.ppp.max(0.5);
            let (w, h) = self.window_px;
            webapps::write_size(&self.paths, &app.id, w as f32 / k, h as f32 / k);
        }
    }

    /// Nella finestra di un'app valgono solo i comandi della pagina.
    pub(super) fn app_allows(&mut self, a: &Action) -> bool {
        if webapps::current().is_none() {
            return true;
        }
        match a {
            Action::CloseActive | Action::CloseTab(_) | Action::Quit => {
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                false
            }
            Action::Home => {
                self.app_home();
                false
            }
            Action::Cmd { name, .. } => match name.as_str() {
                "app_home" => {
                    self.app_home();
                    false
                }
                "app_in_browser" => {
                    if let Some(u) = self.model.active_tab().map(|t| t.url.clone()) {
                        self.app_to_browser(&u);
                    }
                    false
                }
                // avviso accanto a un campo di accesso
                "rustpass_pick" | "rustpass_card_app" | "rustpass_card_x" => true,
                _ => false,
            },
            Action::Back
            | Action::Forward
            | Action::Reload { .. }
            | Action::Stop
            | Action::Print
            | Action::Zoom(_)
            | Action::FindNext { .. }
            | Action::FindClose
            | Action::ToggleFullscreen
            | Action::ToggleMute(_)
            | Action::Recover(_)
            | Action::HttpsAllow { .. }
            | Action::AnswerNotifications { .. }
            | Action::AnswerDownload { .. }
            | Action::DownloadCancel(_)
            | Action::Activate(_) => true,
            Action::VaultFillWith(_) | Action::VaultSavePending | Action::VaultDismissPending => {
                true
            }
            Action::ImageMenu { cmd, .. } => {
                use ui::actions::ImageCmd;
                !matches!(cmd, ImageCmd::Open | ImageCmd::Search)
            }
            _ => false,
        }
    }

    fn app_home(&mut self) {
        if let (Some(app), Some(id)) = (webapps::current(), self.model.active_tab().map(|t| t.id)) {
            let _ = self.engine.load_url(id, &app.url);
        }
    }

    /// Collegamento aperto da una pagina dell'app: vero se se ne occupa la finestra dell'app.
    pub(super) fn app_new_tab(&mut self, url: &str) -> bool {
        let Some(app) = webapps::current() else {
            return false;
        };
        if webapps::in_scope(&app.url, url) {
            // ogni finestra e' un processo: una pagina non puo' aprirne a raffica
            self.webapps
                .opened
                .retain_mut(|(_, c)| matches!(c.try_wait(), Ok(None)));
            let recent = |t: &Instant| t.elapsed() < Duration::from_secs(2);
            if self.webapps.opened.len() >= MAX_WINDOWS
                || self.webapps.opened.last().is_some_and(|(t, _)| recent(t))
            {
                self.shell.notice =
                    Some("Questa pagina apre troppe finestre: richiesta ignorata".into());
                return true;
            }
            match webapps::spawn(self.paths.root(), &app.id, Some(url)) {
                Ok(c) => self.webapps.opened.push((Instant::now(), c)),
                Err(e) => self.shell.notice = Some(format!("Finestra non aperta: {e}")),
            }
        } else {
            self.app_to_browser(url);
        }
        true
    }

    /// Passa l'indirizzo alla finestra principale; se Chrust e' chiuso lo apre.
    fn app_to_browser(&mut self, url: &str) {
        if !webapps::is_web(url) || crate::single_instance::forward_to_running(&self.paths, url) {
            return;
        }
        let started = std::env::current_exe().and_then(|exe| {
            let mut cmd = std::process::Command::new(exe);
            if !crate::install::is_running_installed() {
                cmd.arg("--portable");
            }
            cmd.env("CHRUST_DATA_DIR", self.paths.root())
                .args(["--url", url])
                .spawn()
        });
        if let Err(e) = started {
            self.shell.notice = Some(format!("Chrust non si e' aperto: {e}"));
        }
    }
}
