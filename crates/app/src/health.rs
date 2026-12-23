//! Autodiagnosi e riparazione.
//!
//! Prima che Chrust apra i suoi file, `at_start` li controlla: quelli rovinati si mettono da parte
//! in `backup\riparazioni\<data>` (mai cancellati) e al loro posto torna l'ultima copia buona
//! (`backup\buona`), cio' che si riesce a leggere, oppure un file nuovo. Le copie buone si fanno
//! da sole, al massimo una volta al giorno, quando un avvio e' andato bene.

use common::paths::AppPaths;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// Come si riconosce un file sano.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Settings,
    Toml,
    JsonList,
    Json,
    Protected,
}

struct Item {
    file: &'static str,
    name: &'static str,
    shape: Shape,
    /// Che cosa succede se non c'e' una copia buona.
    otherwise: &'static str,
    /// Se ne tiene una copia buona.
    keep: bool,
}

const fn item(
    file: &'static str,
    name: &'static str,
    shape: Shape,
    otherwise: &'static str,
    keep: bool,
) -> Item {
    Item {
        file,
        name,
        shape,
        otherwise,
        keep,
    }
}

const ITEMS: [Item; 12] = [
    item(
        "settings.toml",
        "Impostazioni",
        Shape::Settings,
        "riparte da quelle iniziali",
        true,
    ),
    item(
        "theme.toml",
        "Tema",
        Shape::Toml,
        "riparte da quello di Chrust",
        true,
    ),
    item(
        "session.json",
        "Schede aperte",
        Shape::Json,
        "riparte senza schede: cercale nella macchina del tempo",
        false,
    ),
    item(
        "rules.json",
        "Regole automatiche",
        Shape::JsonList,
        "riparte senza regole",
        true,
    ),
    item(
        "extensions.json",
        "Elenco delle estensioni",
        Shape::JsonList,
        "le estensioni vanno aggiunte di nuovo",
        true,
    ),
    item(
        "apps.json",
        "Siti come app",
        Shape::JsonList,
        "le app vanno create di nuovo",
        true,
    ),
    item(
        "sites.json",
        "Durata dei siti usa e getta",
        Shape::JsonList,
        "le durate vanno scelte di nuovo",
        true,
    ),
    item(
        "sync_state.json",
        "Stato della sincronizzazione",
        Shape::Json,
        "alla prossima sincronizzazione valgono i dati degli altri PC",
        false,
    ),
    item(
        "procedure.bin",
        "Procedure registrate",
        Shape::Protected,
        "vanno registrate di nuovo",
        true,
    ),
    item(
        "siti.bin",
        "Domini per lo scudo anti-truffa",
        Shape::Protected,
        "si rifanno da soli sbloccando l'archivio",
        false,
    ),
    item(
        "vault.key",
        "Sblocco dell'archivio con Windows Hello",
        Shape::Protected,
        "usa la password principale e riattivalo",
        false,
    ),
    item(
        "sync.key",
        "Chiave della sincronizzazione",
        Shape::Protected,
        "riattiva la sincronizzazione con la sua password",
        false,
    ),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Fixed {
    pub what: String,
    pub how: String,
}

/// Riparazioni di questo avvio.
static FIXED: Mutex<Vec<Fixed>> = Mutex::new(Vec::new());

pub fn fixed() -> Vec<Fixed> {
    FIXED.lock().map(|f| f.clone()).unwrap_or_default()
}

fn healthy(shape: Shape, data: &[u8]) -> bool {
    let text = || std::str::from_utf8(data).ok();
    match shape {
        Shape::Settings => text().is_some_and(common::settings::Settings::readable),
        Shape::Toml => text().is_some_and(common::settings::is_toml),
        Shape::JsonList => serde_json::from_slice::<Vec<serde_json::Value>>(data).is_ok(),
        Shape::Json => {
            serde_json::from_slice::<serde_json::Value>(data).is_ok_and(|v| v.is_object())
        }
        Shape::Protected => vault::dpapi::unprotect(data).is_ok(),
    }
}

pub fn good_dir(paths: &AppPaths) -> PathBuf {
    paths.root().join("backup").join("buona")
}

fn repair_flag(paths: &AppPaths) -> PathBuf {
    paths.root().join("ripara.txt")
}

/// Al prossimo avvio si controlla tutto a fondo e si ripara.
pub fn ask_repair(paths: &AppPaths) -> std::io::Result<()> {
    std::fs::write(repair_flag(paths), b"1")
}

/// Data leggibile di una copia.
fn day_of(file: &Path) -> String {
    std::fs::metadata(file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or_else(String::new, |d| crate::app::when(d.as_millis() as i64))
}

/// Cartella delle cose rovinate di questo avvio, creata solo se serve.
struct Aside {
    dir: PathBuf,
}

impl Aside {
    fn new(paths: &AppPaths) -> Self {
        let now = storage::now_ms();
        let name = crate::app::when(now).replace([':', ' '], "-");
        Self {
            dir: paths
                .root()
                .join("backup")
                .join("riparazioni")
                .join(format!("{name}-{}", now % 1000)),
        }
    }

    /// Sposta il file rovinato: resta leggibile a mano. Se non si riesce, lo si copia.
    fn put(&self, file: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let to = self.dir.join(file.file_name().unwrap_or_default());
        std::fs::rename(file, &to).or_else(|_| {
            std::fs::copy(file, &to)?;
            std::fs::remove_file(file)
        })
    }
}

/// Da chiamare una volta, prima di aprire qualunque file del profilo. `rough`: l'ultima volta
/// Chrust si e' interrotto, il database si controlla a fondo.
pub fn at_start(paths: &AppPaths, rough: bool) -> Vec<Fixed> {
    let asked = repair_flag(paths).exists();
    let _ = std::fs::remove_file(repair_flag(paths));
    let aside = Aside::new(paths);
    let mut out = Vec::new();
    for i in &ITEMS {
        if let Some(f) = small_file(paths, i, &aside) {
            tracing::warn!("riparato: {} ({})", f.what, f.how);
            out.push(f);
        }
    }
    out.extend(vault_file(paths, &aside));
    out.extend(database(paths, &aside, rough || asked));
    if let Ok(mut f) = FIXED.lock() {
        f.clone_from(&out);
    }
    out
}

fn small_file(paths: &AppPaths, i: &Item, aside: &Aside) -> Option<Fixed> {
    let path = paths.root().join(i.file);
    let data = match std::fs::read(&path) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        // non si legge adesso (un altro programma lo tiene): non vuol dire rovinato
        Err(_) => return None,
    };
    if healthy(i.shape, &data) {
        return None;
    }
    let fixed = |how: String| {
        Some(Fixed {
            what: i.name.into(),
            how,
        })
    };
    if let Err(e) = aside.put(&path) {
        tracing::error!("{} rovinato e non spostabile: {e}", i.file);
        return fixed(
            "rovinato, ma non si puo' mettere da parte: Chrust usa i valori iniziali".into(),
        );
    }
    // la sincronizzazione non deve scambiare le voci perse per modifiche fatte qui
    let lost: &[&str] = match i.file {
        "settings.toml" => &["set:", "ws:", "identity:"],
        "rules.json" => &["rule:", "rules-order"],
        "theme.toml" => &["theme"],
        _ => &[],
    };
    if !lost.is_empty() {
        crate::app::lost_locally(paths.root(), lost);
    }
    let copy = if i.file == "session.json" {
        paths.root().join("session.bak.json")
    } else {
        good_dir(paths).join(i.file)
    };
    let good = std::fs::read(&copy).ok().filter(|d| healthy(i.shape, d));
    if let Some(d) = good
        && common::fsutil::write_atomic(&path, &d).is_ok()
    {
        return fixed(format!("ripreso dalla copia del {}", day_of(&copy)));
    }
    fixed(i.otherwise.into())
}

/// L'archivio password non si butta mai: se il file e' rovinato torna la sua copia, se anche
/// quella non si legge restano entrambi al loro posto.
fn vault_file(paths: &AppPaths, aside: &Aside) -> Option<Fixed> {
    let main = paths.vault();
    let ok =
        |p: &Path| std::fs::read(p).is_ok_and(|d| vault::container::Header::decode(&d).is_ok());
    if !main.exists() || ok(&main) {
        return None;
    }
    let bak = main.with_extension("bin.bak");
    let how = if ok(&bak) {
        let day = day_of(&bak);
        match aside
            .put(&main)
            .and_then(|()| std::fs::copy(&bak, &main).map(|_| ()))
        {
            Ok(()) => format!("ripreso dalla copia del {day}"),
            Err(_) => "rovinato: si usa la sua copia".into(),
        }
    } else {
        "rovinato insieme alla sua copia: i file restano dove sono, non cancellarli".into()
    };
    Some(Fixed {
        what: "Archivio password".into(),
        how,
    })
}

/// Copie del database, dalla piu' recente.
fn database_copies(paths: &AppPaths) -> Vec<PathBuf> {
    let backup = paths.root().join("backup");
    let mut out = vec![good_dir(paths).join("Chrust.db")];
    for e in std::fs::read_dir(&backup).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("aggiornamento-") {
            out.push(e.path().join("Chrust.db"));
        } else if name.starts_with("Chrust-schema-") {
            out.push(e.path());
        }
    }
    let when = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    out.retain(|p| p.is_file());
    out.sort_by_key(|p| std::cmp::Reverse(when(p)));
    out
}

