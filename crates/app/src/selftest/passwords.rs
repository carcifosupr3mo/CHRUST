//! Gruppo "password": installazione di RustPass e importazione, con dati finti.
//!
//! Cartella, menu Start e registro sono di prova. Con `CHRUST_TEST_RUSTPASS_EXE` si installa il
//! RustPass vero, senza aprirlo, e se ne aggiunge l'estensione; altrimenti un file qualunque.

use super::super::{Action, BrowserApp, SelfTest, shot, update_source};
use super::until;
use crate::rustpass_link::EXTENSION_ID;
use crate::rustpass_setup::{self as setup, Places};
use ui::model::ThemeMode;
use ui::password_setup::RustPassState;

const MASTER: &str = "Finta-Principale-2026!";
/// Release difettose del server locale e che cosa si deve dire.
const REFUSED: [(&str, &str); 5] = [
    ("senza.json", "non comprende RustPass"),
    ("forged.json", "firma"),
    // la firma di un aggiornamento di Chrust non vale per RustPass
    ("scambio.json", "firma"),
    ("bad.json", "SHA-256"),
    ("vecchia.json", "piu' vecchia"),
];
/// (file, contenuto, nuove, altre righe dell'anteprima).
const CSV: [(&str, &str, usize); 6] = [
    (
        "chrome.csv",
        "name,url,username,password,note\na.test,https://a.test/,anna,finta-1,\n",
        1,
    ),
    (
        "firefox.csv",
        "\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\",\"timeCreated\",\"timeLastUsed\",\"timePasswordChanged\"\n\"https://b.test\",\"anna\",\"finta-2\",,\"https://b.test\",\"{x}\",\"1\",\"2\",\"3\"\n",
        1,
    ),
    (
        "bitwarden.csv",
        "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n,,login,c.test,,,0,https://c.test,anna,finta-3,\n",
        1,
    ),
    (
        "altro.csv",
        "Title,Website,Login,Password\nd.test,https://d.test,anna,finta-4\n",
        1,
    ),
    // app di Android e note diverse: restano fuori, quindi il file non si elimina
    (
        "app.csv",
        "name,url,username,password,note\na.test,a.test,anna,finta-1,codici\nApp,android://x@com.finta/,anna,finta-9,\nh.test,h.test,anna,finta-8,\n",
        1,
    ),
    // gia' presente, stessa voce con un'altra password, riga senza password, colonna sconosciuta
    (
        "misto.csv",
        "url,username,password,totp\nhttps://a.test,anna,finta-1,\nhttps://a.test,anna,altra,\nhttps://e.test,anna,,\nhttps://f.test,anna,finta-5,seme\n",
        1,
    ),
];

fn places() -> Places {
    let base = std::env::temp_dir().join(format!("chrust-rustpass-{}", std::process::id()));
    Places {
        dir: base.join("RustPass"),
        link: base.join("RustPass.lnk"),
        key: format!("Software\\Chrust-prova-{}", std::process::id()),
    }
}

fn failed(app: &BrowserApp) -> Option<String> {
    match &app.shell.passwords.rustpass {
        RustPassState::Failed(why) => Some(why.clone()),
        _ => None,
    }
}

