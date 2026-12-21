//! `chrust-firma`: crea la chiave privata e firma gli aggiornamenti, sul PC dell'autore.
#![deny(unsafe_op_in_unsafe_fn)]

use release_sign::{PrivateKey, file_sha256, parse_public_keys, to_hex, verify};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

const MIN_PASSWORD: usize = 12;
const USAGE: &str = "\
chrust-firma chiave   --file <chiave.key>
    Crea la chiave privata, protetta da password, e mostra la chiave pubblica.
    Tienila fuori dal repository e fanne una copia su un supporto separato.

chrust-firma firma    --chiave <chiave.key> --exe <Chrust.exe> --versione <n.n.n>
    Scrive <Chrust.exe>.sig accanto all'eseguibile.

chrust-firma verifica --pubblica <update_key.pub> --exe <Chrust.exe> --versione <n.n.n>
    Controlla <Chrust.exe>.sig come fa il browser.";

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
        ),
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

fn sign(key_file: &Path, exe: &Path, version: &str) -> Outcome<()> {
    // un numero sbagliato produrrebbe un aggiornamento che nessuno riesce a confermare
    let real = exe_version(exe).ok_or("il file non e' un eseguibile di Chrust")?;
    if real != version {
        return Err(format!("il file contiene la versione {real}, non la {version}").into());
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
    Ok(())
}

fn check(public: &Path, exe: &Path, version: &str) -> Outcome<()> {
    let keys = parse_public_keys(&std::fs::read_to_string(public)?);
    let hash = file_sha256(exe)?;
    let signature = std::fs::read_to_string(signature_path(exe))?;
    verify(&keys, version, &hash, &signature)?;
    println!("Firma valida per Chrust {version} ({hash})");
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
        assert!(sign(Path::new("nessuna.key"), &cmd, "0.0.1").is_err());
    }

    #[test]
    fn signature_sits_next_to_the_exe() {
        assert_eq!(
            signature_path(Path::new("a\\Chrust.exe")),
            PathBuf::from("a\\Chrust.exe.sig")
        );
    }
}
