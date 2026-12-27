//! Centro multimediale: le schede che suonano, in qualunque workspace, con pausa, volume,
//! mini-player e salto alla scheda. Durante una chiamata gli altri audio si abbassano.
//!
//! A riposo non chiede nulla alle pagine: le interroga una volta al secondo solo mentre la sua
//! pagina e' aperta. Protezioni e blocchi dei siti non si aggirano.

use super::BrowserApp;
use crate::features::host_of;
use engine::TabId;
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use ui::Action;
use ui::model::{TabModel, Tool};
use ui::sheet::{Button, Card, Part, Row, Sheet, Tone};

pub(super) const TAG_STATE: u64 = 9_160;
pub(super) const TAG_PIP: u64 = 9_161;
const MEDIA_JS: &str = include_str!("media.js");
const EVERY: Duration = Duration::from_secs(1);
/// Volume degli altri audio durante una chiamata.
const DUCK: f64 = 0.2;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Playing {
    pub(crate) title: String,
    artist: String,
    pub(crate) playing: bool,
    at: f64,
    length: f64,
    /// Volume scelto qui, da 0 a 1.
    pub(crate) level: f64,
    /// Volume effettivo dell'elemento principale.
    pub(crate) real: f64,
    pub(crate) pip: bool,
    can_pip: bool,
    seen: bool,
}

#[derive(Default)]
pub(crate) struct Media {
    /// Schede che hanno suonato da quando sono aperte.
    pub(crate) tabs: HashMap<TabId, Playing>,
    asked: Option<Instant>,
    /// Schede abbassate per una chiamata.
    pub(crate) ducked: Vec<TabId>,
    pub(crate) error: String,
}

