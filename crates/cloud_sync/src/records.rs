//! Voci sincronizzate una per una (impostazioni, script, regole, identita', workspace).
//!
//! Ogni PC ricorda com'era ciascuna voce all'ultimo allineamento (`Shadow`): cosi' distingue una
//! modifica fatta qui da un valore vecchio, e una cancellazione da una voce mai vista.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// `value: None` = cancellata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub updated_at: i64,
    pub value: Option<String>,
}

/// Data delle voci di un PC che si unisce per la prima volta: perdono contro quelle gia'
/// sincronizzate, cosi' le impostazioni predefinite di un PC nuovo non cancellano le altre.
pub const NEWCOMER: i64 = 0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Seen {
    /// Impronta del valore locale; `None` = la voce qui non c'e'.
    here: Option<String>,
    /// Impronta del valore condiviso, che puo' essere scritto in modo diverso da quello locale.
    #[serde(default)]
    shared: Option<String>,
    updated_at: i64,
    deleted: bool,
}

/// Stato delle voci all'ultimo allineamento. Contiene impronte, non valori.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shadow {
    started: bool,
    seen: BTreeMap<String, Seen>,
    /// Prefissi rovinati qui: finche' non tornano leggibili valgono i dati sincronizzati.
    lost: Vec<String>,
}

