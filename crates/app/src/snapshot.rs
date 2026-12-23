//! Ibernazione invisibile: immagine e stato delle pagine, per mostrarle subito al ritorno.
//!
//! Un file per scheda in `thumbnails\<uid>.scheda`, cifrato con DPAPI (leggibile solo dallo
//! stesso utente Windows): intestazione JSON e immagine JPEG. Lo spazio totale e' limitato e i
//! file vecchi si cancellano da soli.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// Spazio massimo su disco.
const MAX_TOTAL: u64 = 64 * 1024 * 1024;
/// Immagini piu' grandi di cosi' non si salvano.
const MAX_IMAGE: usize = 4 * 1024 * 1024;
const MAX_AGE: Duration = Duration::from_secs(14 * 24 * 3600);
const MAX_FIELDS: usize = 60;
const MAX_VALUE: usize = 4000;
const EXT: &str = "scheda";

/// Stato di una pagina al momento in cui la si lascia.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageState {
    pub url: String,
    pub x: f64,
    pub y: f64,
    /// Riquadro interno che scorre, se la pagina ne usa uno: (percorso CSS, alto, sinistra).
    pub inner: Option<(String, f64, f64)>,
    /// Campi compilati e non sensibili: (percorso CSS, tipo, valore).
    pub fields: Vec<(String, String, String)>,
}

impl PageState {
    /// Risposta di `__chrustState`: dati della pagina, quindi non fidati e limitati.
    pub fn from_page(url: &str, v: &serde_json::Value) -> Self {
        let num = |v: &serde_json::Value| v.as_f64().filter(|n| n.is_finite()).unwrap_or(0.0);
        let text = |v: &serde_json::Value, max: usize| -> Option<String> {
            v.as_str().filter(|s| s.len() <= max).map(str::to_string)
        };
        let fields = v["fields"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|f| {
                        Some((text(&f[0], 600)?, text(&f[1], 10)?, text(&f[2], MAX_VALUE)?))
                    })
                    .take(MAX_FIELDS)
                    .collect()
            })
            .unwrap_or_default();
        Self {
            url: url.to_string(),
            x: num(&v["x"]),
            y: num(&v["y"]),
            inner: text(&v["inner"][0], 600).map(|p| (p, num(&v["inner"][1]), num(&v["inner"][2]))),
            fields,
        }
    }

    pub fn is_trivial(&self) -> bool {
        self.x == 0.0 && self.y == 0.0 && self.inner.is_none() && self.fields.is_empty()
    }

    /// Script che rimette scorrimento e campi, poi avvisa con `{t:'restored'}`. Agisce solo
    /// sullo stesso indirizzo e si ferma appena l'utente tocca la pagina.
    pub fn restore_script(&self) -> String {
        let mut data = serde_json::to_value(self).unwrap_or_default();
        data["bare"] = self.url.split('#').next().unwrap_or("").into();
        let data = data.to_string();
        // `<` e i separatori di riga Unicode non servono qui, ma lo script resta valido ovunque
        let data = data
            .replace('<', "\\u003c")
            .replace('\u{2028}', "\\u2028")
            .replace('\u{2029}', "\\u2029");
        RESTORE_JS.replace("__DATA__", &data)
    }
}