fn clock(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Testo del sito mostrato nell'interfaccia: una riga, corta, senza caratteri ingannevoli.
fn site_line(s: &str, max: usize) -> String {
    ui::safe_text::elide_end(&ui::safe_text::clean(s), max)
}

impl BrowserApp {
    /// Scheda di qualunque workspace.
    fn any_tab(&self, id: TabId) -> Option<&TabModel> {
        self.model.all_tabs().find(|t| t.id == id)
    }

    pub(super) fn media_audio(&mut self, tab: TabId, playing: bool) {
        for t in self.model.tabs.iter_mut().chain(
            self.model
                .parked
                .values_mut()
                .flat_map(|p| p.tabs.iter_mut()),
        ) {
            if t.id == tab {
                t.audio = playing;
            }
        }
        if !self.feat.settings.media_center {
            return;
        }
        if playing {
            let p = self.media.tabs.entry(tab).or_insert_with(|| Playing {
                level: 1.0,
                ..Default::default()
            });
            p.playing = true;
            // cominciata durante una chiamata: subito bassa
            if !self.media.ducked.is_empty() && !self.media.ducked.contains(&tab) {
                self.media_duck(&[tab], true);
            }
        }
        self.media.asked = None;
        self.tool_changed(Tool::Media);
    }

    /// Suona o ha il mini-player: cambiando workspace resta viva, con il suo audio.
    pub(super) fn media_alive(&self, tab: TabId) -> bool {
        self.feat.settings.media_center
            && self
                .media
                .tabs
                .get(&tab)
                .is_some_and(|p| p.playing || p.pip)
    }

    fn media_run(&self, tab: TabId, js: &str, tag: u64) {
        // nel mondo isolato: la pagina non vede questi comandi e non puo' sostituirli
        let js = format!("(async()=>{{{MEDIA_JS}\n{js}}})()");
        // il mini-player vuole un gesto dell'utente: il clic e' avvenuto in Chrust
        let gesture = tag == TAG_PIP;
        let _ = self.engine.eval_isolated_with(tab, &js, tag, true, gesture);
    }

    /// Chiude i mini-player aperti da qualunque scheda.
    pub(super) fn close_mini_players(&self) {
        for (tab, _) in self.media.tabs.iter().filter(|(_, p)| p.pip) {
            self.media_run(
                *tab,
                "return await window.__chrustMedia.pip(false)",
                TAG_PIP,
            );
        }
    }

    fn media_ask(&self, tab: TabId) {
        self.media_run(tab, "return window.__chrustMedia.state()", TAG_STATE);
    }

    pub(super) fn media_reply(&mut self, tab: TabId, tag: u64, result: &Result<String, String>) {
        let v: Value = result
            .as_ref()
            .ok()
            .and_then(|t| serde_json::from_str(t).ok())
            .unwrap_or_default();
        let v = &v["result"]["value"];
        if tag == TAG_PIP {
            match v.as_str() {
                Some("aperto" | "chiuso") => self.media.error.clear(),
                Some(why) => self.media.error = format!("Mini-player: {}", site_line(why, 80)),
                None => self.media.error = "Mini-player: la pagina non ha risposto".into(),
            }
            self.media_ask(tab);
            self.tool_changed(Tool::Media);
            return;
        }
        let Some(p) = self.media.tabs.get_mut(&tab) else {
            return;
        };
        if v["n"].as_u64().unwrap_or(0) == 0 {
            // suona senza un elemento audio o video: si puo' solo silenziare
            p.seen = true;
            return;
        }
        let f = |k: &str| v[k].as_f64().unwrap_or(0.0);
        let s = |k: &str, max: usize| site_line(v[k].as_str().unwrap_or(""), max);
        let new = Playing {
            title: s("title", 200),
            artist: s("artist", 120),
            playing: v["playing"] == true,
            at: f("t"),
            length: f("d"),
            level: f("vol"),
            real: f("real"),
            pip: v["pip"] == true,
            can_pip: v["canPip"] == true,
            seen: true,
        };
        if *p != new {
            *p = new;
            self.tool_changed(Tool::Media);
        }
    }

    pub(super) fn media_tick(&mut self) {
        let alive = |app: &Self, id: TabId| app.engine.has_tab(id) && app.any_tab(id).is_some();
        let gone: Vec<TabId> = self
            .media
            .tabs
            .keys()
            .copied()
            .filter(|t| !alive(self, *t))
            .collect();
        for t in gone {
            self.media.tabs.remove(&t);
            self.media.ducked.retain(|d| *d != t);
            self.tool_changed(Tool::Media);
        }
        if self.media.tabs.is_empty() {
            return;
        }
        self.media_calls();
        let open = self
            .model
            .visible_tabs()
            .iter()
            .filter_map(|t| self.model.tab(*t))
            .any(|t| t.native_page() == Some(Tool::Media.page()));
        // il mini-player si segue anche a pagina chiusa: tiene viva la sua scheda
        let pip = self.media.tabs.values().any(|p| p.pip || !p.seen);
        if !open && !pip {
            return;
        }
        let every = if open { EVERY } else { EVERY * 3 };
        if self.media.asked.is_none_or(|t| t.elapsed() >= every) {
            self.media.asked = Some(Instant::now());
            for t in self.media.tabs.keys() {
                self.media_ask(*t);
            }
        }
        self.ctx.request_repaint_after(every);
    }

    /// Una chiamata e' cominciata o finita?
    fn media_calls(&mut self) {
        let calling: Vec<TabId> = self
            .model
            .all_tabs()
            .filter(|t| t.media_capture)
            .map(|t| t.id)
            .collect();
        let on = self.feat.settings.media_center && self.feat.settings.duck_in_calls;
        if calling.is_empty() || !on {
            let back = std::mem::take(&mut self.media.ducked);
            if !back.is_empty() {
                self.media_duck(&back, false);
                self.media.ducked.clear();
            }
        } else if self.media.ducked.is_empty() {
            let others: Vec<TabId> = self
                .media
                .tabs
                .iter()
                .filter(|(t, p)| p.playing && !calling.contains(t))
                .map(|(t, _)| *t)
                .collect();
            self.media_duck(&others, true);
        }
    }

    fn media_duck(&mut self, tabs: &[TabId], down: bool) {
        for t in tabs {
            let v = if down { DUCK } else { 1.0 };
            self.media_run(
                *t,
                &format!("window.__chrustMedia.duck({v});return window.__chrustMedia.state()"),
                TAG_STATE,
            );
            if down && !self.media.ducked.contains(t) {
                self.media.ducked.push(*t);
            }
        }
        self.tool_changed(Tool::Media);
    }

    pub(super) fn media_command(&mut self, name: &str, arg: &str) {
        self.media.error.clear();
        if name == "media_enabled" || name == "media_duck" {
            let on = arg == "true";
            if name == "media_enabled" {
                self.feat.settings.media_center = on;
            } else {
                self.feat.settings.duck_in_calls = on;
            }
            self.feat.save();
            self.refresh_settings_view();
            self.media_calls();
            self.tool_changed(Tool::Media);
            return;
        }
        let (tab, value) = arg.split_once('\t').unwrap_or((arg, ""));
        let Ok(tab) = tab.parse::<TabId>() else {
            return;
        };
        if !self.media.tabs.contains_key(&tab) {
            return;
        }
        let state = "return window.__chrustMedia.state()";
        match name {
            "media_play" | "media_pause" => {
                let on = name == "media_play";
                self.media_run(
                    tab,
                    &format!("window.__chrustMedia.play({on});{state}"),
                    TAG_STATE,
                );
                if let Some(p) = self.media.tabs.get_mut(&tab) {
                    p.playing = on;
                }
            }
            "media_volume" => {
                let v = value.parse::<f64>().unwrap_or(100.0).clamp(0.0, 100.0) / 100.0;
                self.media_run(
                    tab,
                    &format!("window.__chrustMedia.vol({v});{state}"),
                    TAG_STATE,
                );
                if let Some(p) = self.media.tabs.get_mut(&tab) {
                    p.level = v;
                }
            }
            "media_mute" => {
                let on = self.any_tab(tab).is_some_and(|t| !t.muted);
                let _ = self.engine.set_muted(tab, on);
                for t in self.model.tabs.iter_mut().chain(
                    self.model
                        .parked
                        .values_mut()
                        .flat_map(|p| p.tabs.iter_mut()),
                ) {
                    if t.id == tab {
                        t.muted = on;
                    }
                }
            }
            "media_pip" => {
                let on = self.media.tabs.get(&tab).is_some_and(|p| !p.pip);
                self.media_run(
                    tab,
                    &format!("return await window.__chrustMedia.pip({on})"),
                    TAG_PIP,
                );
            }
            "media_go" => {
                let ws = self
                    .model
                    .parked
                    .iter()
                    .find(|(_, p)| p.tabs.iter().any(|t| t.id == tab))
                    .map(|(w, _)| w.clone());
                if let Some(ws) = ws {
                    self.switch_workspace(&ws);
                }
                self.model.activate(tab);
            }
            _ => {}
        }
        self.media.asked = None;
        self.tool_changed(Tool::Media);
    }

    pub(super) fn media_sheet(&mut self) -> Sheet {
        let st = &self.feat.settings;
        let mut first = Card::new("", "")
            .with(Part::Toggle {
                cmd: "media_enabled".into(),
                label: "Centro multimediale".into(),
                hint: "Spento, cambiando workspace l'audio si ferma come prima".into(),
                on: st.media_center,
            })
            .with(Part::Toggle {
                cmd: "media_duck".into(),
                label: "Abbassa gli altri audio durante una chiamata".into(),
                hint: "Quando una scheda usa microfono o fotocamera; poi tornano com'erano".into(),
                on: st.duck_in_calls,
            });
        if !self.media.error.is_empty() {
            first = first.with(Part::Lines(vec![(Tone::Warn, self.media.error.clone())]));
        }
        let mut cards = vec![first];
        let mut list: Vec<(&TabId, &Playing)> = self.media.tabs.iter().collect();
        list.sort_by_key(|(t, p)| (!p.playing, **t));
        let mut card = Card::new("In riproduzione", "");
        if list.is_empty() || !st.media_center {
            card = card.with(Part::Note("Nessuna scheda sta suonando.".into()));
            list.clear();
        }
        for (id, p) in list {
            let Some(t) = self.any_tab(*id) else { continue };
            let ws = self
                .model
                .parked
                .iter()
                .find(|(_, w)| w.tabs.iter().any(|x| x.id == *id))
                .and_then(|(w, _)| self.model.workspaces.iter().find(|x| x.id == *w))
                .map(|w| format!(" · {}", w.name))
                .unwrap_or_default();
            let mut hint = host_of(&t.url) + &ws;
            if !p.artist.is_empty() {
                hint = format!("{} · {hint}", p.artist);
            }
            if p.length > 0.0 {
                hint += &format!(" · {} di {}", clock(p.at), clock(p.length));
            }
            if self.media.ducked.contains(id) {
                hint += " · abbassato per la chiamata";
            }
            let (label, cmd) = if p.playing {
                ("Pausa", "media_pause")
            } else {
                ("Riproduci", "media_play")
            };
            let key = id.to_string();
            let mut buttons = vec![
                Button::cmd(label, cmd, &key).primary(),
                Button::cmd(
                    if t.muted {
                        "Riattiva audio"
                    } else {
                        "Silenzia"
                    },
                    "media_mute",
                    &key,
                ),
            ];
            if p.can_pip || p.pip {
                let label = if p.pip {
                    "Chiudi mini-player"
                } else {
                    "Mini-player"
                };
                buttons.push(Button::cmd(label, "media_pip", &key));
            }
            buttons.push(Button::cmd("Vai alla scheda", "media_go", &key));
            let title = if p.title.is_empty() {
                t.display_title()
            } else {
                p.title.clone()
            };
            card = card
                .row(Row {
                    label: title,
                    hint,
                    open: Some(Action::cmd("media_go", &key)),
                    buttons,
                    ..Default::default()
                })
                .with(Part::Slider {
                    cmd: "media_volume".into(),
                    arg: key,
                    label: "Volume".into(),
                    value: (p.level * 100.0).round() as u8,
                });
        }
        cards.push(card);
        Sheet {
            intro: "Tutto cio' che suona, in qualunque workspace. Il mini-player resta sopra le altre finestre dove il sito lo permette; protezioni e blocchi dei siti non si aggirano.".into(),
            cards,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_readable() {
        assert_eq!(clock(5.9), "0:05");
        assert_eq!(clock(125.0), "2:05");
        assert_eq!(clock(3_725.0), "1:02:05");
        assert_eq!(clock(-1.0), "0:00");
    }
}
