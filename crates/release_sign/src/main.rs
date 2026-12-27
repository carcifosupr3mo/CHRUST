//! `chrust-firma`: crea la chiave privata e firma gli aggiornamenti, sul PC dell'autore.
#![deny(unsafe_op_in_unsafe_fn)]

use release_sign::{
    PrivateKey, file_sha256, parse_public_keys, personal, to_hex, verify, verify_file,
};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

const MIN_PASSWORD: usize = 12;
/// Nome con cui Chrust lo scarica: fa parte della firma.
const RUSTPASS: &str = "rustpass.exe";
const USAGE: &str = "\
chrust-firma chiave   --file <chiave.key>
    Crea la chiave privata, protetta da password, e mostra la chiave pubblica.
    Tienila fuori dal repository e fanne una copia su un supporto separato.

chrust-firma firma    --chiave <chiave.key> --exe <Chrust.exe> --versione <n.n.n>
                      [--rustpass <rustpass.exe>] [--licenze <file.txt>] [--uscita <cartella>]
    Scrive <Chrust.exe>.sig accanto all'eseguibile. Con --uscita prepara li' tutti i file da
    caricare nella release, compresi quelli di RustPass se indicato.
    Si ferma se in un eseguibile c'e' il nome o la cartella di chi l'ha compilato.

chrust-firma controlla --exe <file.exe>
    Cerca nel file il nome utente, il nome del PC e le cartelle personali.

chrust-firma verifica --pubblica <update_key.pub> --exe <Chrust.exe> --versione <n.n.n>
    Controlla <Chrust.exe>.sig come fa il browser, e rustpass.exe se e' nella stessa cartella.";

fn main() {
    if let Err(e) = run(std::env::args().skip(1).collect()) {
        eprintln!("Errore: {e}");
        std::process::exit(1);
    }
}

fn run(args: Vec<String>) -> Outcome<()> {
    let opt = |name: &str| -> Outcome<PathBuf> {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from)
            .ok_or_else(|| format!("manca {name}\n\n{USAGE}").into())
    };
    match args.first().map(String::as_str) {
        Some("chiave") => create_key(&opt("--file")?),
        Some("firma") => sign(
            &opt("--chiave")?,
            &opt("--exe")?,
            &opt("--versione")?.to_string_lossy(),
            &Extra {
                rustpass: opt("--rustpass").ok(),
                licences: opt("--licenze").ok(),
                out: opt("--uscita").ok(),
            },
        ),
        Some("controlla") => {
            let exe = opt("--exe")?;
            nothing_personal(&exe)?;
            println!("{}: nessun dato personale", exe.display());
            Ok(())
        }
        Some("verifica") => check(
            &opt("--pubblica")?,
            &opt("--exe")?,
            &opt("--versione")?.to_string_lossy(),
        ),
        _ => Err(USAGE.into()),
    }
}

/// Cartella con un repository Git in `path` o in una cartella superiore.
fn inside_repository(path: &Path) -> bool {
    std::path::absolute(path).is_ok_and(|p| p.ancestors().skip(1).any(|d| d.join(".git").exists()))
}

fn signature_path(exe: &Path) -> PathBuf {
    let mut p = exe.as_os_str().to_owned();
    p.push(".sig");
    p.into()
}

fn create_key(file: &Path) -> Outcome<()> {
    if inside_repository(file) {
        return Err("la chiave privata non puo' stare dentro un repository Git".into());
    }
    if file.exists() {
        return Err(format!("{} esiste gia': non la sovrascrivo", file.display()).into());
    }
    let password = read_password("Password per proteggere la chiave: ")?;
    if password.chars().count() < MIN_PASSWORD {
        return Err(format!("usa almeno {MIN_PASSWORD} caratteri").into());
    }
    if read_password("Ripeti la password: ")? != password {
        return Err("le due password sono diverse".into());
    }
    let key = PrivateKey::generate()?;
    let sealed = key.seal(
        &password,
        vault::container::KdfParams::for_profile("workstation"),
    )?;
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(file)?;
    out.write_all(&sealed)?;
    out.sync_all()?;
    println!("Chiave privata salvata in {}", file.display());
    println!("Chiave pubblica da incollare in crates/app/assets/update_key.pub:\n");
    println!("{}", to_hex(&key.public()?.0));
    Ok(())
}

