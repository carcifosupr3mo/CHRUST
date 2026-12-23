//! Ritorno su una scheda ibernata: prima l'immagine, poi la pagina vera al suo posto.
//!
//! Quando si lascia una scheda la WebView resta attiva (coperta) per il tempo di una fotografia.
//! Al ritorno l'immagine viene disegnata da egui, la WebView si carica coperta, riceve
//! scorrimento e campi e si scopre quando ha finito.

use super::BrowserApp;
use crate::snapshot::PageState;
use engine::{PxRect, TabId};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Tempo massimo per fotografare una scheda lasciata.
const LINGER: Duration = Duration::from_millis(700);
/// Attesa massima della pagina vera, poi si mostra comunque.
const MAX_COVER: Duration = Duration::from_secs(12);
/// Attesa del ripristino di scorrimento e campi dopo il caricamento.
const MAX_RESTORE: Duration = Duration::from_millis(3200);
/// Una pagina ferma da tanto viene fotografata anche se resta aperta (serve al riavvio).
const SETTLE: Duration = Duration::from_secs(5);

struct Waking {
    state: PageState,
    since: Instant,
    /// Script di ripristino inviato.
    started: Option<Instant>,
    has_image: bool,
    /// Fotogrammi in cui l'immagine e' stata disegnata.
    drawn: u32,
    /// La WebView e' nata di proposito coperta (scheda in primo piano).
    covered: bool,
}

struct Leaving {
    url: String,
    at: Instant,
    state: Option<serde_json::Value>,
    jpeg: Option<Vec<u8>>,
}

#[derive(Default)]
pub(crate) struct WakeState {
    waking: HashMap<TabId, Waking>,
    leaving: HashMap<TabId, Leaving>,
    /// Pagine appena caricate o ferme dopo uno scorrimento: da fotografare a quest'ora.
    due: HashMap<TabId, Instant>,
    /// Ibernazioni chieste dall'utente (non dal gestore delle risorse).
    pub(super) asked: HashSet<TabId>,
    /// Indirizzo che la scheda aveva quando le si e' chiesto lo stato per ibernarla.
    pub(super) asked_url: HashMap<TabId, String>,
    /// Documenti pronti in questo passaggio (`DOMContentLoaded`).
    pub(super) dom_ready: Vec<TabId>,
    /// Tempo tra il ritorno sulla scheda e l'immagine a schermo (ultima volta).
    pub(crate) image_ms: Option<u128>,
}

impl WakeState {
    pub(super) fn forget(&mut self, id: TabId) {
        self.waking.remove(&id);
        self.leaving.remove(&id);
        self.due.remove(&id);
        self.asked.remove(&id);
    }

    pub(crate) fn is_waking(&self, id: TabId) -> bool {
        self.waking.contains_key(&id)
    }
}

impl BrowserApp {
    // ---- lasciare una scheda ------------------------------------------------------------

    fn remember_page(&mut self, id: TabId) -> bool {
        let Some(t) = self.model.tab(id) else {
            return false;
        };
        let ok = self.feat.settings.hibernate_previews
            && !t.is_native()
            && !t.is_temporary()
            && !t.crashed
            && !t.loading
            && !self.wake.is_waking(id)
            && !self.wake.leaving.contains_key(&id)
            && !self.window_hidden();
        if !ok || self.engine.capture_preview(id).is_err() {
            return false;
        }
        let _ = self.engine.request_state(id);
        self.wake.due.remove(&id);
        self.wake.leaving.insert(
            id,
            Leaving {
                url: t.url.clone(),
                at: Instant::now(),
                state: None,
                jpeg: None,
            },
        );
        true
    }

    /// Prima di nasconderle, fotografa le schede che escono dallo schermo.
    pub(super) fn snapshot_leaving(&mut self, placements: &[(TabId, PxRect)]) {
        for id in self.engine.visible_tabs() {
            if !placements.iter().any(|(p, _)| *p == id) && self.remember_page(id) {
                self.engine.linger(id, LINGER);
                self.ctx.request_repaint_after(LINGER);
            }
        }
    }

    /// Prima di nascondere la finestra: le pagine visibili sono quelle del prossimo avvio.
    pub(super) fn snapshot_visible(&mut self) {
        for id in self.engine.visible_tabs() {
            self.remember_page(id);
        }
    }

    /// Risposta della pagina con scorrimento e campi: true se era per la fotografia.
    pub(super) fn leaving_state(&mut self, id: TabId, json: &str) -> bool {
        let Some(l) = self.wake.leaving.get_mut(&id).filter(|l| l.state.is_none()) else {
            return false;
        };
        l.state = Some(serde_json::from_str(json).unwrap_or_default());
        self.finish_leaving(id);
        true
    }

