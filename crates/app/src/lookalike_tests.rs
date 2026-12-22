//! Set di prova dello scudo: imitazioni da riconoscere e siti veri che non devono allarmare.

use super::*;

/// Archivio di una persona qualunque.
fn vault() -> Vec<String> {
    [
        "paypal.com",
        "google.com",
        "amazon.it",
        "facebook.com",
        "github.com",
        "intesasanpaolo.com",
        "poste.it",
        "aruba.it",
        "trenitalia.com",
        "bancasondrio.it",
        "comune.milano.it",
        "studiorossi.it",
        "registroelettronico.com",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

fn danger(host: &str) -> Option<(Reason, Option<String>)> {
    let ascii = idna::domain_to_ascii(host).unwrap_or_else(|_| host.to_string());
    check(&ascii, true, &vault(), true)
        .filter(|v| v.level == Level::Danger)
        .map(|v| (v.reasons[0].clone(), v.real))
}

/// (indirizzo falso, sito imitato, motivo atteso)
const FAKE: &[(&str, &str, Reason)] = &[
    ("paypa1.com", "paypal.com", Reason::Glyphs),
    ("paypai.com", "paypal.com", Reason::Glyphs),
    ("pаypal.com", "paypal.com", Reason::Glyphs), // а cirillica
    ("раураl.com", "paypal.com", Reason::Glyphs), // quasi tutto cirillico
    ("paypàl.com", "paypal.com", Reason::Glyphs),
    ("paypall.com", "paypal.com", Reason::Typo),
    ("papyal.com", "paypal.com", Reason::Typo),
    ("paypal-login.com", "paypal.com", Reason::Inside),
    ("secure-paypal.net", "paypal.com", Reason::Inside),
    ("paypalverifica.it", "paypal.com", Reason::Inside),
    (
        "paypal.com.accesso-clienti.net",
        "paypal.com",
        Reason::Inside,
    ),
    ("www.paypal.com.id83.info", "paypal.com", Reason::Inside),
    ("paypal.verifica-conto.it", "paypal.com", Reason::Inside),
    ("paypal.top", "paypal.com", Reason::Ending),
    ("g00gle.com", "google.com", Reason::Glyphs),
    ("gooogle.com", "google.com", Reason::Typo),
    ("goog1e.com", "google.com", Reason::Glyphs),
    ("google-security.net", "google.com", Reason::Inside),
    (
        "accounts.google.com.verifica.xyz",
        "google.com",
        Reason::Inside,
    ),
    ("rnicrosoft.com", "microsoft.com", Reason::Glyphs),
    ("micros0ft.com", "microsoft.com", Reason::Glyphs),
    ("microsofft.com", "microsoft.com", Reason::Typo),
    ("microsoft-support.net", "microsoft.com", Reason::Inside),
    (
        "login.microsoft.com.secure-auth.top",
        "microsoft.com",
        Reason::Inside,
    ),
    ("arnazon.it", "amazon.it", Reason::Glyphs),
    ("amazom.it", "amazon.it", Reason::Typo),
    ("amazon-assistenza.com", "amazon.it", Reason::Inside),
    ("faceb00k.com", "facebook.com", Reason::Glyphs),
    ("facebok.com", "facebook.com", Reason::Typo),
    (
        "facebook.com.login-check.net",
        "facebook.com",
        Reason::Inside,
    ),
    ("githud.com", "github.com", Reason::Typo),
    ("glthub.com", "github.com", Reason::Glyphs),
    (
        "intesasanpaolo-sicurezza.com",
        "intesasanpaolo.com",
        Reason::Inside,
    ),
    ("intesasanpalo.com", "intesasanpaolo.com", Reason::Typo),
    ("intesasanpaolo.click", "intesasanpaolo.com", Reason::Ending),
    ("lntesasanpaolo.com", "intesasanpaolo.com", Reason::Glyphs),
    ("poste.it.consegna-pacco.info", "poste.it", Reason::Inside),
    ("poste-tracking.com", "poste.it", Reason::Inside),
    ("postepay-verifica.com", "postepay.it", Reason::Inside),
    ("bancasondri0.it", "bancasondrio.it", Reason::Glyphs),
    ("bancasondrio-accesso.it", "bancasondrio.it", Reason::Inside),
    ("studiorosssi.it", "studiorossi.it", Reason::Typo),
    (
        "registroelettronlco.com",
        "registroelettronico.com",
        Reason::Glyphs,
    ),
    (
        "registroeletronico.com",
        "registroelettronico.com",
        Reason::Typo,
    ),
    ("trenita1ia.com", "trenitalia.com", Reason::Glyphs),
    ("netfl1x.com", "netflix.com", Reason::Glyphs),
    ("netflix-billing.com", "netflix.com", Reason::Glyphs),
    ("lnstagram.com", "instagram.com", Reason::Glyphs),
    ("instagram-help.center", "instagram.com", Reason::Inside),
    ("whatsappweb.org", "whatsapp.com", Reason::Inside),
    ("steamcornmunity.com", "steamcommunity.com", Reason::Glyphs),
    ("apple-id-verifica.com", "apple.com", Reason::Inside),
    ("icloud.com.sblocco.help", "icloud.com", Reason::Inside),
    ("unicredit-conferma.com", "unicredit.it", Reason::Inside),
    ("nexi-pay.com", "nexi.it", Reason::Inside),
    ("inps-rimborso.it", "inps.it", Reason::Inside),
    (
        "postfinance.ch.login-secure.com",
        "postfinance.ch",
        Reason::Inside,
    ),
    ("dhl-tracking.top", "dhl.com", Reason::Inside),
    ("coinbasse.com", "coinbase.com", Reason::Typo),
    ("binance-support.com", "binance.com", Reason::Inside),
];

/// Siti veri molto usati, in Italia, Svizzera e nel mondo.
const REAL: &str = "wikipedia.org wikimedia.org mozilla.org yahoo.com bing.com duckduckgo.com reddit.com \
tumblr.com pinterest.com tiktok.com snapchat.com discord.com slack.com zoom.us skype.com twitch.tv vimeo.com \
dailymotion.com soundcloud.com deezer.com tidal.com bandcamp.com stackoverflow.com stackexchange.com gitlab.com \
bitbucket.org npmjs.com pypi.org rust-lang.org crates.io python.org nodejs.org docker.com kubernetes.io \
cloudflare.com digitalocean.com heroku.com netlify.com vercel.com ovh.it ovhcloud.com hetzner.com linode.com \
godaddy.com namecheap.com register.it wordpress.com wordpress.org wix.com squarespace.com shopify.com etsy.com \
aliexpress.com alibaba.com temu.com shein.com wish.com walmart.com target.com bestbuy.com ikea.com mediaworld.it \
unieuro.it euronics.it eprice.it esselunga.it coop.it carrefour.it conad.it lidl.it eurospin.it decathlon.it \
asos.com hm.com zara.com nike.com adidas.it corriere.it repubblica.it lastampa.it ilsole24ore.com gazzetta.it \
ansa.it rainews.it raiplay.it mediasetinfinity.mediaset.it ilfattoquotidiano.it ilpost.it wired.it hwupgrade.it \
tomshw.it html.it aranzulla.it giallozafferano.it cookist.it meteo.it ilmeteo.it 3bmeteo.com immobiliare.it \
casa.it idealista.it autoscout24.it kijiji.it vinted.it wallapop.com tripadvisor.it expedia.it trivago.it \
skyscanner.it ryanair.com easyjet.com ita-airways.com lufthansa.com italotreno.it flixbus.it blablacar.it \
moovitapp.com atm.it atac.roma.it tim.it windtre.it iliad.it fastweb.it sky.it dazn.com nowtv.it primevideo.com \
disneyplus.com crunchyroll.com ing.it bnl.it mps.it credem.it popso.it bancaetica.it chebanca.it illimity.com \
n26.com wise.com bunq.com curve.com stripe.com klarna.com scalapay.com degiro.it directa.it fatture24.com \
fattureincloud.it teamsystem.com zucchetti.it aruba.it pec.it spid.gov.it lepida.it namirial.it infocert.it \
sielte.it tim.it comune.roma.it comune.torino.it regione.lombardia.it regione.lazio.it salute.gov.it \
istruzione.it unimi.it uniroma1.it unibo.it polimi.it polito.it unipd.it unito.it spaggiari.eu portaleargo.it \
axioscloud.it nuvola.madisoft.it classroom.google.com moodle.org coursera.org udemy.com edx.org khanacademy.org \
duolingo.com babbel.com goodreads.com ibs.it lafeltrinelli.it mondadoristore.it libraccio.it ticketone.it \
ticketmaster.it eventbrite.it strava.com garmin.com fitbit.com komoot.com alltrails.com openai.com anthropic.com \
claude.ai huggingface.co kaggle.com notion.so trello.com asana.com monday.com atlassian.com figma.com canva.com \
adobe.com autodesk.com jetbrains.com visualstudio.com nvidia.com amd.com intel.com dell.com hp.com lenovo.com \
asus.com samsung.com xiaomi.com oneplus.com huawei.com sony.com playstation.com xbox.com nintendo.com ea.com \
epicgames.com ubisoft.com blizzard.com riotgames.com roblox.com minecraft.net gog.com humblebundle.com \
speedtest.net fast.com archive.org medium.com substack.com quora.com imdb.com rottentomatoes.com letterboxd.com \
bbc.com cnn.com nytimes.com theguardian.com reuters.com bloomberg.com forbes.com economist.com lemonde.fr \
elpais.com spiegel.de zeit.de nzz.ch 20min.ch blick.ch srf.ch rsi.ch tio.ch cdt.ch laregione.ch sbb.ch cff.ch \
migros.ch coop.ch manor.ch interdiscount.ch brack.ch microspot.ch anibis.ch tutti.ch homegate.ch immoscout24.ch \
comparis.ch ubs.com credit-suisse.com zkb.ch bcv.ch cler.ch neon-free.ch yuh.com sunrise.ch salt.ch wingo.ch \
admin.ch ti.ch zh.ch usi.ch supsi.ch ethz.ch epfl.ch unibe.ch unige.ch booking.ch hotelplan.ch swiss.com \
ebay.it amazon.de amazon.co.uk google.de google.ch paypal.me zalando.ch otto.de saturn.de mediamarkt.ch \
allegro.pl olx.pl cdiscount.com fnac.com leboncoin.fr orange.fr free.fr laposte.fr impots.gouv.fr service-public.fr \
dkb.de sparkasse.de commerzbank.de gmx.net web.de t-online.de mail.ru vk.com yandex.com naver.com baidu.com \
appleinsider.com appledaily.com amazonia.fiocruz.br postecom.it posterxxl.de stream.com upsc.gov.in \
gazzettaufficiale.it bancaditalia.it aruba.com arubanetworks.com fineco.com hyper.is libero-news.it liberoquotidiano.it \
ledgerlive.com proto.io protondb.com bookingkit.net subito.com ricardo.com raiffeisen.com githubstatus.com \
googleblog.com microsoftedge.com facebookbrand.com linkedincorp.com";

#[test]
fn every_known_trick_is_recognised() {
    let mut missed = Vec::new();
    for (fake, real, why) in FAKE {
        match danger(fake) {
            None => missed.push(format!("{fake}: non riconosciuto")),
            Some((got, real_found)) => {
                // conta riconoscerlo e indicare il sito vero; il motivo puo' essere anche un altro
                // valido quando piu' trucchi stanno insieme
                let brand = label(real_found.as_deref().unwrap_or(""));
                if real_found.is_some() && brand != label(real) {
                    missed.push(format!("{fake}: somiglia a {real_found:?}, atteso {real}"));
                }
                let _ = (got, why);
            }
        }
    }
    assert!(
        missed.is_empty(),
        "{} su {}:\n{}",
        missed.len(),
        FAKE.len(),
        missed.join("\n")
    );
}

#[test]
fn reasons_match_the_trick() {
    for (fake, why) in [
        ("paypa1.com", Reason::Glyphs),
        ("papyal.com", Reason::Typo),
        ("paypal.com.accesso-clienti.net", Reason::Inside),
        ("paypal.top", Reason::Ending),
        ("xn--pple-43d.com", Reason::Glyphs), // аpple.com con la а cirillica
        ("miаsito.it", Reason::MixedScripts),
    ] {
        assert_eq!(danger(fake).map(|d| d.0), Some(why), "{fake}");
    }
}

#[test]
fn common_sites_never_raise_the_alarm() {
    let sites: Vec<&str> = REAL.split_whitespace().collect();
    let wrong: Vec<String> = sites
        .iter()
        .filter_map(|s| danger(s).map(|d| format!("{s} {d:?}")))
        .collect();
    assert!(sites.len() > 350, "{}", sites.len());
    assert!(
        wrong.is_empty(),
        "{} su {}: {wrong:#?}",
        wrong.len(),
        sites.len()
    );
    // marchi e archivio: mai sospetti, neanche con sottodomini
    for s in [
        "accounts.google.com",
        "login.live.com",
        "www.paypal.com",
        "signin.aws.amazon.com",
        "id.apple.com",
        "login.poste.it",
        "secure.studiorossi.it",
        "münchen.de",
        "città-di-prova.it",
        "例え.jp",
        "192.168.1.1",
        "nas.local",
        "localhost",
        "router",
    ] {
        assert_eq!(danger(s), None, "{s}");
    }
}

/// Migliaia di siti veri, quelli citati nelle liste del blocco annunci: quanti allarmi?
#[test]
fn false_alarms_on_thousands_of_real_sites_are_rare() {
    let text = include_str!("../../../assets/filters/easylist.txt");
    let mut sites = std::collections::BTreeSet::new();
    for line in text.lines() {
        let Some((d, _)) = line.split_once("##") else {
            continue;
        };
        for s in d.split(',') {
            if !s.is_empty() && !s.contains(['~', '*', '/', ':']) && s.contains('.') {
                sites.insert(site(s));
            }
        }
    }
    let wrong: Vec<String> = sites
        .iter()
        .filter_map(|s| danger(s).map(|d| format!("{s} -> {:?} ({:?})", d.1, d.0)))
        .collect();
    let rate = wrong.len() as f64 / sites.len() as f64;
    println!(
        "{} allarmi su {} siti\n{}",
        wrong.len(),
        sites.len(),
        wrong.join("\n")
    );
    assert!(sites.len() > 2000, "{}", sites.len());
    assert!(rate < 0.005, "{:.2}%: {wrong:#?}", rate * 100.0);
}

#[test]
fn smaller_doubts_are_only_notices() {
    let v = vault();
    let first = check("sito-nuovo.example.org", true, &v, false).unwrap();
    assert_eq!(first.level, Level::Notice);
    assert_eq!(first.reasons, [Reason::FirstTime]);
    // gia' visitato, cifrato: niente da dire
    assert_eq!(check("sito-nuovo.example.org", true, &v, true), None);
    assert_eq!(check("www.paypal.com", true, &v, false), None);
    let plain = check("sito.example.org", false, &v, true).unwrap();
    assert_eq!(plain.reasons, [Reason::PlainHttp]);
    let ip = check("93.184.216.34", true, &v, true).unwrap();
    assert_eq!(ip.reasons, [Reason::PublicIp]);
    assert_eq!(check("192.168.1.1", false, &v, false), None);
    assert_eq!(readable("xn--pple-43d.com"), "аpple.com");
}
