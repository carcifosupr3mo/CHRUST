//! Installazione facoltativa di RustPass, solo dopo il si' della persona.
//!
//! `rustpass.exe` sta nella stessa release di Chrust, con impronta e firma dell'autore. La firma
//! nomina anche il file: un aggiornamento di Chrust non passa per RustPass, ne' il contrario. Si
//! installa per il solo utente, senza amministratore; si toglie dalle app di Windows.

use crate::install::{self, Shortcut, VERSION};
use crate::updater::{self, Endpoints};
use anyhow::{Context, Result, bail};
use release_sign::PublicKey;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

const FILE: &str = "rustpass.exe";
const SUM: &str = "rustpass.exe.sha256";
const SIG: &str = "rustpass.exe.sig";

/// Dove si installa.
#[derive(Debug, Clone)]
pub(crate) struct Places {
    pub(crate) dir: PathBuf,
    pub(crate) link: PathBuf,
    /// Voce tra le app di Windows, sotto HKEY_CURRENT_USER.
    pub(crate) key: String,
}

/// Solo prove: mai la cartella, il menu Start e il registro veri.
static TEST_PLACES: Mutex<Option<Places>> = Mutex::new(None);

pub(crate) fn use_test_places(places: Option<Places>) {
    *TEST_PLACES.lock().unwrap_or_else(PoisonError::into_inner) = places;
}

impl Places {
    pub(crate) fn find() -> Option<Self> {
        if crate::is_selftest() {
            let test = TEST_PLACES.lock().unwrap_or_else(PoisonError::into_inner);
            return test.clone();
        }
        let base = directories::BaseDirs::new()?;
        Some(Self {
            dir: base.data_local_dir().join("Programs").join("RustPass"),
            link: base
                .config_dir()
                .join("Microsoft\\Windows\\Start Menu\\Programs\\RustPass.lnk"),
            key: "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\RustPass".into(),
        })
    }

    pub(crate) fn exe(&self) -> PathBuf {
        self.dir.join(FILE)
    }

    /// Cartella dell'estensione, da cui Chrust ne fa una copia propria.
    pub(crate) fn extension(&self) -> PathBuf {
        self.dir.join("estensione")
    }

    /// Versione di Chrust con cui e' arrivato. `None`: non installato da Chrust.
    pub(crate) fn installed(&self) -> Option<String> {
        if !self.exe().is_file() {
            return None;
        }
        install::get_value(&self.key, "DisplayVersion")
    }
}

/// RustPass pubblicato, con la firma gia' controllata.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Offer {
    pub(crate) version: String,
    url: String,
    size: u64,
    sha256: String,
    signature: String,
}

fn verify(keys: &[PublicKey], o: &Offer) -> Result<()> {
    Ok(release_sign::verify_file(
        keys,
        FILE,
        &o.version,
        &o.sha256,
        &o.signature,
    )?)
}

pub(crate) fn find(ep: &Endpoints, keys: &[PublicKey]) -> Result<Offer> {
    let agent = updater::agent(Duration::from_secs(20));
    let json = updater::latest(&agent, ep)?;
    let (mut offer, sum, sig) = parse(&json, VERSION, &ep.download_prefix)?;
    let text = updater::small_text(&agent, &sum, "SHA-256")?;
    offer.sha256 = updater::parse_hex_digest(&text).context("file SHA-256 non valido")?;
    offer.signature = updater::small_text(&agent, &sig, "firma")?;
    verify(keys, &offer)?;
    Ok(offer)
}

/// Offerta senza impronta e firma, con gli indirizzi dei loro file.
fn parse(json: &serde_json::Value, current: &str, prefix: &str) -> Result<(Offer, String, String)> {
    let version = updater::release_version(json)?;
    // una release vecchia riproporrebbe un RustPass con difetti gia' corretti
    if updater::is_newer(current, &version) {
        bail!("la versione pubblicata e' piu' vecchia di questa");
    }
    let assets = json["assets"].as_array().context("release senza file")?;
    let asset = |name: &str| {
        assets
            .iter()
            .find(|a| a["name"].as_str() == Some(name))
            .with_context(|| format!("la versione {version} non comprende RustPass"))
    };
    let url = |name: &str| -> Result<String> {
        let url = asset(name)?["browser_download_url"].as_str();
        url.filter(|u| updater::asset_url_ok(u, prefix, name))
            .map(str::to_string)
            .context("indirizzo di download non attendibile")
    };
    let offer = Offer {
        url: url(FILE)?,
        size: asset(FILE)?["size"].as_u64().unwrap_or(0),
        sha256: String::new(),
        signature: String::new(),
        version: version.clone(),
    };
    Ok((offer, url(SUM)?, url(SIG)?))
}

