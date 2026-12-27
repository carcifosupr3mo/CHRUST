# Chrust — riassunto completo

Aggiornato alla versione **1.10.0** (27 dicembre 2026).

## 1. Che cos'è

Chrust è un browser per Windows scritto in Rust. Le pagine web sono mostrate con WebView2 e l'interfaccia è disegnata con egui.

- **Codice:** https://github.com/carcifosupr3mo/CHRUST (ramo `main`)
- **Ultima release pubblicata:** v1.9.0. La 1.10.0 diventa un aggiornamento quando l'autore firma e pubblica la bozza (sezione 7)
- **Da firmare:** `dist\da-firmare-1.10.0`
- **Struttura:** `app`, `ui`, `engine`, `common`, `storage`, `vault`, `importer`, `google_hub`, `cloud_sync`, `adblock_ext`, `resource_mgr`, `rules`, `extensions`, `release_sign`

## 2. Cosa fa oggi

### Navigazione e schede
- Schede: nuova, chiudi, riapri, duplica, fissa, silenzia, trascina.
- Gruppi colorati in stile Chrome.
- Workspace separati, ciascuno con profilo, pagina di avvio, Home e motore di ricerca propri.
- Più finestre: Ctrl+N, menu "Nuova finestra", riapertura dell'app, oppure trascinando fuori una scheda.
- Vista divisa con quanti riquadri vuoi.
- Sessione ripristinata, anche dopo un aggiornamento (schede, gruppi e vista divisa).

### Barra degli indirizzi
- URL o ricerca, con suggerimenti.
- Scorciatoie integrate a parole intere: `youtube`, `gmail`, `drive`, `calendar`, `maps`, `github`.
- Scorciatoie personali nelle impostazioni (es. `email` → Gmail). Con `%s` nel link cerchi dentro il sito.

### Sicurezza e privacy
- Blocco pubblicità e tracker.
- Solo HTTPS, con l'avviso "Connessione non sicura".
- Protezione dal tracciamento: Base, Bilanciata, Rigorosa.
- Archivio password cifrato (Argon2id + AES-256-GCM, Windows Hello).
- SmartScreen e isolamento dei siti attivi.
- Conferma prima di scaricare file eseguibili.

### RAM e velocità
- Le schede inattive vengono congelate o ibernate.
- Modalità Ultra-Risparmio RAM, automatica sui PC con 8 GB o meno.
- Una scheda ibernata si prepara quando ci passi sopra col mouse (non in Ultra-Risparmio).
- Monitor delle risorse con Maiusc+Esc.

### Aspetto
- Tema Chiaro, Scuro o di Sistema.
- Colore principale a scelta, oppure colori presi dalla foto della Home.
- Home personalizzabile (sfondo, orologio, siti rapidi).
- Scala dell'interfaccia, scritte e pulsanti della barra configurabili.

### Altro
- Pulsante Download con barra di avanzamento e "Salva con nome".
- Clic destro su un'immagine: apri, salva, copia, cerca.
- Popup veri per accessi di lavoro, SSO e pagamenti.
- Pannello Google (Gmail, Calendar, Drive, Meet, Tasks) e sync cifrato su Drive.
- Importazione di preferiti e cronologia da Chrome ed Edge, e di password (CSV) anche da Firefox, Google e Bitwarden, con anteprima.
- RustPass, gestore di password facoltativo: si installa da Chrust e compila gli accessi da solo.
- Aggiornamento automatico da GitHub con verifica SHA-256.

## 2 bis. Novità della 1.6.0

Ogni novità si può spegnere e si apre anche da Ctrl+K scrivendone il nome.

