//! Scudo anti-truffa: un sito che chiede una password somiglia a uno dei tuoi senza esserlo?
//!
//! Tutto si decide qui, sul PC: nessun indirizzo esce. Si aggiunge a SmartScreen, non lo
//! sostituisce. I siti veri di riferimento sono quelli dell'archivio password e un elenco di
//! marchi spesso imitati, ciascuno con i suoi domini autentici.

use crate::webapps::site;
use std::sync::LazyLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// Scritto in modo quasi uguale (lettera cambiata, scambiata, aggiunta o tolta).
    Typo,
    /// Caratteri che si leggono come altri: `rn` per `m`, `0` per `o`, lettere di altri alfabeti.
    Glyphs,
    /// Lettere di alfabeti diversi nella stessa parola.
    MixedScripts,
    /// Il nome vero sta in un punto dell'indirizzo che non conta.
    Inside,
    /// Stesso nome, finale diverso.
    Ending,
    FirstTime,
    PlainHttp,
    PublicIp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Da sapere: una riga, senza fermare.
    Notice,
    /// Quasi certamente un'imitazione: la pagina si copre finche' non decidi.
    Danger,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub level: Level,
    pub reasons: Vec<Reason>,
    /// Dominio vero a cui somiglia.
    pub real: Option<String>,
}

/// Marchi spesso imitati: il primo dominio e' quello mostrato, gli altri sono autentici.
/// `*` = parola comune o nome cortissimo: da solo, dentro un altro nome, non dice nulla.
const BRANDS: &[&str] = &[
    "paypal.com paypal.me paypalobjects.com",
    "google.com gmail.com youtube.com *goo.gl google.it googleapis.com withgoogle.com *blog.google",
    "microsoft.com *live.com microsoftonline.com *office.com *outlook.com *windows.com office365.com *sharepoint.com hotmail.com",
    "*apple.com icloud.com",
    "*amazon.com amazon.it amazon.de amazon.fr amazon.es amazon.co.uk amazonaws.com amazonpay.com *aws.amazon.com",
    "facebook.com *fb.com *messenger.com *meta.com",
    "instagram.com",
    "whatsapp.com whatsapp.net",
    "netflix.com",
    "spotify.com",
    "linkedin.com",
    "twitter.com *x.com",
    "telegram.org telegram.me",
    "dropbox.com",
    "github.com github.io githubusercontent.com",
    "*steampowered.com steamcommunity.com",
    "coinbase.com",
    "binance.com",
    "metamask.io",
    "*ledger.com",
    "revolut.com",
    "satispay.com",
    "nexi.it",
    "*poste.it posteitaliane.it postepay.it",
    "intesasanpaolo.com",
    "unicredit.it unicreditgroup.eu unicredit.com",
    "bancobpm.it",
    "fineco.it finecobank.com",
    "bper.it",
    "mediolanum.it bancamediolanum.it",
    "*hype.it",
    "inps.it",
    "agenziaentrate.gov.it agenziaentrate.it",
    "aruba.it arubacloud.com",
    "*libero.it",
    "*virgilio.it",
    "tiscali.it",
    "ebay.com ebay.it ebay.de ebay.co.uk",
    "subito.it",
    "zalando.it zalando.com zalando.de",
    "booking.com",
    "airbnb.com airbnb.it",
    "bartolini.it brt.it",
    "*dhl.com dhl.it dhl.de",
    "fedex.com",
    "*ups.com",
    "postfinance.ch",
    "swisscom.ch bluewin.ch",
    "raiffeisen.ch raiffeisen.it raiffeisen.at",
    "*ricardo.ch",
    "digitec.ch galaxus.ch",
    "mastercard.com",
    "americanexpress.com",
    "trenitalia.com",
    "vodafone.it vodafone.com vodafone.de vodafone.co.uk",
    "proton.me protonmail.com",
    "bitwarden.com",
    "lastpass.com",
];

/// Parole usate per rendere credibile un nome falso.
const BAIT: &[&str] = &[
    "login",
    "signin",
    "secure",
    "security",
    "verify",
    "verification",
    "account",
    "accounts",
    "support",
    "update",
    "confirm",
    "wallet",
    "recovery",
    "unlock",
    "billing",
    "service",
    "help",
    "auth",
    "id",
    "pay",
    "refund",
    "bonus",
    "gift",
    "accesso",
    "accedi",
    "sicurezza",
    "sicuro",
    "verifica",
    "verificare",
    "conferma",
    "aggiorna",
    "aggiornamento",
    "assistenza",
    "supporto",
    "servizio",
    "clienti",
    "cliente",
    "conto",
    "rimborso",
    "sblocco",
    "pacco",
    "spedizione",
    "consegna",
    "tracking",
    "home",
    "banking",
    "app",
    "online",
    "web",
    "official",
    "ufficiale",
    "italia",
    "mfa",
    "sso",
    "portal",
    "center",
    "centro",
];