// `use strict` e confronto senza funzioni: finche' l'indirizzo non e' quello giusto non si chiama
// nulla che la pagina possa aver sostituito per leggere i dati
const RESTORE_JS: &str = r#"(function(d){'use strict';
var here=location.href,same=here===d.bare||here===d.bare+location.hash||here===d.bare+'#';
if(same){if(window.__chrustRestored)return;window.__chrustRestored=1}
var done=function(){requestAnimationFrame(function(){requestAnimationFrame(function(){
try{window.ipc.postMessage(JSON.stringify({t:'restored'}))}catch(e){}})})};
if(!same)return done();
var one=function(p){try{return document.querySelector(p)}catch(e){return null}};
var put=function(e,k,v){var P=e instanceof HTMLTextAreaElement?HTMLTextAreaElement:e instanceof HTMLSelectElement?HTMLSelectElement:HTMLInputElement;
if(!(e instanceof P)||e.type==='password'||e.type==='hidden'||e.type==='file')return;
var name=k==='check'?'checked':'value';var set=Object.getOwnPropertyDescriptor(P.prototype,name);
if(!set||!set.set)return;set.set.call(e,k==='check'?v==='1':v);
e.dispatchEvent(new Event('input',{bubbles:true}));e.dispatchEvent(new Event('change',{bubbles:true}))};
var left=d.fields.slice();var stop=false,t0=Date.now();
['wheel','keydown','mousedown','touchstart'].forEach(function(k){addEventListener(k,function(e){if(e.isTrusted)stop=true},{capture:true,passive:true})});
(function tick(){
left=left.filter(function(f){var e=one(f[0]);if(!e)return true;try{put(e,f[1],f[2])}catch(x){}return false});
if(stop)return done();
var ok=true;window.scrollTo(d.x,d.y);if(Math.abs(scrollY-d.y)>2||Math.abs(scrollX-d.x)>2)ok=false;
if(d.inner){var b=one(d.inner[0]);if(b){b.scrollTop=d.inner[1];b.scrollLeft=d.inner[2];if(Math.abs(b.scrollTop-d.inner[1])>2)ok=false}else ok=false}
if((ok&&!left.length&&document.readyState!=='loading')||Date.now()-t0>2500)return done();
setTimeout(tick,80)})()})(__DATA__);"#;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Header {
    state: PageState,
    image: usize,
}

fn encode(state: &PageState, jpeg: &[u8]) -> Option<Vec<u8>> {
    let header = serde_json::to_vec(&Header {
        state: state.clone(),
        image: jpeg.len(),
    })
    .ok()?;
    let mut plain = u32::try_from(header.len()).ok()?.to_le_bytes().to_vec();
    plain.extend_from_slice(&header);
    plain.extend_from_slice(jpeg);
    vault::dpapi::protect(&plain).ok()
}

fn decode(blob: &[u8]) -> Option<(PageState, Vec<u8>)> {
    let plain = vault::dpapi::unprotect(blob).ok()?;
    let (len, rest) = plain.split_first_chunk::<4>()?;
    let (header, image) = rest.split_at_checked(u32::from_le_bytes(*len) as usize)?;
    let header: Header = serde_json::from_slice(header).ok()?;
    (header.image == image.len()).then(|| (header.state, image.to_vec()))
}

fn valid_uid(uid: &str) -> bool {
    uid.len() == 32 && uid.bytes().all(|b| b.is_ascii_hexdigit())
}

enum Job {
    /// `jpeg` None: aggiorna solo lo stato, l'immagine resta se la pagina e' la stessa.
    Save(String, PageState, Option<Vec<u8>>),
    Forget(String),
    Clear,
    Flush(crossbeam_channel::Sender<()>),
}

type Recent = Arc<Mutex<HashMap<String, (PageState, Vec<u8>)>>>;

/// Archivio delle schede ibernate; cifratura e disco su un thread dedicato.
pub struct Snapshots {
    dir: PathBuf,
    tx: crossbeam_channel::Sender<Job>,
    /// Salvataggi non ancora su disco: un ritorno immediato li trova qui.
    recent: Recent,
}

impl Snapshots {
    pub fn new(dir: PathBuf) -> Self {
        let (tx, rx) = crossbeam_channel::unbounded::<Job>();
        let recent = Recent::default();
        let (d, r) = (dir.clone(), recent.clone());
        let spawned = std::thread::Builder::new()
            .name("anteprime".into())
            .spawn(move || {
                prune(&d, MAX_TOTAL, MAX_AGE);
                while let Ok(job) = rx.recv() {
                    run(&d, &r, job);
                }
            });
        if let Err(e) = spawned {
            tracing::warn!("anteprime delle schede non disponibili: {e}");
        }
        Self { dir, tx, recent }
    }

    fn path(&self, uid: &str) -> Option<PathBuf> {
        valid_uid(uid).then(|| self.dir.join(format!("{uid}.{EXT}")))
    }

