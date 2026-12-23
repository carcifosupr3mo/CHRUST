//! Sessione Google "web": il login fatto nel browser (cookie di WebView2) collega l'account
//! senza Client ID OAuth. Nome/email arrivano dal DOM delle pagine Google, le mail non lette dal
//! feed Atom di Gmail letto nella scheda Gmail (stessa origine, nessuna chiave).

use super::BrowserApp;
use common::settings::WebAccount;
use engine::TabId;
use std::collections::HashMap;

/// Stato in memoria della sessione web per ogni workspace.
#[derive(Debug, Default)]
pub struct WebState {
    pub signed: HashMap<String, bool>,
    /// workspace -> (non lette, (mittente, oggetto))
    pub mail: HashMap<String, (u32, Vec<(String, String)>)>,
    /// Workspace per cui Gmail ha gia' dato il conteggio vero: il titolo non lo cambia piu'.
    pub counted: std::collections::HashSet<String>,
    /// Sondare i cookie appena il workspace attivo ha una WebView.
    pub probe_due: bool,
    /// Numero di risposte dei sondaggi cookie ricevute (diagnostica/selftest).
    pub probes_seen: u32,
}

/// google.<tld>, *.google.<tld> o youtube.com (anche sottodomini).
pub fn is_google_host(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    if h == "youtube.com" || h.ends_with(".youtube.com") {
        return true;
    }
    let labels: Vec<&str> = h.split('.').collect();
    // [..., "google", tld] oppure [..., "google", "co", "uk"]
    let Some(pos) = labels.iter().rposition(|l| *l == "google") else {
        return false;
    };
    let tail = &labels[pos + 1..];
    // Solo domini di Google (lista esplicita): niente euristiche sui TLD, che
    // permetterebbero host registrabili come google.com.xyz.
    const CC: &[&str] = &[
        "com", "it", "de", "fr", "es", "nl", "be", "at", "ch", "pl", "pt", "ru", "se", "no", "dk",
        "fi", "ie", "cz", "gr", "hu", "ro", "sk", "bg", "hr", "si", "lt", "lv", "ee", "ca", "cl",
        "ae", "ua", "rs", "lu", "is", "dz", "tn", "sn", "cm", "ci", "cd", "cg", "mu", "ba", "mk",
        "al", "am", "az", "ge", "kz", "kg", "tm", "tj", "uz", "by", "md", "mn", "lk", "np", "bt",
        "mv", "la", "kh", "bf", "ne", "td", "ga", "gm", "rw", "so", "dj", "mg", "mw", "mr", "ml",
    ];
    const SLD_CO: &[&str] = &[
        "uk", "jp", "in", "kr", "id", "il", "nz", "th", "za", "ve", "ke", "ma", "tz", "ug", "zm",
        "zw", "bw", "mz", "ao", "ls", "cr", "hu", "ck", "uz",
    ];
    const SLD_COM: &[&str] = &[
        "ar", "au", "br", "co", "eg", "hk", "mx", "my", "ng", "pe", "ph", "pk", "sa", "sg", "tr",
        "tw", "ua", "vn", "bd", "bh", "bn", "bo", "cu", "cy", "do", "ec", "et", "fj", "gh", "gi",
        "gt", "jm", "kh", "kw", "lb", "ly", "mt", "na", "ni", "np", "om", "pa", "pg", "pr", "py",
        "qa", "sb", "sl", "sv", "tj", "uy", "vc",
    ];
    match tail {
        [t] => CC.contains(t),
        [sld, t] => match *sld {
            "co" => SLD_CO.contains(t),
            "com" => SLD_COM.contains(t),
            _ => false,
        },
        _ => false,
    }
}

pub fn is_google_url(url: &str) -> bool {
    url.starts_with("https://") && is_google_host(&super::host_of(url))
}

fn looks_like_email(s: &str) -> bool {
    let Some((user, dom)) = s.split_once('@') else {
        return false;
    };
    !user.is_empty()
        && dom.contains('.')
        && s.len() <= 254
        && !s
            .chars()
            .any(|c| c.is_whitespace() || "<>()\"'".contains(c))
}

/// "Account Google: Mario Rossi (mario@gmail.com)" -> ("Mario Rossi", "mario@gmail.com").
pub fn parse_aria_label(label: &str) -> Option<(String, String)> {
    let (_, rest) = label.split_once(':')?;
    let open = rest.rfind('(')?;
    let close = rest[open..].find(')')? + open;
    let email = rest[open + 1..close].trim();
    let name = rest[..open].trim();
    looks_like_email(email).then(|| (name.to_string(), email.to_string()))
}

