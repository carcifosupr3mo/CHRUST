//! Identita' per scheda: profili WebView2 assegnati alle singole schede, identita' temporanee e
//! pagine tenute vive per non perdere gli accessi di un profilo.

use super::BrowserApp;
use common::settings::{IdentityDef, WorkspaceDef};
use engine::TabId;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use ui::model::{TabModel, TabState};

/// Tempo tra un passo e l'altro di `run_wipes`.
const PAUSE: Duration = Duration::from_millis(400);

/// Dati di un'identita' eliminata ancora da cancellare.
pub(crate) struct Wipe {
    profile: String,
    at: Instant,
    wait_pid: Option<u32>,
    tab: Option<TabId>,
    deleted: bool,
}

impl BrowserApp {
    /// Profilo WebView2 della scheda: la sua identita' o, senza, il workspace attivo.
    pub(crate) fn profile_of(&self, t: &TabModel) -> String {
        if t.identity.is_empty() {
            self.model.active_ws.clone()
        } else {
            t.identity.clone()
        }
    }

    pub(super) fn new_temp_identity(&mut self) -> String {
        let n = self
            .model
            .identities
            .iter()
            .filter(|i| IdentityDef::is_temp_id(&i.id))
            .count();
        let name = if n == 0 {
            "Temporanea".to_string()
        } else {
            format!("Temporanea {}", n + 1)
        };
        let i = IdentityDef::temporary(&name);
        let id = i.id.clone();
        self.model.identities.push(i);
        id
    }

    /// "Riapri come..." e "Affianca come...".
    pub(crate) fn reopen_as(&mut self, tab: TabId, identity: &str, beside: bool) {
        let identity = match identity {
            "new" => self.new_temp_identity(),
            "" => String::new(),
            id if self.model.identity(id).is_some() => id.to_string(),
            _ => return,
        };
        let Some((url, group)) = self
            .model
            .tab(tab)
            .map(|t| (t.url.clone(), t.group.clone()))
        else {
            return;
        };
        if beside {
            let new = self.model.open(&url, true);
            if let Some(t) = self.model.tab_mut(new) {
                t.identity = identity;
                t.group = group;
            }
            self.model.activate(tab);
            self.model.open_in_split(new);
        } else {
            // l'immagine salvata mostrerebbe l'account di prima
            self.reveal(tab);
            self.engine.close_tab(tab);
            self.wake.forget(tab);
            if let Some(t) = self.model.tab_mut(tab) {
                self.snapshots.forget(&t.uid);
                t.uid = common::new_uid();
                if t.is_temporary() {
                    t.nav_history = vec![t.url.clone()];
                    t.nav_idx = 0;
                }
                t.identity = identity;
                t.title.clear();
                t.dirty = false;
                t.crashed = false;
                t.state = TabState::Active;
            }
            self.password_tabs.remove(&tab);
            self.cosmetic_done.remove(&tab);
            self.drop_unused_temp_identities();
        }
        self.session_dirty = true;
    }

    /// Finestra aggiuntiva aperta da una scheda con identita': la stessa anche qui.
    pub fn use_identity(&mut self, id: &str) {
        if self.model.identity(id).is_some() {
            let active = self.model.active;
            if let Some(t) = self.model.tab_mut(active) {
                t.identity = id.to_string();
            }
        }
    }

    /// Le identita' temporanee senza piu' schede spariscono (e con loro i dati, in memoria).
    pub(super) fn drop_unused_temp_identities(&mut self) {
        let used: Vec<String> = self
            .model
            .all_tabs()
            .filter(|t| t.is_temporary())
            .map(|t| t.identity.clone())
            .collect();
        self.model
            .identities
            .retain(|i| !IdentityDef::is_temp_id(&i.id) || used.contains(&i.id));
    }

    pub(super) fn identity_command(&mut self, name: &str, arg: &str) {
        let mut parts = arg.split('\t');
        let first = parts.next().unwrap_or("");
        match name {
            "identity_create" => {
                let n = self.feat.settings.identities.len();
                let color = WorkspaceDef::COLORS[(n + 1) % WorkspaceDef::COLORS.len()];
                let i = IdentityDef::new(first, color);
                self.feat.settings.identities.push(i);
            }
            "identity_edit" => {
                let (Some(new_name), Some(color)) = (parts.next(), parts.next()) else {
                    return;
                };
                if let Some(i) = self
                    .feat
                    .settings
                    .identities
                    .iter_mut()
                    .find(|i| i.id == first)
                {
                    if !new_name.trim().is_empty() {
                        i.name = new_name.trim().chars().take(40).collect();
                    }
                    i.color = super::ext::parse_hex_color(color);
                }
            }
            _ => {
                if !self.delete_identity(first) {
                    return;
                }
            }
        }
        self.feat.save();
        self.sync_identities();
        self.refresh_settings_view();
    }