/// Finali spesso regalati o usati per siti di poche ore.
const RISKY: &[&str] = &[
    "tk", "ml", "ga", "cf", "gq", "xyz", "top", "click", "link", "zip", "mov", "icu", "buzz",
    "rest", "cam", "cyou", "cfd", "sbs", "quest", "monster", "country", "kim", "work", "support",
    "live", "site", "online", "website", "space", "fun", "pw", "ws", "info", "biz",
];

/// Un dominio vero: nome registrabile, parte che lo distingue e la sua sagoma.
#[derive(Debug, Clone)]
struct Real {
    site: String,
    label: String,
    shape: String,
    common: bool,
}

impl Real {
    fn new(domain: &str, common: bool) -> Self {
        let site = site(domain);
        let label = label(&site).to_string();
        Self {
            shape: shape(&label),
            site,
            label,
            common,
        }
    }
}

/// Domini autentici dei marchi, preparati una volta sola.
static GENUINE: LazyLock<Vec<(Real, &'static str)>> = LazyLock::new(|| {
    let mut all: Vec<(Real, &str)> = Vec::new();
    for d in BRANDS.iter().flat_map(|b| b.split(' ')) {
        let name = d.trim_start_matches('*');
        all.push((Real::new(name, d.starts_with('*')), name));
    }
    all
});

/// Il sito in esame, letto una volta per tutti i confronti.
struct Seen {
    label: String,
    shape: String,
    ending: String,
    /// Cio' che viene prima del dominio registrabile.
    sub: String,
    name_words: Vec<String>,
    sub_words: Vec<String>,
    bait: bool,
}

impl Seen {
    fn new(host: &str, here: &str) -> Self {
        let mine = readable(here);
        let whole = readable(host);
        let sub = whole
            .strip_suffix(&mine)
            .unwrap_or("")
            .trim_end_matches('.')
            .to_string();
        let words = |s: &str| -> Vec<String> { s.split(['.', '-']).map(str::to_string).collect() };
        let label = label(&mine).to_string();
        let (name_words, sub_words) = (words(&label), words(&sub));
        // `instagram-help.center`: anche il finale puo' fare da esca
        let ending = ending(here).to_string();
        let bait = name_words
            .iter()
            .chain(&sub_words)
            .map(String::as_str)
            .chain(ending.split('.'))
            .any(|w| BAIT.contains(&w));
        Self {
            shape: shape(&label),
            ending,
            label,
            sub,
            name_words,
            sub_words,
            bait,
        }
    }
}

/// Prima parte di un dominio registrabile: `paypal` di `paypal.com`.
fn label(site: &str) -> &str {
    site.split('.').next().unwrap_or(site)
}

fn ending(site: &str) -> &str {
    site.split_once('.').map_or("", |(_, e)| e)
}

