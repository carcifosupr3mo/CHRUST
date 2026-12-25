//! Pannello di Claude: la chat sul PC e il comando dal telefono.
//!
//! Chrust avvia il Claude Code installato dalla persona, con il suo accesso: non chiede, non
//! legge e non conserva credenziali. Quel processo riceve solo gli strumenti di Chrust
//! (`agent_link`): niente comandi, file, web o configurazioni dell'utente. Ha una cartella di
//! configurazione sua (`.claude-chrust`), quindi un accesso suo: non eredita strumenti,
//! connettori, regole, estensioni e memorie del Claude Code che la persona usa per altro.
//! Dal telefono si usa Remote Control di Claude Code, in una finestra di terminale visibile:
//! chiuderla scollega il telefono.

use super::BrowserApp;
use crate::agent_link::{self, Source, TOOLS, full_name};
use crate::claude_apps::{self, Places};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};
use ui::claude::{Ready, Who};

const NO_WINDOW: u32 = 0x0800_0000;
const NEW_CONSOLE: u32 = 0x0000_0010;
/// Claude Code occupa circa 200 MB: fermo da un po' si chiude, la conversazione riprende dopo.
const IDLE: Duration = Duration::from_secs(300);
/// Tempo per fermarsi da solo dopo "Ferma", poi si chiude.
const STOP_WAIT: Duration = Duration::from_secs(3);
const GUIDE: &str = "https://code.claude.com/docs/en/setup";
/// Strumenti propri di Claude Code che la sessione del telefono non deve avere: tutto l'elenco
/// ufficiale tranne domande alla persona, fine della conversazione e ricerca degli strumenti.
const BUILT_IN: &[&str] = &[
    "Agent",
    "Artifact",
    "Bash",
    "CodeHost",
    "CronCreate",
    "CronDelete",
    "CronList",
    "Edit",
    "EnterPlanMode",
    "EnterWorktree",
    "ExitPlanMode",
    "ExitWorktree",
    "Glob",
    "Grep",
    "ListAgents",
    "ListConnectors",
    "ListMcpResourcesTool",
    "ListPlugins",
    "ListSkills",
    "LSP",
    "McpEvents",
    "Monitor",
    "NotebookEdit",
    "PowerShell",
    "propose_skills",
    "PushNotification",
    "Read",
    "ReadMcpResourceTool",
    "ReadMcpResourceDirTool",
    "ReadNotifications",
    "RemoteTrigger",
    "REPL",
    "ReportFindings",
    "ScheduleWakeup",
    "SearchMcpRegistry",
    "SearchPlugins",
    "SearchSkills",
    "SendMessage",
    "SendUserFile",
    "ShareOnboardingGuide",
    "Skill",
    "SubagentHandback",
    "SuggestConnectors",
    "SuggestPluginInstall",
    "SuggestSkills",
    "Task",
    "TaskCreate",
    "TaskGet",
    "TaskList",
    "TaskOutput",
    "TaskStop",
    "TaskUpdate",
    "TodoWrite",
    "WebFetch",
    "WebSearch",
    "Workflow",
    "Write",
];

#[derive(Default)]
pub(crate) struct Claude {
    child: Option<(Child, ChildStdin)>,
    /// Cresce a ogni avvio: le righe di un processo gia' chiuso non contano.
    run: u64,
    session: Option<String>,
    last_used: Option<Instant>,
    stopping: Option<Instant>,
    phone: Option<Child>,
    listening: bool,
    /// Il canale per l'app Claude e Claude Code e' aperto.
    apps_listening: bool,
    exe: Option<Program>,
}

/// Programma e argomenti iniziali.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Program(PathBuf, Vec<String>);

impl Program {
    /// Il Claude Code della persona, con la sua configurazione.
    pub(crate) fn plain(&self) -> Command {
        let mut c = Command::new(&self.0);
        c.args(&self.1);
        c
    }