    /// Le identita' salvate cambiano, quelle temporanee aperte restano.
    pub(super) fn sync_identities(&mut self) {
        let temp: Vec<IdentityDef> = self
            .model
            .identities
            .drain(..)
            .filter(|i| IdentityDef::is_temp_id(&i.id))
            .collect();
        self.model
            .identities
            .clone_from(&self.feat.settings.identities);
        self.model.identities.extend(temp);
    }

    /// Cartella in cui WebView2 tiene cookie e dati dell'identita'.
    pub(crate) fn identity_data(&self, id: &str) -> std::path::PathBuf {
        self.paths
            .profile_dir("Personale")
            .join("EBWebView")
            .join(format!("WV2Profile_{id}"))
    }

    /// Elimina l'identita' con i suoi cookie e dati. WebView2 lo fa solo da una pagina di quel
    /// profilo: se non ce n'e' una viva, la prepara `run_wipes`.
    fn delete_identity(&mut self, id: &str) -> bool {
        if !self.feat.settings.identities.iter().any(|i| i.id == id) {
            return false;
        }
        let used_once = self.identity_data(id).exists();
        if let Err(e) = self.engine.delete_profile(id)
            && used_once
        {
            tracing::info!("profilo {id} da eliminare: {e}");
            self.remember_wipe(id);
            self.wipes.push(Wipe {
                profile: id.to_string(),
                at: Instant::now() + PAUSE,
                wait_pid: self.wipe_after.take(),
                tab: None,
                deleted: false,
            });
        }
        let tabs: Vec<TabId> = self
            .model
            .tabs
            .iter()
            .filter(|t| t.identity == id)
            .map(|t| t.id)
            .collect();
        for t in tabs {
            self.close_tab(t);
        }
        for p in self.model.parked.values_mut() {
            for t in p.tabs.iter_mut().filter(|t| t.identity == id) {
                self.engine.close_tab(t.id);
                self.snapshots.forget(&t.uid);
                t.identity.clear();
                t.uid = common::new_uid();
            }
        }
        self.keepers.retain(|k| self.engine.has_tab(*k));
        self.feat.settings.identities.retain(|i| i.id != id);
        true
    }

    fn wipes_file(&self) -> std::path::PathBuf {
        self.paths.root().join("da-eliminare.json")
    }

    /// Scritto prima di togliere l'identita' dall'elenco: se Chrust si chiude a meta', i dati si
    /// cancellano al prossimo avvio.
    fn remember_wipe(&self, id: &str) {
        let mut list: Vec<String> = std::fs::read(self.wipes_file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if !list.iter().any(|x| x == id) {
            list.push(id.to_string());
        }
        let done = serde_json::to_vec(&list)
            .ok()
            .map(|b| common::fsutil::write_atomic(&self.wipes_file(), &b));
        if !matches!(done, Some(Ok(()))) {
            tracing::warn!("identita' da eliminare non annotata");
        }
    }

    /// All'avvio: i dati rimasti di identita' eliminate. Un'identita' tornata nell'elenco (per
    /// esempio da una copia di sicurezza) non si tocca.
    pub(super) fn load_wipes(&mut self) {
        let Some(list) = std::fs::read(self.wipes_file())
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<String>>(&b).ok())
        else {
            return;
        };
        let left: Vec<String> = list
            .into_iter()
            .filter(|id| {
                let i = IdentityDef {
                    id: id.clone(),
                    ..Default::default()
                };
                i.has_safe_id()
                    && self.model.identity(id).is_none()
                    && self.identity_data(id).exists()
            })
            .collect();
        if left.is_empty() {
            let _ = std::fs::remove_file(self.wipes_file());
            return;
        }
        for id in left {
            self.wipes.push(Wipe {
                profile: id,
                // prima la finestra e le schede
                at: Instant::now() + Duration::from_secs(5),
                wait_pid: None,
                tab: None,
                deleted: false,
            });
        }
        self.ctx.request_repaint_after(Duration::from_secs(5));
    }

    /// Elimina identita' e dati per conto di un'altra funzione; `pid`: il processo che la sta
    /// lasciando, da attendere.
    pub(super) fn wipe_identity(&mut self, id: &str, pid: Option<u32>) {
        self.wipe_after = pid;
        self.identity_command("identity_delete", id);
        self.wipe_after = None;
    }