| Novità | In breve | Pagina |
|---|---|---|
| Aggiornamenti sicuri | firma dell'autore, copia prima di aggiornare, ritorno automatico se la versione nuova non parte | |
| Ibernazione invisibile | la scheda riappare subito, con scorrimento e testo non sensibile | |
| Identità per scheda | due account dello stesso sito affiancati, identità temporanee | |
| Macchina del tempo | torna a com'erano schede, gruppi e finestre | `chrust://timeline` |
| Memoria personale | ritrova una pagina da ciò di cui parlava | `chrust://memory` |
| Centro di comando | Ctrl+K cerca tutto ed esegue frasi, con anteprima e annulla | |
| Regole automatiche | "quando apro questo sito, usa questa identità" | `chrust://rules` |
| Motore predittivo | prepara la scheda che stai per aprire | Monitor risorse |
| Sincronizzazione | voce per voce, con versioni precedenti, su Google Drive | `chrust://sync` |
| Estensioni | cartelle Chromium con manifest 3, permessi spiegati | `chrust://extensions` |
| Siti come app | finestra e accessi propri, nel menu Start | `chrust://apps` |
| Archivio e lettura | pagina intera salvata, leggibile senza Internet; F9 modalità lettura | `chrust://archive` |
| Progetti | schede, note e materiale insieme, esportazione per Obsidian | `chrust://projects` |
| Registratore di azioni | ripete una sequenza su un sito approvato, con conferme | `chrust://macros` |
| Scudo anti-truffa | copre i siti che ne imitano altri prima della password | Impostazioni |
| Siti usa e getta | quanto a lungo un sito può ricordarsi di te | `chrust://sites` |
| Centro multimediale | pausa, volume e mini-player di tutte le schede | `chrust://media` |
| Autodiagnosi | ripara i file rovinati e lo spiega; modalità sicura | `chrust://health` |

Tolti su richiesta: assistente IA locale, sincronizzazione senza Google, ponte con il telefono.

## 2 ter. Novità della 1.7.0

| Novità | In breve |
|---|---|
| Finestre uguali | tutte le finestre mostrano le stesse schede, gruppi e workspace; chiuderne una non chiude le schede |
| Gruppi salvati | un gruppo con nome resta nella barra anche chiuso; un clic lo riapre con i suoi siti |
| Claude | al posto dell'assistente: legge e usa i siti che consenti, chiede conferma prima di inviare o cancellare. Dal PC e dall'app sul telefono. Serve Claude Code |

**Corretta una perdita di dati presente fino alla 1.6.0:** con l'avvio su "Nuova scheda" o su un indirizzo, le schede del workspace in uso sparivano al riavvio, e le finestre aggiuntive mostravano i workspace vuoti.

**Corretto un blocco presente nella 1.5.0:** Chrust poteva fermarsi per sempre creando una pagina, soprattutto a batteria o con il PC carico.

## 2 quater. Novità della 1.8.0

| Novità | In breve |
|---|---|
| Sicurezza | revisione di tutto il codice: circa 60 problemi corretti, nessuno critico |
| Popup | le finestre che una pagina apre da sola sono bloccate; puoi aprirle o consentirle a quel sito |
| Barra degli indirizzi | lucchetto aperto sulle connessioni non protette; mai il nome di un sito finto al posto di quello vero |
| Claude | chiede prima di portare su un sito ciò che ha letto in un altro; durante le sue azioni la scheda non va su siti non consentiti |
| Password | fuori dalla cronologia degli appunti di Windows; l'archivio si chiude quando blocchi il PC |
| Velocità | sui PC con più di 8 GB di RAM le pagine si caricano senza i limiti pensati per risparmiare memoria |
| Finestra | ingrandita copre sempre tutto lo schermo, anche tra monitor con scale diverse |

## 2 quinquies. Novità della 1.9.0

| Novità | In breve |
|---|---|
| Claude ovunque sul PC | pannello Claude, ingranaggio, *Collega*: Chrust si comanda dall'app Claude e da Claude Code (terminale, VS Code). Se è chiuso si apre da solo |
| Conferme | una sola domanda per ogni sito nuovo; invii e cancellazioni li confermi sempre in Chrust; annullare o fermare vale da entrambe le parti |
| Scudo anti-truffa | "Torna indietro" esce davvero dai siti falsi |

## 3. Storia delle versioni