/// Titolo di una scheda Gmail: "Posta in arrivo (3) - mario@gmail.com - Gmail".
///
/// Si legge da destra: aprendo un messaggio l'inizio del titolo e' l'oggetto, cioe' testo scelto
/// da chi l'ha spedito. L'account e' il penultimo pezzo, per intero; il conteggio vale solo se
/// chiude la parte prima.
pub fn parse_gmail_title(title: &str) -> (Option<u32>, Option<String>) {
    let mut it = title.rsplitn(3, " - ");
    let (_product, account, head) = (it.next(), it.next(), it.next());
    let email = account
        .map(str::trim)
        .filter(|a| looks_like_email(a))
        .map(str::to_string);
    let unread = head.filter(|_| email.is_some()).and_then(|h| {
        let h = h.trim_end().strip_suffix(')')?;
        let n = &h[h.rfind('(')? + 1..];
        let digits = !n.is_empty() && n.len() <= 6 && n.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| n.parse().ok()).flatten()
    });
    (unread, email)
}

fn clip(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

impl BrowserApp {
    /// Chiede a WebView2 se il workspace attivo ha i cookie di sessione Google.
    pub(super) fn probe_google_web(&mut self) {
        let ws = self.model.active_ws.clone();
        if !self.engine.probe_google_session(&ws) {
            self.gweb.probe_due = true;
        }
    }

    pub(super) fn on_google_session(&mut self, profile: &str, signed_in: bool) {
        // il profilo WebView2 coincide con l'id del workspace
        let ws = profile.to_string();
        self.gweb.probes_seen += 1;
        self.gweb.signed.insert(ws.clone(), signed_in);
        if !signed_in {
            self.gweb.mail.remove(&ws);
            self.gweb.counted.remove(&ws);
            let before = self.feat.settings.web_accounts.len();
            self.feat
                .settings
                .web_accounts
                .retain(|a| a.workspace != ws);
            if before != self.feat.settings.web_accounts.len() {
                self.feat.save();
                self.refresh_settings_view();
            }
        }
        self.sync_web_view();
    }

    fn trusted_google(&self, tab: TabId, source: &str, mail_only: bool) -> bool {
        let top_ok = self
            .engine
            .url(tab)
            .ok()
            .is_some_and(|u| super::host_of(&u) == super::host_of(source));
        let host = super::host_of(source);
        // l'account mostrato e' quello del workspace: le schede con un'altra identita' non contano
        let own = self.model.tab(tab).is_some_and(|t| t.identity.is_empty());
        own && top_ok
            && source.starts_with("https://")
            && if mail_only {
                host == "mail.google.com"
            } else {
                is_google_host(&host)
            }
    }

    pub(super) fn on_google_account(&mut self, tab: TabId, name: &str, email: &str, source: &str) {
        if !self.trusted_google(tab, source, false) || !looks_like_email(email) {
            return;
        }
        let ws = self.model.active_ws.clone();
        let acct = WebAccount {
            workspace: ws.clone(),
            name: clip(name.trim(), 80),
            email: clip(email.trim(), 254),
        };
        // se la pagina non da' il nome, mantieni quello gia' noto per la stessa email
        let known = self
            .feat
            .settings
            .web_accounts
            .iter()
            .find(|a| a.workspace == ws && a.email == acct.email)
            .map(|a| a.name.clone())
            .unwrap_or_default();
        let acct = WebAccount {
            name: if acct.name.is_empty() {
                known
            } else {
                acct.name
            },
            ..acct
        };
        self.gweb.signed.insert(ws.clone(), true);
        let list = &mut self.feat.settings.web_accounts;
        match list.iter_mut().find(|a| a.workspace == ws) {
            Some(a) if *a == acct => {}
            Some(a) => {
                *a = acct;
                self.feat.save();
            }
            None => {
                list.push(acct);
                self.feat.save();
            }
        }
        self.refresh_settings_view();
        self.sync_web_view();
    }

    pub(super) fn on_gmail_feed(
        &mut self,
        tab: TabId,
        unread: u32,
        items: Vec<(String, String)>,
        source: &str,
    ) {
        if !self.trusted_google(tab, source, true) {
            return;
        }
        let items = items
            .into_iter()
            .take(5)
            .map(|(f, s)| (clip(&f, 80), clip(&s, 160)))
            .collect();
        self.gweb.counted.insert(self.model.active_ws.clone());
        self.gweb
            .mail
            .insert(self.model.active_ws.clone(), (unread, items));
        self.sync_web_view();
    }

    pub fn gweb_probes(&self) -> u32 {
        self.gweb.probes_seen
    }

    pub fn gweb_signed(&self, ws: &str) -> Option<bool> {
        self.gweb.signed.get(ws).copied()
    }

    /// Fattore di zoom dell'interfaccia (scala testo 85..125 %).
    pub fn ui_zoom(&self) -> f32 {
        self.ctx.zoom_factor()
    }

    /// Solo self-test: simula login/logout web senza passare dai controlli di origine.
    pub fn debug_web_session(
        &mut self,
        signed: bool,
        name: &str,
        email: &str,
        unread: Option<u32>,
    ) {
        let ws = self.model.active_ws.clone();
        if signed {
            self.feat
                .settings
                .web_accounts
                .retain(|a| a.workspace != ws);
            self.feat.settings.web_accounts.push(WebAccount {
                workspace: ws.clone(),
                name: name.to_string(),
                email: email.to_string(),
            });
            if let Some(n) = unread {
                self.gweb.mail.insert(
                    ws.clone(),
                    (
                        n,
                        vec![
                            ("Mario Rossi".into(), "Riunione di domani".into()),
                            ("Calendar".into(), "Invito: Revisione trimestrale".into()),
                        ],
                    ),
                );
            }
            self.on_google_session(&ws, true);
        } else {
            self.on_google_session(&ws, false);
        }
    }

    /// Titolo della scheda Gmail: contatore non lette ed email, senza feed.
    pub(super) fn on_gmail_title(&mut self, tab: TabId, title: &str) {
        let is_gmail = self
            .model
            .tab(tab)
            .is_some_and(|t| t.identity.is_empty() && super::host_of(&t.url) == "mail.google.com");
        if !is_gmail {
            return;
        }
        let (unread, email) = parse_gmail_title(title);
        let ws = self.model.active_ws.clone();
        // il titolo serve solo finche' Gmail non ha risposto: poi valgono conteggio e account veri
        if let Some(n) = unread.filter(|_| !self.gweb.counted.contains(&ws)) {
            let e = self.gweb.mail.entry(ws.clone()).or_default();
            e.0 = n;
        }
        if let Some(email) = email {
            let known = self
                .feat
                .settings
                .web_accounts
                .iter()
                .any(|a| a.workspace == ws);
            if !known {
                self.on_google_account(tab, "", &email, "https://mail.google.com/");
            }
        }
        self.sync_web_view();
    }

    /// Copia lo stato della sessione web del workspace attivo nella vista UI.
    pub(super) fn sync_web_view(&mut self) {
        let ws = self.model.active_ws.clone();
        let signed = self.gweb.signed.get(&ws).copied().unwrap_or(false);
        let acct = self
            .feat
            .settings
            .web_accounts
            .iter()
            .find(|a| a.workspace == ws);
        let g = &mut self.shell.google;
        g.web_signed_in = signed;
        g.web_name = acct
            .filter(|_| signed)
            .map(|a| a.name.clone())
            .unwrap_or_default();
        g.web_email = acct
            .filter(|_| signed)
            .map(|a| a.email.clone())
            .unwrap_or_default();
        match self.gweb.mail.get(&ws).filter(|_| signed) {
            Some((n, items)) => {
                g.web_unread = Some(*n);
                g.web_mail.clone_from(items);
            }
            None => {
                g.web_unread = None;
                g.web_mail.clear();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_hosts() {
        for h in [
            "google.com",
            "www.google.com",
            "accounts.google.com",
            "mail.google.com",
            "myaccount.google.com",
            "www.google.co.uk",
            "google.it",
            "youtube.com",
            "www.youtube.com",
        ] {
            assert!(is_google_host(h), "{h}");
        }
        for h in [
            "evil.com",
            "google.com.evil.com",
            "notgoogle.com",
            "google.evil.example",
            "google.abc.de",
            "google.com.xyz",
            "www.google.com.top",
            "google.co.io",
            "google.xx",
            "youtube.com.evil.net",
            "",
        ] {
            assert!(!is_google_host(h), "{h}");
        }
    }

    #[test]
    fn aria_label_parsing() {
        assert_eq!(
            parse_aria_label("Account Google: Mario Rossi (mario@gmail.com)"),
            Some(("Mario Rossi".into(), "mario@gmail.com".into()))
        );
        assert_eq!(
            parse_aria_label("Google Account: Ann Lee\n(ann@example.org)"),
            Some(("Ann Lee".into(), "ann@example.org".into()))
        );
        assert_eq!(parse_aria_label("Accedi"), None);
        assert_eq!(parse_aria_label("Account: X (non-email)"), None);
    }

    #[test]
    fn gmail_title() {
        assert_eq!(
            parse_gmail_title("Posta in arrivo (12) - mario@gmail.com - Gmail"),
            (Some(12), Some("mario@gmail.com".into()))
        );
        assert_eq!(
            parse_gmail_title("Inbox - ann@example.org - Gmail"),
            (None, Some("ann@example.org".into()))
        );
        assert_eq!(parse_gmail_title("Gmail"), (None, None));
        // l'oggetto di un messaggio non decide ne' l'account ne' il conteggio
        let mario = Some("mario@gmail.com".to_string());
        for (title, unread) in [
            (
                "(999) Avviso supporto@evil.example - mario@gmail.com - Gmail",
                None,
            ),
            ("Ciao - x@evil.example - mario@gmail.com - Gmail", None),
            ("Vinci (5) premi - mario@gmail.com - Gmail", None),
            ("Posta (1234567) - mario@gmail.com - Gmail", None),
            (
                "Posta in arrivo (3) - mario@gmail.com - Posta di Scuola",
                Some(3),
            ),
        ] {
            assert_eq!(parse_gmail_title(title), (unread, mario.clone()), "{title}");
        }
        assert_eq!(
            parse_gmail_title("Ciao (9) - x@evil.example - Gmail - altro"),
            (None, None)
        );
    }
}