    /// Cancella i dati delle identita' eliminate senza schede aperte, con una pagina vuota di
    /// appoggio. Un passo per volta: WebView2 si blocca se crea, elimina e chiude lo stesso
    /// profilo senza tornare al ciclo dei messaggi, o mentre un'altra finestra lo sta lasciando.
    pub(super) fn run_wipes(&mut self, frame: &eframe::Frame) {
        if self.wipes.is_empty() || self.engine.busy() {
            return;
        }
        let now = Instant::now();
        let mut list = std::mem::take(&mut self.wipes);
        list.retain_mut(|w| {
            let busy = w.wait_pid.is_some_and(crate::single_instance::process_alive);
            if now < w.at || busy && now < w.at + Duration::from_secs(5) {
                return true;
            }
            w.wait_pid = None;
            w.at = now + PAUSE;
            let step = match (w.tab, w.deleted) {
                (None, _) => {
                    self.helpers += 1;
                    let id = TabId::MAX - self.helpers;
                    let made = self.engine.helper_tab(frame, id, &w.profile);
                    w.tab = Some(id);
                    made.map(|()| true)
                }
                (Some(_), false) => {
                    w.deleted = true;
                    self.engine.delete_profile(&w.profile).map(|()| true)
                }
                (Some(id), true) => {
                    self.engine.close_tab(id);
                    Ok(false)
                }
            };
            match step {
                Ok(more) => more,
                Err(e) => {
                    tracing::warn!("dati dell'identita' {} non eliminati: {e}", w.profile);
                    if let Some(id) = w.tab {
                        self.engine.close_tab(id);
                    }
                    self.shell.notice = Some(
                        "I dati di un'identita' eliminata sono rimasti sul disco: riprova dopo aver riavviato Chrust"
                            .into(),
                    );
                    false
                }
            }
        });
        // una richiesta arrivata nel frattempo non va persa
        list.append(&mut self.wipes);
        self.wipes = list;
        self.ctx.request_repaint_after(PAUSE);
    }

    // ---- accessi conservati al cambio di workspace ----------------------------------------

    pub(super) fn last_used(&self) -> HashMap<TabId, u64> {
        self.model
            .tabs
            .iter()
            .map(|t| (t.id, t.last_used_ms))
            .collect()
    }

    /// Memoria sufficiente per tenere pagine ferme in piu'.
    fn room_for_keepers(&self, free_pct: f64) -> bool {
        let cap = self.res.cfg.thresholds.ram_cap_mb as f64;
        self.feat.settings.keep_sessions
            && !self.engine.ram_policy().ultra
            && free_pct > 15.0
            && (!self.res.got_snapshot || self.res.latest.tree_mb < cap * 0.9)
    }

    /// Schede del workspace che si lascia: di ogni profilo resta viva la piu' recente, ferma e
    /// muta; le altre si chiudono come sempre.
    pub(super) fn keep_or_close(&mut self, ids: &[TabId], last_used: &HashMap<TabId, u64>) {
        let free = if self.res.got_snapshot {
            self.res.latest.free_pct
        } else {
            100.0
        };
        let mut keep: HashMap<String, TabId> = HashMap::new();
        if self.room_for_keepers(free) {
            for id in ids {
                let Some(profile) = self.engine.profile_of(*id) else {
                    continue;
                };
                let used = |id: &TabId| last_used.get(id).copied().unwrap_or(0);
                let best = keep.entry(profile.to_string()).or_insert(*id);
                if used(id) > used(best) {
                    *best = *id;
                }
            }
        }
        self.engine.hide_all();
        for id in ids {
            // suona, o ha il mini-player: resta com'e', solo fuori dalla vista
            if self.media_alive(*id) {
                if !self.keepers.contains(id) {
                    self.keepers.push(*id);
                }
                continue;
            }
            self.res.pending_hibernate.remove(id);
            self.wake.forget(*id);
            self.shell.previews.remove(id);
            if keep.values().any(|k| k == id) {
                let _ = self.engine.set_muted(*id, true);
                if let Err(e) = self.engine.freeze(*id) {
                    tracing::debug!("pagina conservata non sospesa: {e}");
                }
                if !self.keepers.contains(id) {
                    self.keepers.push(*id);
                }
            } else {
                self.engine.close_tab(*id);
                self.cosmetic_done.remove(id);
            }
        }
        // tornando in un workspace le sue pagine conservate riprendono come schede normali
        let back: Vec<TabId> = self
            .keepers
            .iter()
            .copied()
            .filter(|k| self.model.tab(*k).is_some())
            .collect();
        for id in back {
            self.keepers.retain(|k| *k != id);
            let playing = self.media_alive(id);
            if let Some(t) = self.model.tab_mut(id) {
                t.state = if playing {
                    TabState::Active
                } else {
                    TabState::Frozen
                };
                let muted = t.muted;
                let _ = self.engine.set_muted(id, muted);
            }
        }
    }

    pub(super) fn close_keepers(&mut self) {
        for id in std::mem::take(&mut self.keepers) {
            if self.media_alive(id) {
                self.keepers.push(id);
            } else {
                self.engine.close_tab(id);
            }
        }
    }

    /// Le pagine conservate sono le prime a lasciare il posto quando la memoria non basta.
    pub(super) fn trim_keepers(&mut self, free_pct: f64) {
        self.keepers.retain(|k| self.engine.has_tab(*k));
        if !self.keepers.is_empty() && !self.room_for_keepers(free_pct) {
            tracing::info!("pagine conservate chiuse per liberare memoria");
            self.close_keepers();
        }
    }
}