/// Versione scritta nelle proprieta' del file (`a.b.c`).
fn exe_version(exe: &Path) -> Option<String> {
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
    };
    use windows::core::{HSTRING, w};
    let path = HSTRING::from(exe);
    // SAFETY: `path` termina con zero; `data` ha la dimensione chiesta dal sistema e resta vivo
    // finche' si legge la struttura che VerQueryValueW indica al suo interno.
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()).ok()?;
        let (mut info, mut len) = (std::ptr::null_mut(), 0u32);
        if !VerQueryValueW(data.as_ptr().cast(), w!("\\"), &mut info, &mut len).as_bool()
            || (len as usize) < size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        let v = info.cast::<VS_FIXEDFILEINFO>().read_unaligned();
        let (ms, ls) = (v.dwFileVersionMS, v.dwFileVersionLS);
        Some(format!("{}.{}.{}", ms >> 16, ms & 0xffff, ls >> 16))
    }
}

/// I quattro file della release, tutti nati dallo stesso eseguibile firmato qui.
fn write_release(dir: &Path, exe: &Path, version: &str, hash: &str, sig: &str) -> Outcome<()> {
    std::fs::create_dir_all(dir)?;
    for name in ["Chrust.exe", "Chrust-Setup.exe"] {
        let to = dir.join(name);
        if std::fs::canonicalize(&to).ok() != std::fs::canonicalize(exe).ok() {
            std::fs::copy(exe, &to)?;
        }
        if file_sha256(&to)? != hash {
            return Err(format!("{} e' cambiato durante la copia", to.display()).into());
        }
    }
    std::fs::write(
        dir.join("Chrust.exe.sha256"),
        format!("{hash}  Chrust.exe\n"),
    )?;
    std::fs::write(
        dir.join("Chrust.exe.sig"),
        format!("# Chrust {version}\n{sig}\n"),
    )?;
    Ok(())
}

#[derive(Default)]
struct Extra {
    rustpass: Option<PathBuf>,
    licences: Option<PathBuf>,
    out: Option<PathBuf>,
}

fn nothing_personal(exe: &Path) -> Outcome<()> {
    let found = personal::find(&std::fs::read(exe)?, &personal::me());
    if found.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} contiene dati personali: {}. Compilalo con scripts/prepara_release.py",
        exe.display(),
        found.join("; ")
    )
    .into())
}

/// Il file e' davvero RustPass e non, per errore, un altro eseguibile.
fn is_rustpass(exe: &Path) -> bool {
    let has = |data: &[u8], s: &str| data.windows(s.len()).any(|w| w == s.as_bytes());
    std::fs::read(exe).is_ok_and(|d| {
        d.starts_with(b"MZ") && has(&d, "com.rustpass.host") && !has(&d, "Chrust-Updater")
    })
}

fn write_rustpass(dir: &Path, exe: &Path, version: &str, hash: &str, sig: &str) -> Outcome<()> {
    std::fs::create_dir_all(dir)?;
    let to = dir.join(RUSTPASS);
    if std::fs::canonicalize(&to).ok() != std::fs::canonicalize(exe).ok() {
        std::fs::copy(exe, &to)?;
    }
    if file_sha256(&to)? != hash {
        return Err(format!("{} e' cambiato durante la copia", to.display()).into());
    }
    std::fs::write(
        dir.join(format!("{RUSTPASS}.sha256")),
        format!("{hash}  {RUSTPASS}\n"),
    )?;
    std::fs::write(
        dir.join(format!("{RUSTPASS}.sig")),
        format!("# RustPass per Chrust {version}\n{sig}\n"),
    )?;
    Ok(())
}

