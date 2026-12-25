//! Collega Chrust all'app Claude e al Claude Code che la persona usa per altro.
//!
//! Si aggiunge una voce `chrust` tra i server MCP: nel file di configurazione dell'app Claude
//! (chat e scheda Code) e, con il comando ufficiale `claude mcp`, in quella personale di Claude
//! Code (terminale, VS Code, scheda Code). La voce avvia solo il ponte (`agent_link`) e non
//! contiene chiavi: siti e conferme li decide sempre Chrust. Il resto dei file non si tocca.

use crate::agent_link::{Answer, SERVER, Source, mcp_config};
use crate::app::claude::{Program, find_program};
use serde_json::{Value, json};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;

const NO_WINDOW: u32 = 0x0800_0000;
const FILE: &str = "claude_desktop_config.json";
/// Lo lascia l'app Claude dove teneva i suoi dati, quando li sposta.
const MOVED: &str = ".user-data-left.";

/// Un programma di Claude trovato: (nome, collegato oppure perche' no).
pub type Found = (String, Result<bool, String>);

/// Dove Claude tiene le sue configurazioni.
pub struct Places {
    /// Cartelle dei dati dell'app Claude che esistono.
    desktop: Vec<PathBuf>,
    code: Option<Program>,
    /// Configurazione personale di Claude Code.
    code_file: PathBuf,
    /// Solo nelle prove: cartella di configurazione da passare a Claude Code.
    code_dir: Option<PathBuf>,
}

/// La voce da aggiungere: avvia questo Chrust come ponte verso il file di blocco `lock`.
pub fn entry(lock: &Path) -> Value {
    let exe = std::env::current_exe().unwrap_or_default();
    mcp_config(&exe, Source::Apps, lock)["mcpServers"][SERVER].take()
}

fn subdirs(dir: &Path, prefix: &str) -> Vec<PathBuf> {
    let list = std::fs::read_dir(dir).into_iter().flatten().flatten();
    list.filter(|e| {
        let name = e.file_name().to_string_lossy().to_lowercase();
        name.starts_with(prefix) && e.path().is_dir()
    })
    .map(|e| e.path())
    .collect()
}

/// Cartelle dei dati dell'app Claude, dalla disposizione piu' recente. Quella nuova
/// (`Claude-Data`) vince: nelle altre l'app non guarda piu'.
fn desktop_dirs(local: &Path, roaming: &Path) -> Vec<PathBuf> {
    let new = subdirs(&local.join("Claude-Data"), "claude_");
    if !new.is_empty() {
        return new;
    }
    let packaged = subdirs(&local.join("Packages"), "claude_");
    packaged
        .into_iter()
        .map(|p| p.join("LocalCache\\Roaming\\Claude"))
        .chain([roaming.join("Claude")])
        .filter(|d| d.is_dir() && !left(d))
        .collect()
}

fn left(dir: &Path) -> bool {
    let list = std::fs::read_dir(dir).into_iter().flatten().flatten();
    list.into_iter()
        .any(|e| e.file_name().to_string_lossy().starts_with(MOVED))
}

fn read(file: &Path) -> Result<Value, String> {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!({})),
        Err(e) => return Err(format!("configurazione non leggibile ({e})")),
    };
    let text = text.trim_start_matches('\u{FEFF}');
    if text.trim().is_empty() {
        return Ok(json!({}));
    }
    // un file che non si capisce non si riscrive: si perderebbe cio' che contiene
    let v: Value = serde_json::from_str(text)
        .map_err(|_| "la sua configurazione contiene un errore".to_string())?;
    let servers = &v["mcpServers"];
    if !v.is_object() || !(servers.is_null() || servers.is_object()) {
        return Err("la sua configurazione ha una forma sconosciuta".into());
    }
    Ok(v)
}