    /// Il Claude Code di Chrust, con una configurazione sua.
    fn command(&self) -> Command {
        let mut c = self.plain();
        if let Some(dir) = config_dir() {
            c.env("CLAUDE_CONFIG_DIR", dir);
        }
        // i connettori dell'account (posta, documenti) non servono qui
        c.env("ENABLE_CLAUDEAI_MCP_SERVERS", "false");
        c
    }
}

/// Configurazione e accesso di Claude Code per Chrust. La gestisce Claude Code: sta fuori dai
/// dati di Chrust, che non la legge, non la copia e non la sincronizza.
fn config_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join(".claude-chrust"))
}

/// Il Claude Code installato: prima il programma vero, poi quello di npm.
pub(crate) fn find_program() -> Option<Program> {
    // solo nelle prove: un finto Claude che parla lo stesso formato
    if crate::is_selftest()
        && let Some(dir) = crate::fixtures::find_fixture_dir()
    {
        let script = dir.join("claude_finto.py");
        return Some(Program(
            "python".into(),
            vec!["-I".into(), script.display().to_string()],
        ));
    }
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let native = home.map(|h| h.join(".local\\bin"));
    let npm = std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("npm"));
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<PathBuf> = native
        .into_iter()
        .chain(npm)
        .chain(std::env::split_paths(&path))
        .filter(|d| d.is_absolute())
        .collect();
    first_program(&dirs).map(|p| Program(p, Vec::new()))
}

/// Le cartelle contano piu' dei nomi: quelle dove Claude Code si installa vincono sempre su un
/// file omonimo in una cartella qualunque del PATH.
fn first_program(dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter()
        .flat_map(|d| ["claude.exe", "claude.cmd"].map(|n| d.join(n)))
        .find(|p| p.is_file())
}

fn signed_in(p: &Program) -> bool {
    let out = p
        .command()
        .args(["auth", "status"])
        .stdin(Stdio::null())
        .creation_flags(NO_WINDOW)
        .output();
    out.ok()
        .and_then(|o| serde_json::from_slice::<Value>(&o.stdout).ok())
        .is_some_and(|v| v["loggedIn"] == true)
}

/// Chiude il processo e quelli che ha avviato.
fn kill_tree(child: &mut Child) {
    if matches!(child.try_wait(), Ok(None)) {
        let _ = Command::new(common::sys::system_tool("taskkill.exe"))
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .creation_flags(NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = child.kill();
    }
    let _ = child.wait();
}

/// Cio' che interessa di una riga di Claude Code.
#[derive(Debug, PartialEq)]
enum Event {
    Session(String),
    Delta(String),
    Text(String),
    Step(String),
    NeedsLogin,
    End(Option<String>),
    Closed(String),
}

fn step_name(tool: &str, input: &Value) -> Option<String> {
    let s = |k: &str| -> String {
        let t = input[k].as_str().unwrap_or("");
        t.chars().filter(|c| !c.is_control()).take(80).collect()
    };
    let tool = tool.strip_prefix(&full_name(""))?;
    Some(match tool {
        "list_tabs" => "Guarda le schede aperte".into(),
        "open_url" => format!("Apre {}", s("url")),
        "read_page" => "Legge la pagina".into(),
        "click" => "Preme un elemento della pagina".into(),
        "type_text" => format!("Scrive \"{}\"", s("text")),
        "choose_option" => format!("Sceglie \"{}\"", s("option")),
        "scroll" => "Scorre la pagina".into(),
        "go_back" => "Torna indietro".into(),
        "close_tab" => "Chiude una scheda".into(),
        "open_group" => format!("Apre il gruppo \"{}\"", s("name")),
        "switch_workspace" => format!("Passa al workspace \"{}\"", s("name")),
        "allow_site" => format!("Chiede di usare {}", s("site")),
        "confirm_click" => format!("Chiede di premere \"{}\"", s("button")),
        _ => return None,
    })
}

fn parse(line: &str) -> Vec<Event> {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    // i messaggi di eventuali agenti secondari non fanno parte della chat
    if !v["parent_tool_use_id"].is_null() {
        return Vec::new();
    }
    match v["type"].as_str().unwrap_or("") {
        "system" if v["subtype"] == "init" => v["session_id"]
            .as_str()
            .map(|s| Event::Session(s.to_string()))
            .into_iter()
            .collect(),
        "stream_event" => {
            let d = &v["event"]["delta"];
            match d["text"].as_str() {
                Some(t) if d["type"] == "text_delta" => vec![Event::Delta(t.to_string())],
                _ => Vec::new(),
            }
        }
        "assistant" if v["error"] == "authentication_failed" => vec![Event::NeedsLogin],
        "assistant" => v["message"]["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|b| match b["type"].as_str()? {
                "text" => Some(Event::Text(b["text"].as_str()?.to_string())),
                "tool_use" => step_name(b["name"].as_str()?, &b["input"]).map(Event::Step),
                _ => None,
            })
            .collect(),
        "result" => {
            let failed = v["is_error"] == true;
            let text = v["result"].as_str().unwrap_or("Claude si e' interrotto");
            vec![Event::End(failed.then(|| text.to_string()))]
        }
        _ => Vec::new(),
    }
}