fn database(paths: &AppPaths, aside: &Aside, deep: bool) -> Option<Fixed> {
    let live = paths.db();
    if !live.exists() || storage::database_ok(&live, deep) {
        return None;
    }
    tracing::warn!("database rovinato: riparazione");
    let fixed = |how: String| {
        Some(Fixed {
            what: "Cronologia, segnalibri e altri dati".into(),
            how,
        })
    };
    let broken = aside.dir.join("Chrust.db");
    if let Err(e) = aside.put(&live) {
        tracing::error!("database rovinato e non spostabile: {e}");
        return fixed("rovinati, ma il file e' in uso: riavvia il PC e riprova".into());
    }
    for s in ["-wal", "-shm"] {
        let side = PathBuf::from(format!("{}{s}", live.display()));
        if side.exists() {
            let _ = aside.put(&side);
        }
    }
    // cio' che si riesce ancora a leggere, a confronto con l'ultima copia buona
    let saved = storage::salvage(&broken, &live).unwrap_or(0);
    let copy = database_copies(paths)
        .into_iter()
        .find(|c| storage::database_ok(c, true));
    let in_copy = copy.as_deref().map_or(0, storage::database_rows);
    if let Some(c) = copy.filter(|_| in_copy > saved * 2) {
        for s in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{s}", live.display()));
        }
        if std::fs::copy(&c, &live).is_ok() {
            return fixed(format!("ripresi dalla copia del {}", day_of(&c)));
        }
    }
    if saved > 0 {
        fixed(format!("recuperate {saved} voci dal file rovinato"))
    } else {
        fixed(
            "illeggibili e senza una copia: si riparte da zero, il file rovinato resta da parte"
                .into(),
        )
    }
}