/// Lettera latina a cui un carattere somiglia.
fn plain(c: char) -> &'static str {
    match c {
        'а' | 'ɑ' | 'α' | 'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' | 'ạ' | 'ả' => {
            "a"
        }
        'Ь' | 'ь' | 'ƅ' | 'ḅ' => "b",
        'с' | 'ϲ' | 'ç' | 'ć' | 'č' | 'ċ' | 'ĉ' => "c",
        'ԁ' | 'ɗ' | 'đ' | 'ď' | 'ḍ' => "d",
        'е' | 'ё' | 'ε' | 'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' | 'ĕ' | 'ẹ' | 'ҽ' => {
            "e"
        }
        'ƒ' => "f",
        'ɡ' | 'ġ' | 'ğ' | 'ģ' | 'ĝ' | 'ǥ' => "g",
        'һ' | 'ħ' | 'ĥ' | 'ḥ' => "h",
        'і' | 'ї' | 'ι' | 'ı' | 'ì' | 'í' | 'î' | 'ï' | 'ī' | 'ĭ' | 'į' | 'ị' | 'ӏ' | 'ł' | 'ľ'
        | 'ĺ' | 'ļ' | 'ḷ' | 'ǀ' => "l",
        'ј' | 'ĵ' => "j",
        'к' | 'κ' | 'ķ' | 'ƙ' | 'ḳ' => "k",
        'м' | 'ṃ' => "m",
        'п' | 'η' | 'ñ' | 'ń' | 'ň' | 'ņ' | 'ŋ' | 'ṇ' | 'ո' => "n",
        'о' | 'ο' | 'σ' | 'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'ơ' | 'ọ' | 'օ' => {
            "o"
        }
        'р' | 'ρ' | 'þ' => "p",
        'ԛ' | 'գ' => "q",
        'г' | 'ŕ' | 'ř' | 'ŗ' => "r",
        'ѕ' | 'ś' | 'š' | 'ş' | 'ș' | 'ŝ' | 'ṣ' => "s",
        'т' | 'τ' | 'ţ' | 'ť' | 'ț' | 'ŧ' | 'ṭ' => "t",
        'υ' | 'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ư' | 'ụ' | 'ս' => {
            "u"
        }
        'ν' | 'ѵ' | 'ṿ' => "v",
        'ԝ' | 'ω' | 'ŵ' | 'ẁ' | 'ẃ' | 'ẅ' => "w",
        'х' | 'χ' => "x",
        'у' | 'γ' | 'ý' | 'ÿ' | 'ŷ' | 'ỳ' | 'ỵ' => "y",
        'ž' | 'ź' | 'ż' | 'ẓ' => "z",
        '0' => "o",
        '1' | 'i' => "l",
        '3' => "e",
        '5' => "s",
        '8' => "b",
        _ => "",
    }
}

/// Come si legge un nome a colpo d'occhio: due nomi con la stessa sagoma si confondono.
fn shape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match plain(c) {
            "" => out.push(c),
            p => out += p,
        }
    }
    out.replace("rn", "m").replace("vv", "w").replace("cl", "d")
}

/// Lettere aggiunte, tolte, cambiate o scambiate tra due nomi.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, v) in d[0].iter_mut().enumerate() {
        *v = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = best;
        }
    }
    d[a.len()][b.len()]
}

#[derive(Clone, Copy, PartialEq)]
enum Script {
    Latin,
    Cyrillic,
    Greek,
    Armenian,
    Other,
}

fn script(c: char) -> Option<Script> {
    match c as u32 {
        0x30..=0x39 | 0x2D => None,
        0x41..=0x24F | 0x250..=0x2AF | 0x1E00..=0x1EFF => Some(Script::Latin),
        0x370..=0x3FF | 0x1F00..=0x1FFF => Some(Script::Greek),
        0x400..=0x52F => Some(Script::Cyrillic),
        0x530..=0x58F => Some(Script::Armenian),
        _ => Some(Script::Other),
    }
}

/// Alfabeti che si confondono tra loro nella stessa parola. Il giapponese, per esempio, mescola
/// caratteri diversi per natura: non conta.
fn mixed(word: &str) -> bool {
    let mut seen: Vec<Script> = Vec::new();
    for s in word.chars().filter_map(script) {
        if s != Script::Other && !seen.contains(&s) {
            seen.push(s);
        }
    }
    seen.len() > 1
}

/// Indirizzo come si legge, dai caratteri `xn--...`.
pub fn readable(host: &str) -> String {
    let (s, r) = idna::domain_to_unicode(host);
    if r.is_ok() { s } else { host.to_string() }
}

fn private_ip(host: &str) -> Option<bool> {
    let h = host.trim_start_matches('[').trim_end_matches(']');
    Some(match h.parse::<std::net::IpAddr>().ok()? {
        std::net::IpAddr::V4(a) => a.is_private() || a.is_loopback() || a.is_link_local(),
        std::net::IpAddr::V6(a) => a.is_loopback() || (a.segments()[0] & 0xfe00) == 0xfc00,
    })
}