pub fn fingerprint(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Shadow {
    /// Le voci locali con la data giusta: invariata se non sono cambiate, `now` se lo sono.
    pub fn stamp(&self, local: &BTreeMap<String, String>, now: i64) -> BTreeMap<String, Record> {
        let lost = |k: &str| self.lost.iter().any(|p| k.starts_with(p.as_str()));
        let mut out = BTreeMap::new();
        for (k, v) in local {
            let record = match self.seen.get(k) {
                Some(s) if s.here.as_deref() == Some(fingerprint(v).as_str()) => Record {
                    updated_at: s.updated_at,
                    value: (!s.deleted).then(|| v.clone()),
                },
                // sempre dopo la versione da cui si e' partiti, anche con l'orologio indietro
                Some(s) => Record {
                    updated_at: now.max(s.updated_at.saturating_add(1)),
                    value: Some(v.clone()),
                },
                None => Record {
                    updated_at: if self.started && !lost(k) {
                        now
                    } else {
                        NEWCOMER
                    },
                    value: Some(v.clone()),
                },
            };
            out.insert(k.clone(), record);
        }
        for (k, s) in &self.seen {
            if local.contains_key(k) {
                continue;
            }
            let updated_at = match (&s.here, s.deleted) {
                (Some(_), _) => now.max(s.updated_at.saturating_add(1)),
                (None, true) => s.updated_at,
                // c'e' altrove ma qui non si e' potuta applicare: resta com'e'
                (None, false) => continue,
            };
            out.insert(
                k.clone(),
                Record {
                    updated_at,
                    value: None,
                },
            );
        }
        out
    }

    /// Lo stato dopo l'allineamento: `here` sono i valori locali corrispondenti a `merged`.
    pub fn aligned(merged: &BTreeMap<String, Record>, here: &BTreeMap<String, String>) -> Self {
        Self {
            started: true,
            seen: merged
                .iter()
                .map(|(k, r)| {
                    (
                        k.clone(),
                        Seen {
                            here: here.get(k).map(|v| fingerprint(v)),
                            shared: r.value.as_deref().map(fingerprint),
                            updated_at: r.updated_at,
                            deleted: r.value.is_none(),
                        },
                    )
                })
                .collect(),
            lost: Vec::new(),
        }
    }

    /// Dall'ultimo allineamento non e' cambiato nulla: ne' il valore condiviso ne' quello di
    /// questo PC. Vale anche per le voci che qui non si sono potute applicare.
    pub fn settled(&self, key: &str, shared: &Record, here: Option<&str>) -> bool {
        self.seen.get(key).is_some_and(|s| {
            s.deleted == shared.value.is_none()
                && s.shared == shared.value.as_deref().map(fingerprint)
                && s.here == here.map(fingerprint)
        })
    }

    /// L'archivio locale di queste voci si e' rovinato: le mancanti non sono cancellazioni e i
    /// valori predefiniti non sono modifiche. Valgono le voci sincronizzate.
    pub fn forget(&mut self, prefix: &str) {
        self.seen.retain(|k, _| !k.starts_with(prefix));
        if !self.lost.iter().any(|p| p == prefix) {
            self.lost.push(prefix.to_string());
        }
    }
}

/// Nome di file accettato da un altro PC: niente percorsi ne' nomi riservati di Windows.
pub fn safe_file_name(name: &str, extension: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").to_ascii_lowercase();
    let reserved = ["con", "prn", "aux", "nul", "conin$", "conout$"].contains(&stem.trim())
        || (stem.trim().chars().count() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.trim().ends_with(|c: char| c.is_numeric()));
    !reserved
        && !stem.trim().is_empty()
        && name.len() <= 120
        && name.ends_with(extension)
        && name.trim() == name
        && !name
            .chars()
            .any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(v: &[(&str, &str)]) -> BTreeMap<String, String> {
        v.iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    fn records(v: &[(&str, i64, Option<&str>)]) -> BTreeMap<String, Record> {
        v.iter()
            .map(|(k, t, v)| {
                (
                    (*k).to_string(),
                    Record {
                        updated_at: *t,
                        value: v.map(str::to_string),
                    },
                )
            })
            .collect()
    }

    #[test]
    fn a_new_pc_never_wins_with_its_defaults() {
        let r = Shadow::default().stamp(&map(&[("set:theme", "system")]), 500);
        assert_eq!(r["set:theme"].updated_at, NEWCOMER);
    }

    #[test]
    fn edits_deletions_and_untouched_values_are_told_apart() {
        let merged = records(&[
            ("a", 10, Some("1")),
            ("b", 20, Some("2")),
            ("c", 30, Some("3")),
            ("gone", 40, None),
        ]);
        let s = Shadow::aligned(&merged, &map(&[("a", "1"), ("b", "2"), ("c", "3")]));
        let r = s.stamp(&map(&[("a", "1"), ("b", "nuovo"), ("d", "4")]), 100);
        assert_eq!(
            r,
            records(&[
                ("a", 10, Some("1")),
                ("b", 100, Some("nuovo")),
                ("c", 100, None),
                ("d", 100, Some("4")),
                ("gone", 40, None),
            ])
        );
        // orologio indietro: la modifica vale comunque piu' della versione da cui parte
        let late = s.stamp(&map(&[("a", "1"), ("b", "nuovo"), ("c", "3")]), 5);
        assert_eq!(late["b"].updated_at, 21);
    }

    #[test]
    fn damaged_or_unsupported_values_are_not_deletions() {
        let merged = records(&[
            ("rule:1", 10, Some("x")),
            ("set:a", 10, Some("scelto")),
            ("futura:1", 10, Some("y")),
        ]);
        // "futura" non si e' potuta applicare qui; le regole si rovinano, le impostazioni
        // ripartono dai valori predefiniti
        let mut s = Shadow::aligned(&merged, &map(&[("rule:1", "x"), ("set:a", "scelto")]));
        s.forget("rule:");
        s.forget("set:");
        let r = s.stamp(&map(&[("set:a", "predefinito")]), 100);
        assert_eq!(r, records(&[("set:a", NEWCOMER, Some("predefinito"))]));
    }

    #[test]
    fn a_deletion_that_was_not_applied_here_does_not_come_back() {
        // cancellata altrove, ma qui e' rimasta (workspace con schede aperte)
        let merged = records(&[("ws:x", 50, None)]);
        let s = Shadow::aligned(&merged, &map(&[("ws:x", "v")]));
        assert_eq!(
            s.stamp(&map(&[("ws:x", "v")]), 100),
            records(&[("ws:x", 50, None)])
        );
        // se pero' la si modifica, torna per tutti
        assert_eq!(
            s.stamp(&map(&[("ws:x", "v2")]), 100),
            records(&[("ws:x", 100, Some("v2"))])
        );
    }

    #[test]
    fn file_names_from_other_pcs() {
        for ok in ["mio.user.js", "Script con spazi.js", "perche'.js"] {
            assert!(safe_file_name(ok, ".js"), "{ok}");
        }
        for bad in [
            "..\\avvio.js",
            "../a.js",
            "C:a.js",
            "a.js:flusso.js",
            "con.js",
            "LPT1.js",
            "com\u{b9}.js",
            ".js",
            " a.js",
            "a.css",
            "a\n.js",
            "",
        ] {
            assert!(!safe_file_name(bad, ".js"), "{bad}");
        }
    }
}