/// Dopo un avvio riuscito, al massimo una volta al giorno: copia dei file sani.
pub fn remember(paths: &AppPaths) {
    let dir = good_dir(paths);
    let old = |p: &Path, days: u64| {
        std::fs::metadata(p)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_none_or(|e| e > Duration::from_secs(days * 86_400))
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    for i in ITEMS.iter().filter(|i| i.keep) {
        let to = dir.join(i.file);
        match std::fs::read(paths.root().join(i.file)) {
            Ok(d) if old(&to, 1) && healthy(i.shape, &d) => {
                let _ = common::fsutil::write_atomic(&to, &d);
            }
            // tolto dall'utente: non deve tornare con una riparazione
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let _ = std::fs::remove_file(&to);
            }
            _ => {}
        }
    }
    let (live, to) = (paths.db(), dir.join("Chrust.db"));
    let small = std::fs::metadata(&live).is_ok_and(|m| m.len() < 300 * 1024 * 1024);
    if small && old(&to, 7) && storage::database_ok(&live, true) {
        let tmp = dir.join("Chrust.nuova.db");
        let _ = std::fs::remove_file(&tmp);
        if storage::copy_database(&live, &tmp).is_ok() {
            let _ = std::fs::remove_file(&to);
            let _ = std::fs::rename(&tmp, &to);
        }
    }
}

/// Tabelle toccate quando si cancella la cronologia: le istantanee hanno gli stessi indirizzi.
pub const HISTORY: &[&str] = &["history", "timeline"];