    pub fn save(&self, uid: &str, state: PageState, jpeg: Option<Vec<u8>>) {
        if !valid_uid(uid) || jpeg.as_ref().is_some_and(|j| j.len() > MAX_IMAGE) {
            return;
        }
        if let (Some(j), Ok(mut r)) = (&jpeg, self.recent.lock()) {
            r.insert(uid.to_string(), (state.clone(), j.clone()));
        }
        let _ = self.tx.send(Job::Save(uid.to_string(), state, jpeg));
    }

    /// Stato e immagine JPEG (vuota se non c'e') salvati per la scheda, se riguardano `url`.
    pub fn load(&self, uid: &str, url: &str) -> Option<(PageState, Vec<u8>)> {
        let recent = self.recent.lock().ok().and_then(|r| r.get(uid).cloned());
        let found = match recent {
            Some(r) => r,
            None => decode(&std::fs::read(self.path(uid)?).ok()?)?,
        };
        same_page(&found.0.url, url).then_some(found)
    }

    pub fn forget(&self, uid: &str) {
        if let Ok(mut r) = self.recent.lock() {
            r.remove(uid);
        }
        if valid_uid(uid) {
            let _ = self.tx.send(Job::Forget(uid.to_string()));
        }
    }

    /// Aspetta (al massimo `limit`) che i salvataggi in coda siano su disco.
    pub fn flush(&self, limit: Duration) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        if self.tx.send(Job::Flush(tx)).is_ok() {
            let _ = rx.recv_timeout(limit);
        }
    }

    pub fn clear(&self) {
        if let Ok(mut r) = self.recent.lock() {
            r.clear();
        }
        let _ = self.tx.send(Job::Clear);
    }
}

/// Stesso indirizzo, a meno del frammento.
pub fn same_page(a: &str, b: &str) -> bool {
    let bare = |u: &str| u.split('#').next().unwrap_or(u).to_string();
    bare(a) == bare(b)
}

fn run(dir: &Path, recent: &Recent, job: Job) {
    match job {
        Job::Save(uid, state, jpeg) => {
            let path = dir.join(format!("{uid}.{EXT}"));
            let had_image = jpeg.is_some();
            let jpeg = jpeg.unwrap_or_else(|| {
                std::fs::read(&path)
                    .ok()
                    .and_then(|b| decode(&b))
                    .filter(|(old, _)| same_page(&old.url, &state.url))
                    .map(|(_, image)| image)
                    .unwrap_or_default()
            });
            let written = encode(&state, &jpeg)
                .is_some_and(|b| common::fsutil::write_atomic(&path, &b).is_ok());
            if !written {
                tracing::warn!("anteprima della scheda non salvata");
            }
            if let Ok(mut r) = recent.lock() {
                // un salvataggio piu' nuovo in coda resta in memoria fino al suo turno
                if had_image && r.get(&uid).is_some_and(|(s, _)| *s == state) {
                    r.remove(&uid);
                } else if !had_image && let Some(entry) = r.get_mut(&uid) {
                    entry.0 = state;
                }
            }
            prune(dir, MAX_TOTAL, MAX_AGE);
        }
        Job::Forget(uid) => {
            let _ = std::fs::remove_file(dir.join(format!("{uid}.{EXT}")));
        }
        Job::Clear => prune(dir, 0, Duration::ZERO),
        Job::Flush(done) => {
            let _ = done.send(());
        }
    }
}