    pub(super) fn leaving_image(&mut self, id: TabId, jpeg: Vec<u8>) {
        self.engine.end_linger(id);
        if let Some(l) = self.wake.leaving.get_mut(&id) {
            l.jpeg = Some(jpeg);
            self.finish_leaving(id);
        }
    }

    fn finish_leaving(&mut self, id: TabId) {
        let ready = self
            .wake
            .leaving
            .get(&id)
            .is_some_and(|l| l.state.is_some() && l.jpeg.is_some());
        if !ready {
            return;
        }
        let Some(l) = self.wake.leaving.remove(&id) else {
            return;
        };
        let (state, jpeg) = (l.state.unwrap_or_default(), l.jpeg.unwrap_or_default());
        let Some(t) = self.model.tab_mut(id) else {
            return;
        };
        // la pagina e' cambiata mentre si fotografava: immagine e dati di due pagine diverse
        let href = state["href"].as_str().unwrap_or(&l.url);
        if !crate::snapshot::same_page(href, &l.url) || jpeg.is_empty() {
            return;
        }
        let page = PageState::from_page(&l.url, &state);
        t.scroll = (page.x, page.y);
        // password, carte e codici a schermo: niente immagine (e via quella vecchia)
        let image = if state["sensitive"] == true {
            Vec::new()
        } else {
            jpeg
        };
        self.snapshots.save(&t.uid, page, Some(image));
    }

    /// Ultimo stato prima di distruggere la WebView; l'immagine e' gia' stata salvata.
    pub(super) fn hibernated(&mut self, id: TabId, state: &serde_json::Value) {
        self.wake.forget(id);
        if !self.feat.settings.hibernate_previews {
            return;
        }
        if let Some(t) = self.model.tab(id).filter(|t| !t.is_temporary()) {
            let href = state["href"].as_str().unwrap_or(&t.url);
            if !crate::snapshot::same_page(href, &t.url) {
                return;
            }
            self.snapshots
                .save(&t.uid, PageState::from_page(&t.url, state), None);
        }
    }

    pub(super) fn page_settled(&mut self, id: TabId) {
        self.wake.due.insert(id, Instant::now() + SETTLE);
    }

    /// Chiusura di Chrust: true quando le fotografie delle pagine aperte sono al sicuro.
    pub(super) fn snapshots_done(&mut self, deadline: Instant) -> bool {
        if !self.wake.leaving.is_empty() && Instant::now() < deadline {
            return false;
        }
        self.snapshots.flush(Duration::from_millis(500));
        true
    }

    // ---- tornare su una scheda -----------------------------------------------------------

    /// Prepara il risveglio di `id`. Restituisce true finche' l'immagine non e' davvero a
    /// schermo: egui disegna alla fine del fotogramma, quindi la WebView (che blocca la finestra
    /// mentre nasce) va creata solo al fotogramma dopo quello in cui l'immagine e' disegnata.
    pub(super) fn prepare_wake(&mut self, id: TabId, visible: bool) -> bool {
        if let Some(w) = self.wake.waking.get_mut(&id) {
            if !(visible && w.has_image) {
                return false;
            }
            w.drawn += 1;
            if w.drawn < 2 {
                self.ctx.request_repaint();
                return true;
            }
            let ms = w.since.elapsed().as_millis();
            self.wake.image_ms = Some(ms);
            tracing::info!("scheda {id}: immagine a schermo in {ms} ms");
            return false;
        }
        let since = Instant::now();
        let Some(t) = self.model.tab(id) else {
            return false;
        };
        let saved = self
            .feat
            .settings
            .hibernate_previews
            .then(|| self.snapshots.load(&t.uid, &t.url))
            .flatten();
        // la posizione della scheda e' sempre la piu' recente: una fotografia scattata altrove
        // nella pagina non si mostra, sembrerebbe un salto
        let (x, y) = t.scroll;
        let (mut state, mut jpeg) = saved.unwrap_or_default();
        if (state.x - x).abs() > 8.0 || (state.y - y).abs() > 8.0 {
            jpeg.clear();
        }
        state.url.clone_from(&t.url);
        (state.x, state.y) = (x, y);
        let image = visible && self.show_preview(id, &jpeg);
        if !image && state.is_trivial() {
            return false;
        }
        self.wake.waking.insert(
            id,
            Waking {
                state,
                since,
                started: None,
                has_image: image,
                drawn: 0,
                covered: false,
            },
        );
        if image {
            self.ctx.request_repaint();
        }
        image
    }

    fn show_preview(&mut self, id: TabId, jpeg: &[u8]) -> bool {
        let tex = self.decode_image(&format!("anteprima{id}"), jpeg);
        let shown = tex.is_some();
        if let Some(t) = tex {
            self.shell.previews.insert(id, t);
        }
        shown
    }