/// Ogni copia del database in cui possono restare righe eliminate. Il secondo valore dice se
/// la copia si puo' buttare quando non si riesce a ripulirla: gli originali rovinati messi da
/// parte da una riparazione no, sono li' per essere letti a mano.
fn copies_to_clean(paths: &AppPaths) -> Vec<(PathBuf, bool)> {
    let backup = paths.root().join("backup");
    let mut out: Vec<(PathBuf, bool)> = database_copies(paths)
        .into_iter()
        .map(|p| (p, true))
        .collect();
    let inside = |dir: PathBuf| {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path().join("Chrust.db"))
            .filter(|p| p.is_file())
            .collect::<Vec<_>>()
    };
    for e in std::fs::read_dir(&backup).into_iter().flatten().flatten() {
        // dati sostituiti dal ritorno alla versione precedente
        if e.file_name().to_string_lossy().starts_with("scartati-") {
            let db = e.path().join("Chrust.db");
            if db.is_file() {
                out.push((db, true));
            }
        }
    }
    out.extend(
        inside(backup.join("riparazioni"))
            .into_iter()
            .map(|p| (p, false)),
    );
    out
}

/// Righe eliminate dall'utente in `tables`: non devono restare in nessuna copia, o una
/// riparazione le farebbe tornare. Da chiamare dopo la cancellazione, su un thread.
pub fn forget(paths: &AppPaths, tables: &[&str]) {
    for (copy, disposable) in copies_to_clean(paths) {
        match storage::forget_missing(&copy, &paths.db(), tables) {
            Ok(()) => {}
            // una copia che non si puo' ripulire non resta
            Err(e) if disposable => {
                tracing::warn!("copia del database eliminata: {e}");
                let _ = std::fs::remove_file(&copy);
            }
            Err(e) => tracing::warn!("originale rovinato non ripulito: {e}"),
        }
    }
}

/// Cronologia cancellata (vedi `forget`).
pub fn forget_history(paths: &AppPaths) {
    forget(paths, HISTORY);
}

/// Il file e' appena stato salvato: la sua copia buona lo segue, cosi' cio' che si elimina non
/// torna con una riparazione.
pub fn keep(paths: &AppPaths, file: &str) {
    let Some(i) = ITEMS.iter().find(|i| i.keep && i.file == file) else {
        return;
    };
    let to = good_dir(paths).join(file);
    if let Ok(d) = std::fs::read(paths.root().join(file))
        && healthy(i.shape, &d)
        && std::fs::create_dir_all(good_dir(paths)).is_ok()
    {
        let _ = common::fsutil::write_atomic(&to, &d);
    }
}

// ---- controllo su richiesta ------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Good,
    Warn,
    Bad,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub name: String,
    pub state: State,
    pub text: String,
    /// Si ripara riavviando Chrust.
    pub repair: bool,
}

fn check(name: &str, state: State, text: impl Into<String>, repair: bool) -> Check {
    Check {
        name: name.into(),
        state,
        text: text.into(),
        repair,
    }
}

/// Spazio libero sul disco del profilo.
pub fn free_space(dir: &Path) -> Option<u64> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::PCWSTR;
    let w: Vec<u16> = dir
        .display()
        .to_string()
        .encode_utf16()
        .chain([0])
        .collect();
    let mut free = 0u64;
    // SAFETY: percorso terminato da zero e puntatore di uscita validi per la chiamata.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(w.as_ptr()), Some(&mut free), None, None) }
        .ok()
        .map(|()| free)
}

fn size(b: u64) -> String {
    if b >= 1 << 30 {
        format!("{:.1} GB", b as f64 / f64::from(1 << 30)).replace('.', ",")
    } else {
        format!("{} MB", b >> 20)
    }
}