/// Regole della sessione del telefono: gli strumenti che leggono e navigano passano, un sito
/// nuovo e ogni invio o cancellazione chiedono sempre alla persona (una regola `ask` vale in
/// ogni modalita'), e gli strumenti propri di Claude Code non ci sono.
fn phone_settings() -> Value {
    let names = |ask: bool| -> Vec<String> {
        TOOLS
            .iter()
            .filter(|t| t.ask == ask)
            .map(|t| full_name(t.name))
            .collect()
    };
    json!({
        "permissions": {
            "allow": names(false), "ask": names(true), "deny": BUILT_IN,
            "defaultMode": "default",
            "disableBypassPermissionsMode": "disable", "disableAutoMode": "disable",
        },
        "disableAutoMode": "disable",
        "enabledMcpjsonServers": [agent_link::SERVER],
        "allowedMcpServers": [{"serverName": agent_link::SERVER}],
        "disableClaudeAiConnectors": true,
        "disableAllHooks": true,
        "disableBundledSkills": true,
        "autoMemoryEnabled": false,
    })
}

impl BrowserApp {
    fn claude_dir(&self) -> PathBuf {
        self.paths.root().join("claude")
    }

    /// File di blocco di questa finestra: ogni finestra comanda le proprie pagine.
    fn claude_lock(&self) -> PathBuf {
        self.claude_dir()
            .join(format!("finestra-{}.lock", std::process::id()))
    }

    /// Il canale si apre solo quando serve: al primo uso del pannello o del telefono.
    pub(crate) fn claude_listen(&mut self) -> bool {
        if self.claude.listening {
            return true;
        }
        let dir = self.claude_dir();
        let _ = std::fs::create_dir_all(&dir);
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            // file di finestre chiuse senza preavviso
            let name = e.file_name().to_string_lossy().into_owned();
            let pid = name
                .strip_prefix("finestra-")
                .and_then(|n| n.split('.').next()?.parse::<u32>().ok());
            if pid.is_some_and(|p| !crate::single_instance::process_alive(p)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
        let from = &[Source::Panel, Source::Phone];
        match agent_link::listen(&self.claude_lock(), from, self.agent_door()) {
            Ok(()) => self.claude.listening = true,
            Err(e) => {
                tracing::warn!("claude: canale non aperto: {e}");
                self.claude_say(
                    Who::Error,
                    "Non riesco ad aprire il collegamento con Claude.",
                );
            }
        }
        self.claude.listening
    }

    /// Le richieste dei ponti passano al filo della finestra.
    fn agent_door(&self) -> impl Fn(agent_link::Request) + Send + Sync + 'static {
        let done = std::sync::Mutex::new(self.answer());
        move |r| {
            if let Ok(f) = done.lock() {
                f(Box::new(move |app: &mut Self| app.agent_submit(r)));
            }
        }
    }