/// Mette (`Some`) o toglie (`None`) la voce, lasciando il resto com'e'.
fn change(file: &Path, new: Option<&Value>) -> Result<(), String> {
    let mut v = read(file)?;
    let now = v["mcpServers"].get(SERVER);
    if now == new {
        return Ok(());
    }
    match new {
        Some(e) => v["mcpServers"][SERVER] = e.clone(),
        None => {
            if let Some(m) = v["mcpServers"].as_object_mut() {
                m.remove(SERVER);
            }
        }
    }
    common::fsutil::write_atomic(file, format!("{v:#}\n").as_bytes())
        .map_err(|e| format!("configurazione non scrivibile ({e})"))
}

/// La voce scritta da Claude Code ha campi in piu' (`env`): contano programma e argomenti.
fn same(have: &Value, want: &Value) -> bool {
    have["command"] == want["command"] && have["args"] == want["args"]
}

impl Places {
    /// Le configurazioni vere; mai durante le prove.
    pub fn real() -> Option<Self> {
        if crate::is_selftest() {
            return None;
        }
        let dir = |k: &str| {
            std::env::var_os(k)
                .map(PathBuf::from)
                .filter(|d| d.is_absolute())
        };
        let home = dir("USERPROFILE")?;
        Some(Self {
            desktop: desktop_dirs(&dir("LOCALAPPDATA")?, &dir("APPDATA")?),
            code: find_program(),
            code_file: dir("CLAUDE_CONFIG_DIR")
                .unwrap_or(home)
                .join(".claude.json"),
            code_dir: None,
        })
    }

    /// Per le prove: configurazioni finte dentro `root`.
    pub fn under(root: &Path) -> Self {
        let desktop = root.join("app");
        let code = root.join("code");
        for d in [&desktop, &code] {
            let _ = std::fs::create_dir_all(d);
        }
        Self {
            desktop: vec![desktop],
            code: find_program(),
            code_file: code.join(".claude.json"),
            code_dir: Some(code),
        }
    }

    pub fn connect(&self, lock: &Path) -> Vec<Found> {
        let e = entry(lock);
        self.each(
            |f| change(f, Some(&e)),
            |p| {
                if self.code_has(&e) {
                    return Ok(());
                }
                // una voce vecchia (altro percorso) va tolta: `add` non sostituisce
                let _ = self.run(p, &["remove", SERVER, "--scope", "user"]);
                let mut args = vec!["add", "--scope", "user", SERVER, "--"];
                args.extend(e["command"].as_str());
                args.extend(
                    e["args"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str),
                );
                self.run(p, &args).map(|_| ())
            },
        );
        self.look(&e)
    }

    /// All'avvio di Chrust: rimette le voci mancanti. Una copia avviata da un'altra cartella non
    /// si sostituisce a quella registrata, finche' questa esiste.
    pub fn repair(&self, lock: &Path) -> Vec<Found> {
        let other = self
            .desktop
            .iter()
            .map(|d| d.join(FILE))
            .chain([self.code_file.clone()])
            .filter_map(|f| {
                let v = read(&f).ok()?;
                Some(PathBuf::from(v["mcpServers"][SERVER]["command"].as_str()?))
            })
            .any(|exe| exe.is_file());
        if crate::install::is_running_installed() || !other {
            self.connect(lock)
        } else {
            self.look(&entry(lock))
        }
    }

    pub fn disconnect(&self) -> Vec<Found> {
        self.each(
            |f| change(f, None),
            |p| {
                let has = !read(&self.code_file)?["mcpServers"][SERVER].is_null();
                if has {
                    self.run(p, &["remove", SERVER, "--scope", "user"])?;
                }
                Ok(())
            },
        );
        self.look(&Value::Null)
    }

    /// Che cosa c'e' sul PC, e se punta a questo Chrust.
    pub fn look(&self, want: &Value) -> Vec<Found> {
        let state = |file: &Path| read(file).map(|v| same(&v["mcpServers"][SERVER], want));
        let app = self.desktop.iter().map(|d| state(&d.join(FILE)));
        // piu' cartelle solo con piu' app Claude: contano come una
        let app = app.reduce(|a, b| Ok(a? && b?));
        let code = self.code.as_ref().map(|_| state(&self.code_file));
        [("App Claude", app), ("Claude Code", code)]
            .into_iter()
            .map(|(name, s)| {
                let s = s.unwrap_or_else(|| Err("non trovato su questo PC".into()));
                (name.to_string(), s)
            })
            .collect()
    }