| Versione | Contenuto principale |
|---|---|
| Fasi 0–7 | Basi, browser utilizzabile, risparmio RAM, adblock e workspace, dati e password, Google, impostazioni e installer, rifinitura |
| 1.1.0 | Revisione dell'interfaccia, Home, Impostazioni, animazioni |
| 1.2.0 | Menu, accesso Google dal web, personalizzazione, RAM più aggressiva |
| 1.2.1 | Correzioni di sicurezza dopo il controllo completo |
| 1.2.2 | Lettore dello schermo, motivo dei download falliti e "Riprova" |
| 1.2.3 | Contrasto leggibile, Ultra-RAM automatica |
| 1.2.4 | "Salva con nome", popup dell'interfaccia sopra la pagina senza nasconderla |
| 1.3.0 – 1.3.1 | Aggiornamento automatico da GitHub |
| 1.4.0 | Avvio più veloce, finestra spostabile, gruppi colorati, workspace separati, vista divisa libera, menu immagini |
| 1.4.1 | Schede salve negli aggiornamenti, più finestre, download visibili, pulsante "+", casetta |
| 1.5.0 | Solo HTTPS, tracciamento, schede pronte al passaggio del mouse, colore, popup veri, scorciatoie personali |
| 1.6.0 | Le novità della sezione 2 bis e la correzione del blocco nella creazione delle pagine |
| 1.7.0 | Finestre uguali, gruppi salvati, Claude (sezione 2 ter) |
| 1.8.0 | Revisione di sicurezza, popup bloccati, velocità, finestra ingrandita (sezione 2 quater) |
| 1.9.0 | Chrust comandato dall'app Claude e da Claude Code (sezione 2 quinquies) |

## 4. Verifiche sulla 1.8.0

| Controllo | Esito |
|---|---|
| `cargo clippy -D warnings` | pulito |
| `cargo test --workspace` | 383 test passati |
| Selftest fase 7 | 182 su 182 |
| Gruppi di prove | 20 gruppi su 21 completi; nel gruppo `comando` 3 controlli su 10 richiedono tasti veri e una finestra visibile e non sono stati ripetuti |
| Più finestre con Chrust vero (`scripts/prova_finestre.py`) | superata |
| Guasti provocati apposta (`scripts/prova_guasti.py`) | 20 su 20 |
| Aggiornamento e ritorno indietro (`scripts/prova_aggiornamento.py`) | 7 scenari su 7 |
| Revisione di sicurezza di tutto il codice | 124 rilievi, circa 60 problemi distinti, corretti; due riletture delle correzioni |

### Non verificato
- **Claude con un account vero e dal telefono:** le prove usano un finto Claude; serve l'accesso dell'autore.
- **Release firmata su GitHub:** serve la chiave dell'autore.
- **Google Drive vero:** la sincronizzazione è provata su un Drive finto.
- **Siti veri** per registratore, scudo, centro multimediale e siti come app: le prove usano pagine locali.
- **Notifiche delle app, collegamenti nel menu Start vero, chiamate vere, apertura in Obsidian.**
- **Avviso "Connessione non sicura"** a schermo, **lettori dello schermo reali** e **contenuti DRM**.

## 5. Limiti noti

- Estensioni solo da cartella: niente Chrome Web Store né Chrome Sync ufficiale.
- L'exe non è firmato: SmartScreen può avvisare al primo avvio.
- I popup veri non hanno barra di Chrust, blocco pubblicità né scorciatoie.
- Una scheda mostrata in una nuova finestra viene ricaricata.
- Claude legge il testo delle pagine, non immagini, PDF o riquadri di altri siti; ciò che legge va ad Anthropic.
- "Solo HTTPS" non conserva i dati di un modulo inviato a un sito http, e non tocca le porte non standard.
- Il blocco pubblicità è escluso su alcune app Google sensibili.
- Il menu del clic destro di Chrust esiste solo per le immagini.

L'elenco completo è in `KNOWN_LIMITATIONS.md`.

## 6. Misure (rilevate in versioni precedenti)

- RAM con 20 schede: da 1492 a 637 MB (−57%, v1.2.3).
- CPU a riposo: circa 0,05%.
- Eseguibile: 33,7 MB (v1.7.0), 32,9 MB (v1.6.0), 27,7 MB (v1.5.0).

## 7. Come pubblicare una nuova versione

1. Una volta sola: crea la chiave con `chrust-firma` e metti quella pubblica in `crates/app/assets/update_key.pub`.
2. Alza `version` in `crates/app/Cargo.toml`, commit e push su `main`.
3. La Action `Release` prepara una **bozza**: non arriva a nessuno.
4. Compila lo stesso sorgente, firma il file sul tuo PC, caricalo nella bozza e pubblicala. I comandi sono nella guida, sezione 16.

La chiave privata resta solo all'autore: né nel repository né su GitHub.

## 8. Prossimi passi consigliati

1. Firmare e pubblicare la 1.9.0; provare "Collega" con l'app Claude vera e Claude con l'account vero, anche dal telefono.
2. Provare la sincronizzazione con un account Google vero su due PC.
3. Valutare la firma del codice per togliere l'avviso di SmartScreen.