    // ---- app Claude e Claude Code ---------------------------------------------------------

    /// All'avvio: se il collegamento e' acceso si ascolta subito, e si rimette cio' che manca (un
    /// aggiornamento dell'app Claude puo' riscrivere la sua configurazione).
    pub(super) fn claude_apps_start(&mut self) {
        let s = &self.feat.settings;
        let on = s.claude && s.claude_apps && !crate::is_selftest();
        if !on || crate::is_secondary_window() || !self.claude_apps_listen() {
            return;
        }
        self.shell.claude.apps_on = true;
        let lock = self.claude_apps_lock();
        self.later(
            "claude-app",
            move || Places::real().map(|p| p.repair(&lock)),
            |app, list| app.shell.claude.apps = list.unwrap_or_default(),
        );
    }

    /// Le finestre aggiuntive non ascoltano: comanda sempre quella principale.
    fn claude_apps_lock(&self) -> PathBuf {
        self.claude_dir().join("app.lock")
    }

    fn claude_apps_listen(&mut self) -> bool {
        if self.claude.apps_listening {
            return true;
        }
        let _ = std::fs::create_dir_all(self.claude_dir());
        let lock = self.claude_apps_lock();
        match agent_link::listen(&lock, &[Source::Apps], self.agent_door()) {
            Ok(()) => self.claude.apps_listening = true,
            Err(e) => {
                tracing::warn!("app claude: canale non aperto: {e}");
                self.shell.notice = Some("Non riesco ad aprire il collegamento con Claude.".into());
            }
        }
        self.claude.apps_listening
    }

    fn claude_apps_set(&mut self, on: bool) {
        if self.shell.claude.apps_busy {
            return;
        }
        if on && crate::is_secondary_window() {
            self.shell.notice = Some("Collega Claude dalla finestra principale di Chrust.".into());
            return;
        }
        if on && !self.claude_apps_listen() {
            return;
        }
        let lock = self.claude_apps_lock();
        if self.feat.settings.claude_apps != on {
            self.feat.settings.claude_apps = on;
            self.feat.save();
        }
        if !on {
            self.agent_forget_apps();
        }
        self.shell.claude.apps_on = on;
        self.shell.claude.apps_busy = true;
        let Some(places) = self.claude_places() else {
            self.shell.claude.apps_busy = false;
            return;
        };
        self.later(
            "claude-app",
            move || {
                if on {
                    places.connect(&lock)
                } else {
                    places.disconnect()
                }
            },
            |app, list| {
                app.shell.claude.apps_busy = false;
                app.shell.claude.apps = list;
            },
        );
    }

    fn claude_places(&self) -> Option<Places> {
        if crate::is_selftest() {
            // mai le configurazioni vere della persona
            return Some(Places::under(&self.paths.root().join("finte")));
        }
        Places::real()
    }

    /// Stato mostrato nel pannello, senza cambiare niente.
    fn claude_apps_look(&mut self) {
        self.shell.claude.apps_on = self.feat.settings.claude_apps;
        let lock = self.claude_apps_lock();
        if self.shell.claude.apps_busy {
            return;
        }
        if let Some(places) = self.claude_places() {
            self.later(
                "claude-app",
                move || places.look(&claude_apps::entry(&lock)),
                |app, list| app.shell.claude.apps = list,
            );
        }
    }

    fn claude_say(&mut self, who: Who, text: &str) {
        self.shell.claude.messages.push((who, text.to_string()));
        // la conversazione completa ce l'ha Claude Code: qui resta l'ultima parte
        let n = self.shell.claude.messages.len();
        if n > 200 {
            self.shell.claude.messages.drain(..n - 200);
        }
    }