fn nothing_installed(p: &Places) -> bool {
    !p.exe().exists() && !p.link.exists() && p.installed().is_none()
}

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let p = places();
    let real = std::env::var_os("CHRUST_TEST_RUSTPASS_EXE").is_some();
    match t.step {
        0 => {
            // installazione nuova: niente da nessuna parte
            let empty = app.lib.data.vault_status == ui::pages::VaultStatus::Missing
                && app.exts.list.is_empty()
                && !app.paths.root().join("vault.bin").exists()
                && !app.paths.root().join("rustpass.bin").exists();
            t.check("profilo_nuovo_vuoto", empty, "");
            let _ = std::fs::create_dir_all(p.link.parent().unwrap_or(&p.dir));
            setup::use_test_places(Some(p));
            t.memo.numbers = vec![0.0];
            app.model.theme = ThemeMode::Light;
            app.shell.onboarding.debug_open(Some(1));
            t.next();
        }
        1 => {
            if t.settled(12) {
                shot(t, app, "password_domanda.png");
                t.next();
            }
        }
        // la persona rifiuta: si va avanti e non succede nulla
        2 => {
            if t.settled(8) {
                app.shell.onboarding.debug_open(None);
                t.check("rifiuto_senza_effetti", nothing_installed(&p), "");
                app.cmd("pw_setup", "");
                t.step = 10;
            }
        }
        // rete assente, poi le release difettose
        10 => {
            app.updater.set_test_source(
                crate::updater::Endpoints {
                    latest_api: "http://127.0.0.1:9/niente".into(),
                    download_prefix: "http://127.0.0.1:9/".into(),
                },
                Vec::new(),
            );
            app.cmd("pw_install", "");
            t.next();
        }
        11 => {
            let why = failed(app);
            if until(
                t,
                why.is_some(),
                "senza_rete_lo_dice",
                why.unwrap_or_default(),
            ) {
                t.check("senza_rete_nulla_di_installato", nothing_installed(&p), "");
                app.model.theme = ThemeMode::Dark;
                t.step = 20;
            }
        }
        20 => {
            let i = t.memo.numbers[0] as usize;
            let Some((manifest, _)) = REFUSED.get(i) else {
                t.step = 30;
                return;
            };
            update_source(t, app, manifest);
            app.cmd("pw_install", "");
            t.next();
        }
        21 => {
            let i = t.memo.numbers[0] as usize;
            let (manifest, want) = REFUSED[i];
            let why = failed(app);
            let ok = why.as_ref().is_some_and(|w| w.contains(want)) && nothing_installed(&p);
            if until(t, ok, &format!("rifiutata_{manifest}"), format!("{why:?}")) {
                if i == 0 {
                    shot(t, app, "password_rifiutata.png");
                }
                t.memo.numbers[0] += 1.0;
                t.step = 20;
            }
        }
        30 => {
            update_source(t, app, "latest.json");
            app.cmd("pw_install", "");
            t.next();
        }
        31 => {
            let ready = matches!(&app.shell.passwords.rustpass,
                RustPassState::Ready { version, .. } if version == "99.0.0");
            if until(
                t,
                ready,
                "installato",
                format!("{:?}", app.shell.passwords.rustpass),
            ) {
                let command = crate::install::get_value(&p.key, "DisplayName");
                let ok = p.exe().is_file() && p.link.is_file();
                t.check(
                    "collegamento_e_voce_tra_le_app",
                    ok && command.is_some(),
                    "",
                );
                t.check(
                    "nessun_avanzo",
                    !p.dir.join("rustpass.exe.update").exists(),
                    "",
                );
            }
        }
        // l'estensione arriva da RustPass stesso; con un file finto si dice che manca
        32 => {
            let added = app.exts.list.iter().any(|e| {
                // l'identificativo lo da' il motore, alla prima pagina aperta
                e.name == "RustPass" && (e.id.is_empty() || e.id == EXTENSION_ID)
            });
            let said = app.shell.notice.clone().unwrap_or_default();
            let ok = if real {
                added
            } else {
                said.contains("l'estensione non si e' aggiunta")
            };
            if until(t, ok, "estensione", format!("{added} {said}")) {
                shot(t, app, "password_installato.png");
                // stessa versione: nessuna novita' da proporre
                let (ep, keys) = app.updater.source();
                let news = setup::news(&p, &ep, &keys);
                t.check("nessuna_novita", matches!(news, Ok(None)), "");
                let _ = crate::install::set_value(&p.key, Some("DisplayVersion"), "1.9.0");
                let same = matches!(setup::news(&p, &ep, &keys), Ok(None));
                t.check("stesso_file_nessuna_novita", same, "");
                let _ = std::fs::write(p.exe(), b"MZ vecchio");
                t.step = 40;
            }
        }
        // versione nuova: si propone, e si installa solo dopo il si'
        40 => {
            app.rustpass_news();
            t.next();
        }
        41 => {
            let shown = app.shell.has_info_bar("rustpass_news");
            let old = std::fs::read(p.exe()).is_ok_and(|d| d == b"MZ vecchio");
            if until(t, shown && old, "aggiornamento_proposto", String::new()) {
                // una release firmata ma precedente a quella installata non passa
                let _ = crate::install::set_value(&p.key, Some("DisplayVersion"), "100.0.0");
                app.cmd("pw_install", "");
            }
        }
        42 => {
            let why = failed(app).unwrap_or_default();
            let old = std::fs::read(p.exe()).is_ok_and(|d| d == b"MZ vecchio");
            let ok = old && why.contains("piu' vecchia di quella installata");
            if until(t, ok, "mai_indietro", why) {
                let _ = crate::install::set_value(&p.key, Some("DisplayVersion"), "1.9.0");
                app.cmd("pw_update", "");
            }
        }
        43 => {
            let new = std::fs::metadata(p.exe()).is_ok_and(|m| m.len() > 1024 * 1024);
            let ready = p.installed().as_deref() == Some("99.0.0");
            if until(t, new && ready, "aggiornato_dopo_il_si", String::new()) {
                t.step = 50;
            }
        }
        // importazione nell'archivio di Chrust
        50 => {
            app.shell.onboarding.debug_passwords(true, Some(4));
            app.cmd("pw_file", "nessun-file.csv");
            let refused = app.shell.passwords.preview.is_none();
            t.check("archivio_da_creare_prima", refused, "");
            t.next();
        }
        51 => {
            if t.settled(12) {
                shot(t, app, "password_crea_archivio.png");
                app.apply(Action::VaultCreate(MASTER.into()));
                t.memo.numbers = vec![0.0];
                t.step = 60;
            }
        }
        60 => {
            let open = app.lib.data.vault_status == ui::pages::VaultStatus::Unlocked;
            if !open {
                return;
            }
            let i = t.memo.numbers[0] as usize;
            let Some((name, text, new)) = CSV.get(i) else {
                t.step = 70;
                return;
            };
            let path = std::env::temp_dir().join(format!("chrust-{}-{name}", std::process::id()));
            let _ = std::fs::write(&path, text);
            app.cmd("pw_drop", "");
            app.cmd("pw_file", &path.display().to_string());
            let v = app.shell.passwords.preview.clone().unwrap_or_default();
            t.check(
                &format!("anteprima_{name}"),
                v.new == *new,
                format!("{v:?}"),
            );
            let before = app.lib.data.vault_items.len();
            t.memo.numbers = vec![i as f64, before as f64];
            t.memo.text = path.display().to_string();
            if i + 1 == CSV.len() {
                let ok = (v.same, v.different, v.skipped) == (1, 1, 1) && v.lost == ["totp"];
                t.check("anteprima_dice_cosa_resta_fuori", ok, format!("{v:?}"));
            }
            t.next();
        }
        61 => {
            if !t.settled(12) {
                return;
            }
            let i = t.memo.numbers[0] as usize;
            let last = i + 2 >= CSV.len();
            if t.settle == 13 {
                shot(t, app, &format!("password_anteprima_{i}.png"));
                return;
            }
            if t.settle < 18 {
                return;
            }
            let csv = std::path::PathBuf::from(&t.memo.text);
            app.cmd("pw_import", "");
            let items = app.lib.data.vault_items.len();
            let ok = items == t.memo.numbers[1] as usize + CSV[i].2;
            t.check(&format!("importato_{}", CSV[i].0), ok, items.to_string());
            t.check("csv_ancora_li", csv.exists(), "");
            let v = &app.shell.passwords;
            let offer = v.can_delete != last && v.keeps == last;
            t.check("eliminazione_solo_se_completo", offer, "");
            app.cmd("pw_delete", "");
            t.check("csv_eliminato_solo_col_si", csv.exists() == last, "");
            let _ = std::fs::remove_file(&csv);
            t.memo.numbers = vec![i as f64 + 1.0];
            t.step = 60;
        }
        70 => {
            // file rovinato, e file cambiato dopo l'anteprima
            let path = std::env::temp_dir().join(format!("chrust-{}-x.csv", std::process::id()));
            let arg = path.display().to_string();
            let _ = std::fs::write(&path, "url,username,password\nhttps://g.test,u,\"finta\n");
            app.cmd("pw_drop", "");
            app.cmd("pw_file", &arg);
            let v = &app.shell.passwords;
            let ok = v.preview.is_none() && v.error.contains("virgolette");
            t.check("csv_rovinato", ok, v.error.clone());
            let _ = std::fs::write(&path, "url,username,password\nhttps://g.test,u,finta-6\n");
            app.cmd("pw_file", &arg);
            let _ = std::fs::write(
                &path,
                "url,username,password\nhttps://g.test,u,cambiata-7\n",
            );
            let before = app.lib.data.vault_items.len();
            app.cmd("pw_import", "");
            let v = &app.shell.passwords;
            let same = app.lib.data.vault_items.len() == before;
            t.check(
                "csv_cambiato_non_importato",
                same && v.error.contains("cambiato"),
                v.error.clone(),
            );
            let _ = std::fs::remove_file(&path);
            t.next();
        }
        _ => {
            let mut leaked = 0;
            for e in std::fs::read_dir(app.paths.root().join("logs"))
                .into_iter()
                .flatten()
                .flatten()
            {
                let text = std::fs::read(e.path()).unwrap_or_default();
                let has = |s: &str| text.windows(s.len()).any(|w| w == s.as_bytes());
                leaked += usize::from(has("finta-") || has(MASTER));
            }
            t.check("nessuna_password_nei_log", leaked == 0, "");
            crate::install::delete_tree(&p.key);
            setup::use_test_places(None);
            if let Some(base) = p.dir.parent() {
                let _ = std::fs::remove_dir_all(base);
            }
            t.check("no_crash", true, "");
            t.finish();
        }
    }
    if t.step_started.elapsed() > super::STEP_TIMEOUT + super::STEP_TIMEOUT / 4 {
        t.check(&format!("passo_{}", t.step), false, "tempo scaduto");
        t.finish();
    }
}