/// Tutti i controlli (su un thread: il database puo' essere grande). Nessun testo contiene
/// percorsi, indirizzi o nomi: finisce nel rapporto da condividere.
pub fn examine(paths: &AppPaths, filters: usize) -> Vec<Check> {
    let mut out = Vec::new();
    let db = paths.db();
    let bytes = std::fs::metadata(&db).map_or(0, |m| m.len());
    out.push(if storage::database_ok(&db, true) {
        check(
            "Database",
            State::Good,
            format!("integro, {}", size(bytes)),
            false,
        )
    } else {
        check("Database", State::Bad, "danneggiato", true)
    });
    for i in &ITEMS {
        match std::fs::read(paths.root().join(i.file)) {
            Ok(d) if healthy(i.shape, &d) => {
                out.push(check(i.name, State::Good, "a posto", false));
            }
            Ok(_) => out.push(check(i.name, State::Bad, "file rovinato", true)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => out.push(check(i.name, State::Warn, "adesso non si legge", false)),
        }
    }
    let vault = paths.vault();
    let ok =
        |p: &Path| std::fs::read(p).is_ok_and(|d| vault::container::Header::decode(&d).is_ok());
    if vault.exists() {
        let bak = ok(&vault.with_extension("bin.bak"));
        out.push(match (ok(&vault), bak) {
            (true, true) => check(
                "Archivio password",
                State::Good,
                "a posto, con la sua copia",
                false,
            ),
            (true, false) => check("Archivio password", State::Good, "a posto", false),
            (false, true) => check(
                "Archivio password",
                State::Bad,
                "file rovinato, la copia si legge",
                true,
            ),
            (false, false) => check(
                "Archivio password",
                State::Bad,
                "illeggibile: non cancellare i file",
                false,
            ),
        });
    }
    out.push(if filters > 0 {
        check(
            "Filtri",
            State::Good,
            "blocco annunci e tracker pronto",
            false,
        )
    } else {
        check("Filtri", State::Warn, "nessun filtro caricato", false)
    });
    out.push(match engine::runtime_version() {
        Ok(v) => {
            let major: u32 = v
                .split('.')
                .next()
                .and_then(|m| m.parse().ok())
                .unwrap_or(0);
            let state = if major >= 120 {
                State::Good
            } else {
                State::Warn
            };
            let old = if major >= 120 {
                ""
            } else {
                ", vecchio: aggiorna Windows"
            };
            check("WebView2", state, format!("versione {v}{old}"), false)
        }
        Err(_) => check("WebView2", State::Bad, "non trovato", false),
    });
    if let Some(f) = free_space(paths.root()) {
        let (state, note) = match f {
            f if f < 200 << 20 => (State::Bad, ": libera spazio, Chrust potrebbe non salvare"),
            f if f < 1 << 30 => (State::Warn, ": sta finendo"),
            _ => (State::Good, ""),
        };
        out.push(check(
            "Spazio su disco",
            state,
            format!("{} liberi{note}", size(f)),
            false,
        ));
    }
    let probe = paths.root().join("prova-scrittura.tmp");
    let writes = std::fs::write(&probe, b"x").is_ok();
    let _ = std::fs::remove_file(&probe);
    out.push(if writes {
        check("Scrittura dei dati", State::Good, "funziona", false)
    } else {
        check(
            "Scrittura dei dati",
            State::Bad,
            "la cartella dei dati non accetta file",
            false,
        )
    });
    let copy = good_dir(paths).join("Chrust.db");
    out.push(if copy.is_file() {
        check(
            "Copia di sicurezza",
            State::Good,
            format!("del {}", day_of(&copy)),
            false,
        )
    } else {
        check(
            "Copia di sicurezza",
            State::Warn,
            "non ancora fatta: si fa da sola dopo un avvio riuscito",
            false,
        )
    });
    out
}

/// Rapporto da condividere: solo versioni, esiti e interruttori.
pub fn report(checks: &[Check], settings: &common::settings::Settings, ram_gb: u64) -> String {
    let mut out = format!(
        "Rapporto di Chrust {}\nWindows {}\nMemoria {ram_gb} GB\nModalita' sicura: {}\n\nControlli\n",
        env!("CARGO_PKG_VERSION"),
        windows_build(),
        if crate::startup::safe_mode() {
            "si'"
        } else {
            "no"
        },
    );
    for c in checks {
        let s = match c.state {
            State::Good => "bene",
            State::Warn => "attenzione",
            State::Bad => "PROBLEMA",
        };
        out += &format!("- {}: {s}, {}\n", c.name, c.text);
    }
    let done = fixed();
    if !done.is_empty() {
        out += "\nRiparazioni di questo avvio\n";
        for f in done {
            out += &format!("- {}: {}\n", f.what, f.how);
        }
    }
    // solo si'/no: i testi delle impostazioni possono contenere indirizzi e nomi
    out += "\nInterruttori\n";
    if let Some(t) = crate::app::toml_table(settings) {
        for (k, v) in t {
            if let Some(b) = v.as_bool() {
                out += &format!("- {k}: {}\n", if b { "acceso" } else { "spento" });
            }
        }
    }
    out
}

fn windows_build() -> String {
    crate::install::windows_build().unwrap_or_else(|| "sconosciuto".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(name: &str) -> AppPaths {
        let root =
            std::env::temp_dir().join(format!("chrust-salute-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = AppPaths::with_root(root);
        paths.ensure().unwrap();
        paths
    }

    #[test]
    fn broken_files_come_back_from_the_good_copy_and_are_never_lost() {
        let p = profile("file");
        let f = |n: &str| p.root().join(n);
        std::fs::write(f("rules.json"), "[{\"id\":\"a\"}]").unwrap();
        common::settings::Settings::default()
            .save(&p.settings())
            .unwrap();
        remember(&p);
        assert!(at_start(&p, false).is_empty(), "sani: nessuna riparazione");
        for bad in ["", "{", "\0\0\0\0", "[1,"] {
            std::fs::write(f("rules.json"), bad).unwrap();
            std::fs::write(f("settings.toml"), "a = [").unwrap();
            // mai copiato: si riparte dal vuoto
            std::fs::write(f("apps.json"), bad).unwrap();
            let done = at_start(&p, false);
            assert_eq!(done.len(), 3, "{done:?}");
            assert!(
                done.iter()
                    .any(|d| d.what == "Impostazioni" && d.how.starts_with("ripreso"))
            );
            assert_eq!(
                std::fs::read_to_string(f("rules.json")).unwrap(),
                "[{\"id\":\"a\"}]"
            );
            assert!(!f("apps.json").exists());
        }
        // gli originali rovinati sono tutti da parte
        let kept = std::fs::read_dir(f("backup").join("riparazioni"))
            .unwrap()
            .count();
        assert_eq!(kept, 4);
        // tolto dall'utente: la copia buona non lo fa tornare
        std::fs::remove_file(f("rules.json")).unwrap();
        remember(&p);
        assert!(!good_dir(&p).join("rules.json").exists());
        let _ = std::fs::remove_dir_all(p.root());
    }

    #[test]
    fn a_broken_database_is_salvaged_or_restored() {
        let p = profile("db");
        let fill = |n: usize| {
            let mut db = storage::Db::open(&p.db()).unwrap();
            for i in 0..n {
                db.history_visit(
                    &format!("https://s{i}.example/"),
                    "Pagina con un titolo lungo",
                    i as i64,
                )
                .unwrap();
            }
        };
        fill(400);
        remember(&p);
        assert!(at_start(&p, true).is_empty());
        // rovinato in mezzo: si recupera cio' che si legge
        let mut raw = std::fs::read(p.db()).unwrap();
        let n = raw.len();
        for b in &mut raw[n / 2..n / 2 + 9000] {
            *b = 0xAA;
        }
        std::fs::write(p.db(), &raw).unwrap();
        let done = at_start(&p, true);
        assert_eq!(done.len(), 1, "{done:?}");
        let rows = storage::Db::open(&p.db()).unwrap().history_count().unwrap();
        assert!(rows >= 150, "{rows}");
        // illeggibile del tutto: torna la copia buona
        std::fs::write(p.db(), b"non e' un database").unwrap();
        let done = at_start(&p, false);
        assert!(done[0].how.starts_with("ripresi dalla copia"), "{done:?}");
        assert_eq!(
            storage::Db::open(&p.db()).unwrap().history_count().unwrap(),
            400
        );
        // senza copia: si parte comunque
        // cancellata dall'utente: sparisce anche dalle copie
        storage::Db::open(&p.db())
            .unwrap()
            .history_delete_since(0)
            .unwrap();
        forget_history(&p);
        assert_eq!(storage::database_rows(&good_dir(&p).join("Chrust.db")), 0);
        std::fs::write(p.db(), b"").unwrap();
        let _ = std::fs::write(p.db(), [7u8; 5000]);
        let done = at_start(&p, false);
        assert!(done[0].how.contains("da zero"), "{done:?}");
        assert_eq!(
            storage::Db::open(&p.db()).unwrap().history_count().unwrap(),
            0
        );
        let _ = std::fs::remove_dir_all(p.root());
    }

    #[test]
    fn the_report_never_contains_personal_data() {
        let p = profile("rapporto");
        let st = common::settings::Settings {
            startup_url: "https://segreto.example/".into(),
            trusted_sites: vec!["banca-segreta.example".into()],
            download_dir: "C:\\Users\\mario\\Scaricati".into(),
            ..Default::default()
        };
        let text = report(&examine(&p, 1), &st, 16);
        let user = std::env::var("USERNAME").unwrap_or_default().to_lowercase();
        let low = text.to_lowercase();
        for bad in ["://", "segret", "mario", ":\\", "\\users"] {
            assert!(!low.contains(bad), "{bad}: {text}");
        }
        assert!(user.len() < 3 || !low.contains(&user));
        assert!(text.contains("- Database:") && text.contains("- extensions: acceso"));
        let _ = std::fs::remove_dir_all(p.root());
    }
}