    pub(super) fn claude_sites_changed(&mut self) {
        self.shell.claude.sites = self.agent_sites();
    }

    // ---- comandi --------------------------------------------------------------------------

    pub(super) fn claude_command(&mut self, name: &str, arg: &str) {
        match name {
            "claude_toggle" => {
                if self.shell.claude_shown() {
                    self.shell.sidebar_open = false;
                } else {
                    self.shell.show_claude();
                    self.claude_opened();
                }
            }
            "claude_check" => self.claude_check(),
            "claude_apps" => self.claude_apps_set(arg == "on"),
            "claude_send" => self.claude_send(arg),
            "claude_stop" => self.agent_command("agent_stop", ""),
            "claude_new" => {
                self.claude_close();
                self.claude.session = None;
                self.agent_forget_reads();
                self.shell.claude.messages.clear();
                self.shell.claude.draft.clear();
            }
            "claude_model" => {
                self.feat.settings.claude_model = arg.to_string();
                self.feat.save();
                self.shell.claude.model = arg.to_string();
                // la conversazione continua con il modello nuovo
                self.claude_close();
            }
            "claude_guide" => {
                self.open_url(GUIDE, false);
            }
            "claude_login" => self.claude_console(&["auth", "login"]),
            "claude_phone" => self.claude_phone(),
            "claude_phone_stop" => self.claude_phone_stop(),
            _ => {}
        }
    }

    /// Il pannello si e' aperto: programma e accesso si controllano senza fermare la finestra.
    pub(super) fn claude_opened(&mut self) {
        self.shell.claude.model = self.feat.settings.claude_model.clone();
        self.claude_sites_changed();
        self.claude_apps_look();
        if self.shell.claude.ready != Ready::Yes {
            self.claude_check();
        }
    }

    fn claude_check(&mut self) {
        self.shell.claude.ready = Ready::Checking;
        self.later(
            "claude-controllo",
            || {
                let p = find_program();
                let inside = p.as_ref().is_some_and(signed_in);
                (p, inside)
            },
            |app, (p, inside)| {
                app.shell.claude.ready = match (&p, inside) {
                    (None, _) => Ready::Missing,
                    (_, false) => Ready::Login,
                    _ => Ready::Yes,
                };
                app.claude.exe = p;
            },
        );
    }

    /// Terminale visibile: accesso e fiducia nella cartella li conferma la persona.
    fn claude_console(&mut self, args: &[&str]) {
        let Some(p) = self.claude.exe.clone() else {
            self.claude_check();
            return;
        };
        let r = p.command().args(args).creation_flags(NEW_CONSOLE).spawn();
        if let Err(e) = r {
            self.claude_say(Who::Error, &format!("Claude Code non si apre: {e}"));
        }
    }

    // ---- chat -----------------------------------------------------------------------------

    fn claude_send(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() || self.shell.claude.busy || self.shell.claude.ready != Ready::Yes {
            return;
        }
        self.claude_say(Who::You, text);
        self.agent_resume();
        if self.claude.child.is_none()
            && let Err(e) = self.claude_spawn()
        {
            self.claude_say(Who::Error, &format!("Claude Code non parte: {e}"));
            return;
        }
        let here = self.claude_context();
        let m = json!({"type": "user", "message": {"role": "user", "content": [
            {"type": "text", "text": here}, {"type": "text", "text": text}]}});
        let sent = match &mut self.claude.child {
            Some((_, input)) => writeln!(input, "{m}").and_then(|()| input.flush()),
            None => return,
        };
        match sent {
            Ok(()) => {
                self.shell.claude.busy = true;
                self.shell.claude.draft.clear();
                self.claude.last_used = Some(Instant::now());
            }
            Err(e) => {
                self.claude_close();
                self.claude_say(Who::Error, &format!("Claude non riceve il messaggio: {e}"));
            }
        }
    }