/// Cancella i file scaduti, poi i piu' vecchi finche' il totale rientra in `max_total`.
fn prune(dir: &Path, max_total: u64, max_age: Duration) {
    let Ok(list) = std::fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    let mut files: Vec<(SystemTime, u64, PathBuf)> = list
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == EXT))
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    let mut total = 0u64;
    for (time, size, path) in files {
        total += size;
        let old = now.duration_since(time).is_ok_and(|a| a >= max_age);
        if old || total > max_total {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("chrust-snap-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn state(url: &str, y: f64) -> PageState {
        PageState {
            url: url.into(),
            y,
            ..Default::default()
        }
    }

    #[test]
    fn page_state_is_bounded_and_survives_encryption() {
        let v = serde_json::json!({
            "x": 0, "y": 900.5, "inner": ["#lista", 40, 0],
            "fields": [["#a", "value", "ciao"], ["#b", "value", "x".repeat(MAX_VALUE + 1)], ["#c"]],
        });
        let s = PageState::from_page("https://a.example/p", &v);
        assert_eq!(s.y, 900.5);
        assert_eq!(s.inner, Some(("#lista".into(), 40.0, 0.0)));
        assert_eq!(s.fields, vec![("#a".into(), "value".into(), "ciao".into())]);
        let blob = encode(&s, b"jpeg").unwrap();
        assert!(!blob.windows(4).any(|w| w == b"ciao" || w == b"jpeg"));
        assert_eq!(decode(&blob).unwrap(), (s, b"jpeg".to_vec()));
        assert!(decode(&blob[..blob.len() - 2]).is_none());
        let empty = PageState::from_page("https://a.example/", &serde_json::Value::Null);
        assert!(empty.is_trivial());
    }

    #[test]
    fn restore_script_cannot_be_broken_by_page_data() {
        let mut s = state("https://a.example/", 1.0);
        s.fields = vec![(
            "#a".into(),
            "value".into(),
            "</script>\"}); alert(1); //\u{2028}".into(),
        )];
        let js = s.restore_script();
        assert!(js.starts_with("(function(d){'use strict';") && !js.contains("String("));
        assert!(js.find("location.href") < js.find("__chrustRestored"));
        assert!(!js.contains("</script>") && !js.contains('\u{2028}'));
        assert!(!js.contains("__DATA__"));
        assert!(js.contains("\\u003c/script>\\\"}); alert(1)"));
    }

    #[test]
    fn saved_pages_come_back_only_for_the_same_address() {
        let dir = temp("store");
        let s = Snapshots::new(dir.clone());
        let uid = "ab".repeat(16);
        s.save(&uid, state("https://a.example/p", 5.0), Some(vec![1, 2, 3]));
        // subito, prima che il thread abbia scritto
        let (st, img) = s.load(&uid, "https://a.example/p#parte").unwrap();
        assert_eq!((st.y, img), (5.0, vec![1, 2, 3]));
        assert!(s.load(&uid, "https://a.example/altra").is_none());
        // solo lo stato: l'immagine resta
        s.save(&uid, state("https://a.example/p", 9.0), None);
        let t0 = std::time::Instant::now();
        while s.recent.lock().unwrap().contains_key(&uid)
            || s.load(&uid, "https://a.example/p")
                .is_none_or(|l| l.0.y != 9.0)
        {
            assert!(t0.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            s.load(&uid, "https://a.example/p").unwrap().1,
            vec![1, 2, 3]
        );
        s.save("../fuori", state("https://a.example/", 0.0), Some(vec![1]));
        s.forget(&uid);
        let t0 = std::time::Instant::now();
        while s.load(&uid, "https://a.example/p").is_some() {
            assert!(t0.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!dir.parent().unwrap().join("fuori.scheda").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn disk_space_is_limited_and_only_own_files_are_removed() {
        let dir = temp("prune");
        for i in 0..5u8 {
            let p = dir.join(format!("{}.{EXT}", format!("{i:02x}").repeat(16)));
            std::fs::write(&p, [0u8; 100]).unwrap();
            let t = SystemTime::now() - Duration::from_secs(1000 - u64::from(i) * 100);
            std::fs::File::options()
                .write(true)
                .open(&p)
                .unwrap()
                .set_modified(t)
                .unwrap();
        }
        std::fs::write(dir.join("altro.txt"), "x").unwrap();
        prune(&dir, 250, Duration::from_secs(5000));
        let left = |i: u8| {
            dir.join(format!("{}.{EXT}", format!("{i:02x}").repeat(16)))
                .exists()
        };
        assert!(left(4) && left(3) && !left(2) && !left(0));
        prune(&dir, 10_000, Duration::from_secs(650));
        assert!(left(4) && !left(3));
        prune(&dir, 0, Duration::ZERO);
        assert!(!left(4) && dir.join("altro.txt").exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