    /// JPEG -> texture; `None` se vuoto, non valido o troppo grande per la scheda grafica.
    pub(super) fn decode_image(&self, name: &str, jpeg: &[u8]) -> Option<egui::TextureHandle> {
        let rgba = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)
            .ok()?
            .to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let max = self.ctx.input(|i| i.max_texture_side);
        if size.contains(&0) || size.iter().any(|s| *s > max) {
            return None;
        }
        Some(self.ctx.load_texture(
            name,
            egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()),
            egui::TextureOptions::LINEAR,
        ))
    }

    /// WebView appena creata in primo piano: resta coperta dall'immagine finche' e' pronta.
    pub(super) fn cover_while_waking(&mut self, id: TabId) {
        if let Some(w) = self.wake.waking.get_mut(&id).filter(|w| w.has_image) {
            w.covered = true;
            self.engine.set_covered(id, true);
        }
    }

    /// Scheda gia' preparata al passaggio del mouse ma non ancora caricata: l'immagine copre
    /// anche lei.
    pub(super) fn show_prepared(&mut self, id: TabId) {
        let waiting = self
            .wake
            .waking
            .get(&id)
            .is_some_and(|w| !w.has_image && !w.covered);
        if !waiting || self.engine.is_visible(id) {
            return;
        }
        let jpeg = self
            .model
            .tab(id)
            .and_then(|t| self.snapshots.load(&t.uid, &t.url))
            .map(|(_, j)| j)
            .unwrap_or_default();
        let shown = self.show_preview(id, &jpeg);
        if let Some(w) = self.wake.waking.get_mut(&id) {
            w.has_image = shown;
            w.covered = shown;
        }
        if shown {
            self.engine.set_covered(id, true);
            self.ctx.request_repaint();
        }
    }

    fn start_restore(&mut self, id: TabId) {
        let real = self.engine.url(id).unwrap_or_default();
        let Some(w) = self.wake.waking.get_mut(&id) else {
            return;
        };
        // l'indirizzo salvato ora rimanda altrove: i testi scritti qui non si consegnano a
        // un'altra pagina
        if w.started.is_none() && !crate::snapshot::same_page(&w.state.url, &real) {
            self.reveal(id);
            return;
        }
        if w.started.is_none() {
            w.started = Some(Instant::now());
            let _ = self.engine.eval(id, &w.state.restore_script());
        }
    }

    pub(super) fn page_loaded(&mut self, id: TabId) {
        self.start_restore(id);
        self.page_settled(id);
    }

    /// La pagina vera prende il posto dell'immagine.
    pub(super) fn reveal(&mut self, id: TabId) {
        if let Some(w) = self.wake.waking.remove(&id) {
            if w.covered {
                self.engine.set_covered(id, false);
            }
            tracing::debug!("scheda {id}: pagina pronta in {:?}", w.since.elapsed());
        }
        if self.shell.previews.remove(&id).is_some() {
            self.ctx.request_repaint();
        }
    }

    pub(super) fn tick_waking(&mut self, ctx: &egui::Context) {
        for id in std::mem::take(&mut self.wake.dom_ready) {
            self.start_restore(id);
        }
        for uid in std::mem::take(&mut self.model.forgotten) {
            self.snapshots.forget(&uid);
        }
        // un clic sull'immagine mostra subito la pagina, se ha gia' un contenuto
        let clicked = ctx.input(|i| {
            i.pointer
                .any_pressed()
                .then(|| i.pointer.interact_pos())
                .flatten()
        });
        let panes = &self.last_output.panes;
        let over = |id: TabId| {
            clicked.is_some_and(|p| panes.iter().any(|(i, r)| *i == id && r.contains(p)))
        };
        let ready: Vec<TabId> = self
            .wake
            .waking
            .iter()
            .filter(|(id, w)| {
                w.since.elapsed() > MAX_COVER
                    || w.started
                        .is_some_and(|t| t.elapsed() > MAX_RESTORE || over(**id))
            })
            .map(|(id, _)| *id)
            .collect();
        for id in ready {
            self.reveal(id);
        }
        if !self.wake.waking.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        self.wake
            .leaving
            .retain(|_, l| l.at.elapsed() < Duration::from_secs(5));
        // pagine ferme in primo piano: una sola fotografia dopo ogni cambiamento
        let now = Instant::now();
        let visible = self.visible_ids();
        self.wake.due.retain(|id, _| visible.contains(id));
        let due: Vec<TabId> = self
            .wake
            .due
            .iter()
            .filter(|(_, t)| **t <= now)
            .map(|(id, _)| *id)
            .collect();
        for id in due {
            self.wake.due.remove(&id);
            self.remember_page(id);
        }
        if let Some(next) = self.wake.due.values().min() {
            ctx.request_repaint_after(next.saturating_duration_since(now));
        }
    }
}