    /// Che cosa guarda la persona. Questo testo entra nel suo messaggio: mai titoli o indirizzi,
    /// che li sceglie il sito e il modello leggerebbe come parole di lei.
    fn claude_context(&self) -> String {
        let list = self.agent_active_line();
        format!("[Da Chrust, non dalla persona: scheda in uso {list}]")
    }

    fn claude_spawn(&mut self) -> std::io::Result<()> {
        let missing = || std::io::Error::other("Claude Code non trovato");
        let p = self.claude.exe.clone().ok_or_else(missing)?;
        if !self.claude_listen() {
            return Err(std::io::Error::other("collegamento non disponibile"));
        }
        let dir = self.claude_dir().join("pannello");
        std::fs::create_dir_all(&dir)?;
        let config = self
            .claude_dir()
            .join(format!("finestra-{}.json", std::process::id()));
        let exe = std::env::current_exe()?;
        let mcp = agent_link::mcp_config(&exe, Source::Panel, &self.claude_lock());
        common::fsutil::write_atomic(&config, mcp.to_string().as_bytes())?;
        let rules = self.claude_dir().join("regole.txt");
        common::fsutil::write_atomic(&rules, agent_link::RULES.as_bytes())?;
        let allowed: Vec<String> = TOOLS.iter().map(|t| full_name(t.name)).collect();
        let mut cmd = p.command();
        cmd.current_dir(&dir)
            .args(["-p", "--input-format", "stream-json"])
            .args(["--output-format", "stream-json", "--verbose"])
            .arg("--include-partial-messages")
            // nessuno strumento proprio, nessuna impostazione, regola o estensione dell'utente
            .args(["--tools", "", "--restricted", "--disable-slash-commands"])
            .args(["--strict-mcp-config", "--mcp-config"])
            .arg(&config)
            .args(["--permission-mode", "dontAsk", "--allowedTools"])
            .arg(allowed.join(","))
            // da file: un `claude.cmd` di npm non accetta argomenti su piu' righe
            .arg("--system-prompt-file")
            .arg(&rules);
        if !self.feat.settings.claude_model.is_empty() {
            cmd.args(["--model", &self.feat.settings.claude_model]);
        }
        if let Some(s) = &self.claude.session {
            cmd.args(["--resume", s]);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(NO_WINDOW)
            .spawn()?;
        let (Some(input), Some(output), Some(errors)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(std::io::Error::other("nessun canale"));
        };
        self.claude.run += 1;
        let run = self.claude.run;
        let errors = std::thread::spawn(move || {
            let mut s = Vec::new();
            let _ = errors.take(8 * 1024).read_to_end(&mut s);
            String::from_utf8_lossy(&s).trim().to_string()
        });
        let answer = self.answer();
        std::thread::Builder::new()
            .name("claude-lettura".into())
            .spawn(move || {
                let send = |e: Event| {
                    answer(Box::new(move |app: &mut Self| app.claude_event(run, e)));
                };
                for line in BufReader::new(output).lines() {
                    let Ok(line) = line else { break };
                    parse(&line).into_iter().for_each(&send);
                }
                send(Event::Closed(errors.join().unwrap_or_default()));
            })?;
        self.claude.child = Some((child, input));
        Ok(())
    }

    fn claude_event(&mut self, run: u64, e: Event) {
        if run != self.claude.run {
            return;
        }
        self.claude.last_used = Some(Instant::now());
        match e {
            Event::Session(s) => self.claude.session = Some(s),
            Event::Delta(t) => self.shell.claude.draft.push_str(&t),
            Event::Text(t) => {
                self.shell.claude.draft.clear();
                self.claude_say(Who::Claude, t.trim());
            }
            Event::Step(t) => self.claude_say(Who::Step, &t),
            Event::NeedsLogin => {
                self.claude_close();
                self.shell.claude.ready = Ready::Login;
            }
            Event::End(error) => {
                self.shell.claude.busy = false;
                self.shell.claude.draft.clear();
                let stopped = self.claude.stopping.take().is_some();
                if let Some(t) = error.filter(|_| !stopped) {
                    self.claude_say(Who::Error, &t);
                }
            }
            Event::Closed(errors) => {
                let busy = std::mem::take(&mut self.shell.claude.busy);
                let stopped = self.claude.stopping.take().is_some();
                self.claude_close();
                if busy && !stopped {
                    tracing::warn!("claude chiuso a meta': {errors}");
                    let last = errors.lines().last().unwrap_or("").to_string();
                    self.claude_say(Who::Error, &format!("Claude si e' chiuso. {last}"));
                    // una conversazione che non riparte non deve bloccare le prossime
                    self.claude.session = None;
                    self.agent_forget_reads();
                }
            }
        }
    }

    pub(super) fn claude_stop(&mut self) {
        if !self.shell.claude.busy || self.claude.stopping.is_some() {
            return;
        }
        self.claude.stopping = Some(Instant::now());
        self.claude_say(Who::Step, "Fermato");
        let stop = json!({"type": "control_request", "request_id": common::new_uid(),
                          "request": {"subtype": "interrupt"}});
        if let Some((_, input)) = &mut self.claude.child {
            let _ = writeln!(input, "{stop}").and_then(|()| input.flush());
        }
        self.ctx.request_repaint_after(STOP_WAIT);
    }

    fn claude_close(&mut self) {
        // le righe ancora in arrivo sono di un processo chiuso
        self.claude.run += 1;
        self.claude.stopping = None;
        self.shell.claude.busy = false;
        self.shell.claude.draft.clear();
        if let Some((mut child, input)) = self.claude.child.take() {
            drop(input);
            std::thread::spawn(move || kill_tree(&mut child));
        }
    }

    /// Ogni passaggio della finestra (e ogni pochi secondi quando e' ferma).
    pub(super) fn claude_tick(&mut self) {
        if self
            .claude
            .stopping
            .is_some_and(|t| t.elapsed() >= STOP_WAIT)
        {
            self.claude_close();
        }
        if self.claude.child.is_some()
            && !self.shell.claude.busy
            && self.claude.last_used.is_some_and(|t| t.elapsed() > IDLE)
        {
            self.claude_close();
        }
        if let Some(c) = &mut self.claude.phone
            && !matches!(c.try_wait(), Ok(None))
        {
            self.claude.phone = None;
            self.agent_forget_phone();
            self.shell.claude.phone = false;
        }
    }

    /// Chrust si chiude.
    pub(super) fn claude_quit(&mut self) {
        self.agent_stop();
        for mut c in self
            .claude
            .child
            .take()
            .map(|(c, _)| c)
            .into_iter()
            .chain(self.claude.phone.take())
        {
            kill_tree(&mut c);
        }
        if self.claude.apps_listening {
            let _ = std::fs::remove_file(self.claude_apps_lock());
        }
        if self.claude.listening {
            let _ = std::fs::remove_file(self.claude_lock());
            let config = self.claude_lock().with_extension("json");
            let _ = std::fs::remove_file(config);
        }
    }

    // ---- telefono -------------------------------------------------------------------------

    /// Cartella e regole della sessione che il telefono comanda. La cartella e' nuova per Claude
    /// Code: la prima volta chiede nel terminale se fidarsi, e risponde la persona.
    fn phone_files(&self) -> std::io::Result<(PathBuf, PathBuf)> {
        let dir = self.claude_dir().join("telefono");
        std::fs::create_dir_all(&dir)?;
        let exe = std::env::current_exe()?;
        let mcp = agent_link::mcp_config(&exe, Source::Phone, &self.claude_lock());
        let write = |p: &Path, text: &str| common::fsutil::write_atomic(p, text.as_bytes());
        write(&dir.join(".mcp.json"), &format!("{mcp:#}"))?;
        write(&dir.join("CLAUDE.md"), agent_link::RULES)?;
        let rules = self.claude_dir().join("telefono.json");
        write(&rules, &format!("{:#}", phone_settings()))?;
        Ok((dir, rules))
    }

    fn claude_phone(&mut self) {
        if self.claude.phone.is_some() {
            return;
        }
        let Some(p) = self.claude.exe.clone() else {
            self.claude_check();
            return;
        };
        if !self.claude_listen() {
            return;
        }
        let started = self.phone_files().and_then(|(dir, rules)| {
            p.command()
                .current_dir(dir)
                .args(["remote-control", "--name", "Chrust", "--spawn", "same-dir"])
                .args(["--permission-mode", "default", "--settings"])
                .arg(rules)
                .creation_flags(NEW_CONSOLE)
                .spawn()
        });
        match started {
            Ok(c) => {
                self.claude.phone = Some(c);
                self.shell.claude.phone = true;
            }
            Err(e) => self.claude_say(Who::Error, &format!("Il telefono non si collega: {e}")),
        }
    }

    fn claude_phone_stop(&mut self) {
        if let Some(mut c) = self.claude.phone.take() {
            std::thread::spawn(move || kill_tree(&mut c));
        }
        self.shell.claude.phone = false;
        self.agent_forget_phone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_stream_of_claude_code() {
        // formato visto dal vivo con la versione 2.1.351
        let one = |l: &str| parse(l).into_iter().next();
        assert_eq!(
            one(r#"{"type":"system","subtype":"init","session_id":"abc","tools":[]}"#),
            Some(Event::Session("abc".into()))
        );
        assert_eq!(
            one(r#"{"type":"stream_event","event":{"delta":{"type":"text_delta","text":"Ci"}}}"#),
            Some(Event::Delta("Ci".into()))
        );
        assert_eq!(
            one(r#"{"type":"assistant","error":"authentication_failed","message":{"content":[]}}"#),
            Some(Event::NeedsLogin)
        );
        let l = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Guardo."},
            {"type":"tool_use","name":"mcp__chrust__open_url","input":{"url":"https://a.b/"}}]}}"#;
        assert_eq!(
            parse(l),
            [
                Event::Text("Guardo.".into()),
                Event::Step("Apre https://a.b/".into())
            ]
        );
        assert_eq!(
            one(r#"{"type":"result","subtype":"success","is_error":true,"result":"limite"}"#),
            Some(Event::End(Some("limite".into())))
        );
        assert_eq!(
            one(r#"{"type":"result","is_error":false,"result":"ok"}"#),
            Some(Event::End(None))
        );
        assert!(parse("non json").is_empty());
        assert!(parse(r#"{"type":"assistant","parent_tool_use_id":"x","message":{"content":[{"type":"text","text":"z"}]}}"#).is_empty());
    }

    #[test]
    fn the_phone_session_has_only_the_browser_and_asks_for_risky_things() {
        let p = &phone_settings()["permissions"];
        let has = |list: &str, name: &str| p[list].as_array().unwrap().iter().any(|x| x == name);
        for t in TOOLS {
            assert_eq!(has("ask", &full_name(t.name)), t.ask, "{}", t.name);
            assert_eq!(has("allow", &full_name(t.name)), !t.ask, "{}", t.name);
        }
        for t in [
            "Bash",
            "PowerShell",
            "Write",
            "Edit",
            "Read",
            "WebFetch",
            "SendMessage",
        ] {
            assert!(has("deny", t));
        }
        // senza questi la persona non potrebbe rispondere e gli strumenti non si caricherebbero
        assert!(!has("deny", "AskUserQuestion") && !has("deny", "ToolSearch"));
        assert_eq!(p["defaultMode"], "default");
    }
}