fn sign(key_file: &Path, exe: &Path, version: &str, extra: &Extra) -> Outcome<()> {
    if inside_repository(key_file) {
        return Err("la chiave privata non puo' stare dentro un repository Git".into());
    }
    // un numero sbagliato produrrebbe un aggiornamento che nessuno riesce a confermare
    let real = exe_version(exe).ok_or("il file non e' un eseguibile di Chrust")?;
    if real != version {
        return Err(format!("il file contiene la versione {real}, non la {version}").into());
    }
    if extra.out.is_none() && (extra.rustpass.is_some() || extra.licences.is_some()) {
        return Err("con --rustpass e --licenze serve anche --uscita".into());
    }
    nothing_personal(exe)?;
    if let Some(r) = &extra.rustpass {
        if !is_rustpass(r) {
            return Err(format!("{} non e' RustPass", r.display()).into());
        }
        nothing_personal(r)?;
    }
    if let Some(l) = &extra.licences {
        std::fs::metadata(l).map_err(|e| format!("{}: {e}", l.display()))?;
    }
    let hash = file_sha256(exe)?;
    let sealed = std::fs::read(key_file)?;
    let key = PrivateKey::open(&sealed, &read_password("Password della chiave: ")?)?;
    let signature = key.sign(version, &hash)?;
    verify(&[key.public()?], version, &hash, &signature)?;
    let out = signature_path(exe);
    std::fs::write(&out, format!("# Chrust {version}\n{signature}\n"))?;
    println!(
        "Versione {version}\nSHA-256  {hash}\nFirma    {}",
        out.display()
    );
    if let Some(dir) = &extra.out {
        write_release(dir, exe, version, &hash, &signature)?;
        if let Some(r) = &extra.rustpass {
            let hash = file_sha256(r)?;
            let signature = key.sign_file(RUSTPASS, version, &hash)?;
            verify_file(&[key.public()?], RUSTPASS, version, &hash, &signature)?;
            write_rustpass(dir, r, version, &hash, &signature)?;
            println!("RustPass {hash}");
        }
        if let Some(l) = &extra.licences {
            std::fs::copy(l, dir.join("LICENZE.txt"))?;
        }
        println!("File da caricare in {}", dir.display());
    }
    Ok(())
}

fn check(public: &Path, exe: &Path, version: &str) -> Outcome<()> {
    let keys = parse_public_keys(&std::fs::read_to_string(public)?);
    let hash = file_sha256(exe)?;
    let signature = std::fs::read_to_string(signature_path(exe))?;
    verify(&keys, version, &hash, &signature)?;
    // il file che si scarica e si avvia a mano non lo controlla nessun altro
    let setup = exe.with_file_name("Chrust-Setup.exe");
    if setup.exists() && file_sha256(&setup)? != hash {
        return Err("Chrust-Setup.exe non e' uguale all'eseguibile firmato".into());
    }
    println!("Firma valida per Chrust {version} ({hash})");
    let rustpass = exe.with_file_name(RUSTPASS);
    if rustpass.exists() {
        let hash = file_sha256(&rustpass)?;
        let signature = std::fs::read_to_string(signature_path(&rustpass))?;
        verify_file(&keys, RUSTPASS, version, &hash, &signature)?;
        println!("Firma valida per RustPass ({hash})");
    }
    Ok(())
}