    fn each(
        &self,
        file: impl Fn(&Path) -> Result<(), String>,
        code: impl Fn(&Program) -> Result<(), String>,
    ) {
        for d in &self.desktop {
            if let Err(e) = file(&d.join(FILE)) {
                tracing::warn!("app Claude: {e}");
            }
        }
        if let Some(p) = &self.code
            && let Err(e) = code(p)
        {
            tracing::warn!("Claude Code: {e}");
        }
    }

    fn code_has(&self, want: &Value) -> bool {
        read(&self.code_file).is_ok_and(|v| same(&v["mcpServers"][SERVER], want))
    }

    fn run(&self, p: &Program, args: &[&str]) -> Answer {
        let mut c = p.plain();
        if let Some(d) = &self.code_dir {
            c.env("CLAUDE_CONFIG_DIR", d);
        }
        let out = c
            .arg("mcp")
            .args(args)
            .current_dir(common::sys::system_dir())
            .stdin(Stdio::null())
            .creation_flags(NO_WINDOW)
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(String::new())
        } else {
            // il motivo sta in fondo
            let e = String::from_utf8_lossy(&out.stderr);
            Err(e
                .trim()
                .lines()
                .last()
                .unwrap_or("")
                .chars()
                .take(300)
                .collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("chrust-app-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn finds_where_the_claude_app_keeps_its_settings() {
        let d = temp("dove");
        let (local, roaming) = (d.join("L"), d.join("R"));
        assert!(desktop_dirs(&local, &roaming).is_empty());
        let classic = roaming.join("Claude");
        std::fs::create_dir_all(&classic).unwrap();
        assert_eq!(
            desktop_dirs(&local, &roaming),
            std::slice::from_ref(&classic)
        );
        let packed = local.join("Packages\\Claude_x\\LocalCache\\Roaming\\Claude");
        std::fs::create_dir_all(&packed).unwrap();
        assert_eq!(
            desktop_dirs(&local, &roaming),
            [packed.clone(), classic.clone()]
        );
        // dati spostati: dove c'e' il segno l'app non guarda piu'
        std::fs::write(classic.join(".user-data-left.claude_x"), "").unwrap();
        assert_eq!(desktop_dirs(&local, &roaming), [packed]);
        let new = local.join("Claude-Data\\claude_x");
        std::fs::create_dir_all(&new).unwrap();
        assert_eq!(desktop_dirs(&local, &roaming), [new]);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn only_our_entry_changes() {
        let d = temp("voce");
        let f = d.join(FILE);
        let want = entry(Path::new("C:\\a b\\app.lock"));
        assert_eq!(
            want["args"],
            json!(["--agent-bridge", "app", "C:\\a b\\app.lock"])
        );
        // file assente
        change(&f, Some(&want)).unwrap();
        assert!(same(&read(&f).unwrap()["mcpServers"][SERVER], &want));
        // il resto resta, anche con il BOM
        let old =
            json!({"preferences": {"x": [1, 2.5]}, "mcpServers": {"altro": {"command": "y"}}});
        std::fs::write(&f, format!("\u{FEFF}{old}")).unwrap();
        change(&f, Some(&want)).unwrap();
        change(&f, Some(&want)).unwrap();
        let v = read(&f).unwrap();
        assert_eq!(v["preferences"], old["preferences"]);
        assert_eq!(v["mcpServers"]["altro"], old["mcpServers"]["altro"]);
        change(&f, None).unwrap();
        assert_eq!(read(&f).unwrap(), old);
        // cio' che non si capisce non si riscrive
        for bad in ["{\"a\": 1,", "[1]", "{\"mcpServers\": 3}"] {
            std::fs::write(&f, bad).unwrap();
            assert!(change(&f, Some(&want)).is_err());
            assert_eq!(std::fs::read_to_string(&f).unwrap(), bad);
        }
        let _ = std::fs::remove_dir_all(d);
    }
}