/// Scarica, verifica e mette al suo posto. Un RustPass aperto continua fino alla chiusura.
pub(crate) fn install(
    places: &Places,
    keys: &[PublicKey],
    offer: &Offer,
    cancel: &AtomicBool,
    progress: impl Fn(u64, u64),
) -> Result<()> {
    verify(keys, offer)?;
    if let Some(mine) = places.installed()
        && updater::is_newer(&mine, &offer.version)
    {
        bail!("la versione pubblicata e' piu' vecchia di quella installata");
    }
    std::fs::create_dir_all(&places.dir).context("cartella di RustPass non creata")?;
    let exe = places.exe();
    let staged = updater::staged_path(&exe);
    let agent = updater::agent(Duration::from_secs(30 * 60));
    let file = updater::Remote {
        url: &offer.url,
        size: offer.size,
        sha256: &offer.sha256,
    };
    updater::save_verified(&agent, &file, &staged, cancel, progress)?;
    // tra il download e adesso il file puo' essere cambiato
    let now = release_sign::file_sha256(&staged).context("file scaricato non leggibile")?;
    if now != offer.sha256 {
        let _ = std::fs::remove_file(&staged);
        bail!("verifica SHA-256 fallita: file corrotto o manomesso");
    }
    if exe.exists() {
        let old = updater::swap_in(&staged, &exe)?;
        // se e' aperto resta li' fino alla prossima volta
        let _ = std::fs::remove_file(old);
    } else {
        std::fs::rename(&staged, &exe).context("installazione non riuscita")?;
    }
    install::write_shortcut(&Shortcut {
        target: &exe,
        link: &places.link,
        args: "",
        icon: &exe,
        description: "RustPass, gestore di password",
        windows_name: "",
    })
    .context("collegamento nel menu Start")?;
    let text = exe.display().to_string();
    for (name, value) in [
        ("DisplayName", "RustPass".to_string()),
        ("DisplayVersion", offer.version.clone()),
        ("Publisher", "Chrust".to_string()),
        ("InstallLocation", places.dir.display().to_string()),
        ("DisplayIcon", format!("{text},0")),
        ("UninstallString", format!("\"{text}\" --uninstall")),
    ] {
        install::set_value(&places.key, Some(name), &value)?;
    }
    for name in ["NoModify", "NoRepair"] {
        let _ = install::set_dword(&places.key, name, 1);
    }
    Ok(())
}

/// I file dell'estensione li scrive RustPass: sono sempre quelli della sua versione.
pub(crate) fn export_extension(places: &Places) -> Result<PathBuf> {
    let dir = places.extension();
    let mut child = std::process::Command::new(places.exe())
        .arg("--export-extension")
        .arg(&dir)
        .current_dir(&places.dir)
        .spawn()
        .context("RustPass non parte")?;
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait()? {
            if status.success() && dir.join("manifest.json").is_file() {
                return Ok(dir);
            }
            bail!("RustPass non ha preparato l'estensione");
        }
        if Instant::now() > end {
            let _ = child.kill();
            bail!("RustPass non risponde");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub(crate) fn open(places: &Places) -> Result<()> {
    std::process::Command::new(places.exe())
        .current_dir(&places.dir)
        .spawn()
        .context("RustPass non parte")?;
    Ok(())
}

/// C'e' un RustPass diverso, e pubblicato dopo quello installato.
pub(crate) fn news(places: &Places, ep: &Endpoints, keys: &[PublicKey]) -> Result<Option<Offer>> {
    let Some(mine) = places.installed() else {
        return Ok(None);
    };
    let offer = find(ep, keys)?;
    let same = release_sign::file_sha256(&places.exe()).is_ok_and(|h| h == offer.sha256);
    Ok((updater::is_newer(&offer.version, &mine) && !same).then_some(offer))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFIX: &str = "https://github.com/carcifosupr3mo/CHRUST/releases/download/";

    fn json(tag: &str, prefix: &str) -> serde_json::Value {
        let asset = |name: &str| {
            serde_json::json!({"name": name, "size": 9_000_000,
                "browser_download_url": format!("{prefix}{tag}/{name}")})
        };
        serde_json::json!({"tag_name": tag, "assets": [asset(FILE), asset(SUM), asset(SIG)]})
    }

    #[test]
    fn only_the_release_of_the_author_and_never_an_old_one() {
        let (o, sum, sig) = parse(&json("v1.10.0", PREFIX), "1.10.0", PREFIX).unwrap();
        assert_eq!((o.version.as_str(), o.size), ("1.10.0", 9_000_000));
        assert!(o.url.ends_with("/v1.10.0/rustpass.exe"));
        assert!(sum.ends_with(".sha256") && sig.ends_with(".sig"));
        assert!(parse(&json("v1.11.0", PREFIX), "1.10.0", PREFIX).is_ok());
        let refused = |v: serde_json::Value| parse(&v, "1.10.0", PREFIX).is_err();
        assert!(refused(json("v1.9.0", PREFIX)));
        assert!(refused(json("v1.10.0", "https://altro.example/")));
        assert!(refused(json("v1.10.0-clicca", PREFIX)));
        let mut draft = json("v1.10.0", PREFIX);
        draft["draft"] = true.into();
        assert!(refused(draft));
        for missing in 0..3 {
            let mut v = json("v1.10.0", PREFIX);
            v["assets"].as_array_mut().unwrap().remove(missing);
            assert!(refused(v));
        }
    }
}