/// Legge una riga senza mostrarla quando l'ingresso e' una console.
fn read_password(prompt: &str) -> Outcome<Zeroizing<String>> {
    use windows::Win32::System::Console::{
        CONSOLE_MODE, ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE,
        SetConsoleMode,
    };
    eprint!("{prompt}");
    std::io::stderr().flush()?;
    let mut mode = CONSOLE_MODE(0);
    // SAFETY: handle standard del processo; `mode` e' un puntatore valido per la chiamata.
    let console = unsafe {
        GetStdHandle(STD_INPUT_HANDLE)
            .ok()
            .filter(|h| GetConsoleMode(*h, &mut mode).is_ok())
    };
    if console.is_none() {
        eprint!("(attenzione: qui il testo resta visibile) ");
    }
    if let Some(h) = console {
        // SAFETY: stesso handle, ancora valido; il modo originale viene ripristinato sotto.
        unsafe { SetConsoleMode(h, mode & !ENABLE_ECHO_INPUT)? };
    }
    let mut line = Zeroizing::new(String::new());
    let read = std::io::stdin().lock().read_line(&mut line);
    if let Some(h) = console {
        // SAFETY: come sopra.
        let _ = unsafe { SetConsoleMode(h, mode) };
        eprintln!();
    }
    read?;
    Ok(Zeroizing::new(line.trim_end_matches(['\r', '\n']).into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_key_is_never_written_in_a_repository() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(inside_repository(&here.join("chrust.key")));
        assert!(!inside_repository(
            &std::env::temp_dir().join("chrust-firma-test.key")
        ));
        assert!(create_key(&here.join("chrust.key")).is_err());
        assert!(!here.join("chrust.key").exists());
    }

    #[test]
    fn version_comes_from_the_file() {
        let cmd = std::env::var_os("ComSpec").map(PathBuf::from).unwrap();
        assert!(exe_version(&cmd).is_some_and(|v| v.split('.').count() == 3));
        assert!(exe_version(Path::new(env!("CARGO_MANIFEST_DIR"))).is_none());
        assert!(sign(Path::new("nessuna.key"), &cmd, "0.0.1", &Extra::default()).is_err());
    }

    #[test]
    fn a_release_is_one_file_with_two_names() {
        let dir = std::env::temp_dir().join(format!("chrust-uscita-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("prova.exe");
        std::fs::write(&exe, b"MZ prova").unwrap();
        let hash = file_sha256(&exe).unwrap();
        let out = dir.join("da-pubblicare");
        write_release(&out, &exe, "1.2.3", &hash, "abcd").unwrap();
        for f in ["Chrust.exe", "Chrust-Setup.exe"] {
            assert_eq!(file_sha256(&out.join(f)).unwrap(), hash);
        }
        let sum = std::fs::read_to_string(out.join("Chrust.exe.sha256")).unwrap();
        assert_eq!(sum, format!("{hash}  Chrust.exe\n"));
        assert!(out.join("Chrust.exe.sig").is_file());
        assert!(write_release(&out, &exe, "1.2.3", "00", "abcd").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rustpass_goes_with_the_release_and_nothing_else_does() {
        let dir = std::env::temp_dir().join(format!("chrust-uscita-rp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("build.exe");
        std::fs::write(&exe, b"MZ com.rustpass.host").unwrap();
        assert!(is_rustpass(&exe) && nothing_personal(&exe).is_ok());
        let hash = file_sha256(&exe).unwrap();
        let out = dir.join("da-pubblicare");
        write_rustpass(&out, &exe, "1.2.3", &hash, "abcd").unwrap();
        for f in ["rustpass.exe", "rustpass.exe.sha256", "rustpass.exe.sig"] {
            assert!(out.join(f).is_file(), "{f}");
        }
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 3);
        std::fs::write(&exe, b"MZ com.rustpass.host Chrust-Updater/").unwrap();
        assert!(!is_rustpass(&exe), "Chrust non passa per RustPass");
        std::fs::write(&exe, b"MZ C:\\Users\\qualcuno\\.cargo\\x").unwrap();
        assert!(!is_rustpass(&exe) && nothing_personal(&exe).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Un'azione indicata con un'etichetta puo' cambiare contenuto da un giorno all'altro, e il
    /// permesso di scrivere non deve arrivare a chi compila.
    #[test]
    fn the_release_workflow_is_pinned() {
        let file =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/release.yml");
        let text = std::fs::read_to_string(file).unwrap();
        let mut uses = 0;
        for l in text.lines().filter(|l| l.contains("uses:")) {
            let sha = l.split('@').nth(1).unwrap_or("").split_whitespace().next();
            let sha = sha.unwrap_or("");
            assert!(
                sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
                "{l}"
            );
            uses += 1;
        }
        assert!(uses > 0);
        assert_eq!(text.matches("contents: write").count(), 1);
        let (build, draft) = text.split_once("\n  bozza:").expect("job bozza");
        assert!(!build.contains("contents: write") && draft.contains("contents: write"));
        assert!(!draft.contains("uses:") && !draft.contains("cargo"));
    }

    #[test]
    fn signature_sits_next_to_the_exe() {
        assert_eq!(
            signature_path(Path::new("a\\Chrust.exe")),
            PathBuf::from("a\\Chrust.exe.sig")
        );
    }
}