/// Giudizio su `host`, che chiede una password. `mine`: domini registrabili dell'archivio;
/// `seen`: il sito era gia' stato visitato in passato.
pub fn check(host: &str, https: bool, mine: &[String], seen: bool) -> Option<Verdict> {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host == "localhost" || host.ends_with(".localhost") {
        return None;
    }
    if let Some(private) = private_ip(&host) {
        return (!private).then(|| Verdict {
            level: Level::Notice,
            reasons: vec![Reason::PublicIp],
            real: None,
        });
    }
    let here = site(&host);
    // casa, ufficio: nomi senza dominio pubblico
    if !host.contains('.')
        || [".local", ".lan", ".home", ".internal"]
            .iter()
            .any(|e| host.ends_with(e))
    {
        return None;
    }
    let known = |s: &str| mine.iter().any(|m| m == s);
    let official = GENUINE.iter().any(|(_, d)| *d == here || *d == host);
    let mut reasons = Vec::new();
    if !known(&here) && !official {
        let looks = Seen::new(&host, &here);
        let own: Vec<Real> = mine
            .iter()
            .filter(|m| m.parse::<std::net::IpAddr>().is_err() && m.contains('.'))
            .map(|m| Real::new(m, false))
            .collect();
        for r in own.iter().chain(GENUINE.iter().map(|(r, _)| r)) {
            if let Some(why) = compare(&looks, r) {
                return Some(Verdict {
                    level: Level::Danger,
                    reasons: vec![why],
                    real: Some(r.site.clone()),
                });
            }
        }
        let shown = readable(&host);
        if shown.split('.').any(mixed) {
            return Some(Verdict {
                level: Level::Danger,
                reasons: vec![Reason::MixedScripts],
                real: None,
            });
        }
    }
    if !https {
        reasons.push(Reason::PlainHttp);
    }
    if !seen && !known(&here) {
        reasons.push(Reason::FirstTime);
    }
    (!reasons.is_empty()).then_some(Verdict {
        level: Level::Notice,
        reasons,
        real: None,
    })
}

/// Il sito `s` imita `real`?
fn compare(s: &Seen, real: &Real) -> Option<Reason> {
    let (a, b) = (s.label.as_str(), real.label.as_str());
    let (len, n) = (a.chars().count(), b.chars().count());
    if a == b {
        // stesso nome: i siti veri hanno spesso piu' finali, quelli usa e getta si riconoscono
        let last = s.ending.rsplit('.').next().unwrap_or("");
        return (n >= 4 && RISKY.contains(&last)).then_some(Reason::Ending);
    }
    if n >= 4 && s.shape == real.shape {
        return Some(Reason::Glyphs);
    }
    // un nome corto dista poco da mille altri; togliere una lettera a un nome corto da' spesso
    // un'altra parola vera
    if len.abs_diff(n) <= 2 && n >= 6 {
        let near = distance(a, b);
        let first = a.chars().next() == b.chars().next();
        let one = near == 1 && (first || n >= 8) && (n >= 7 || len >= n);
        if one || (n >= 11 && near == 2 && first) {
            return Some(Reason::Typo);
        }
    }
    // il nome vero dentro un indirizzo altrui: `paypal.com.accesso.net`, `paypal-verifica.com`
    if format!(".{}.", s.sub).contains(&format!(".{}.", real.site)) {
        return Some(Reason::Inside);
    }
    if n < 4 {
        // `dhl-tracking.top`: solo se il nome comincia cosi'
        let begins = s.bait && s.name_words.len() > 1 && s.name_words[0] == b;
        return (n == 3 && begins).then_some(Reason::Inside);
    }
    let is_real = |w: &String| w == b || (n >= 5 && shape(w) == real.shape);
    if s.bait
        && (s.name_words.iter().any(is_real) || (!real.common && s.sub_words.iter().any(is_real)))
    {
        return Some(Reason::Inside);
    }
    // attaccato, senza trattino: `paypalverifica.com`
    let rest = a.strip_prefix(b).or(a.strip_suffix(b));
    let glued = rest.is_some_and(|r| BAIT.contains(&r.trim_matches('-')));
    (n >= 6 && !real.common && glued).then_some(Reason::Inside)
}

impl Reason {
    /// Spiegazione per l'utente.
    pub fn text(&self) -> &'static str {
        match self {
            Reason::Typo => {
                "Il nome e' quasi uguale a quello di un sito che conosci: cambia qualche lettera."
            }
            Reason::Glyphs => {
                "Il nome si legge come quello di un sito che conosci, ma e' scritto con altri caratteri."
            }
            Reason::MixedScripts => {
                "Il nome mescola lettere di alfabeti diversi: e' un trucco per imitare altri siti."
            }
            Reason::Inside => {
                "Il nome vero compare nell'indirizzo, ma in una parte che non conta: il sito e' un altro."
            }
            Reason::Ending => {
                "Il nome e' lo stesso di un sito che conosci, ma il finale e' un altro."
            }
            Reason::FirstTime => "E' la prima volta che apri questo sito e chiede una password.",
            Reason::PlainHttp => {
                "La connessione non e' cifrata: la password viaggerebbe in chiaro."
            }
            Reason::PublicIp => "L'indirizzo e' un numero, non un nome: un sito serio non lo fa.",
        }
    }
}

#[cfg(test)]
#[path = "lookalike_tests.rs"]
mod tests;
