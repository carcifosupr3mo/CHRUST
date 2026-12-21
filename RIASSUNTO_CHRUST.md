# Chrust — riassunto completo

Aggiornato alla versione **1.5.0** (21 dicembre 2026).

## 1. Che cos'è

Chrust è un browser per Windows scritto in Rust. Le pagine web sono mostrate con WebView2 e l'interfaccia è disegnata con egui.

- **Codice:** https://github.com/carcifosupr3mo/CHRUST (ramo `main`)
- **Ultima release:** v1.5.0, con `Chrust-Setup.exe`, `Chrust.exe` e `Chrust.exe.sha256`
- **Copie locali:** `dist\Chrust.exe` e `backup\v1.5.0`
- **Struttura:** `app`, `ui`, `engine`, `common`, `storage`, `vault`, `importer`, `google_hub`, `cloud_sync`, `adblock_ext`, `resource_mgr`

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
- Importazione di preferiti, cronologia e password (CSV) da Chrome ed Edge.
- Aggiornamento automatico da GitHub con verifica SHA-256.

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

## 4. Verifiche sulla 1.5.0

| Controllo | Esito |
|---|---|
| `cargo clippy -D warnings` | pulito |
| `cargo test --workspace` | 181 test passati |
| Selftest fase 7 | 181/181 |
| Popup di 420×300 (prova a mano) | si apre come finestra |
| Release su GitHub | pubblicata |

### Non verificato
- **Avviso "Connessione non sicura":** il selftest ne ha visto solo l'attivazione interna, poi quel passo è stato tolto perché bloccava il test. Non è mai stato visto a schermo nell'app reale e "Apri comunque" non è stato provato fino in fondo.
- **Sostituzione reale dell'exe durante l'aggiornamento:** coperta solo da un test unitario.
- **Lettori dello schermo reali** (NVDA, Assistente vocale) e **contenuti DRM** (Netflix, Spotify): non provati.

## 5. Limiti noti

- Niente estensioni del Chrome Web Store né Chrome Sync ufficiale.
- L'exe non è firmato: SmartScreen può avvisare al primo avvio.
- I popup veri non hanno barra di Chrust, blocco pubblicità né scorciatoie.
- Una scheda spostata in una nuova finestra viene ricaricata.
- Le schede delle finestre aggiuntive non vengono ripristinate al riavvio.
- Cambiando workspace si perdono i cookie di sessione.
- "Solo HTTPS" non conserva i dati di un modulo inviato a un sito http, e non tocca le porte non standard.
- Il blocco pubblicità è escluso su alcune app Google sensibili.
- Il menu del clic destro di Chrust esiste solo per le immagini.

L'elenco completo è in `KNOWN_LIMITATIONS.md`.

## 6. Misure (rilevate in versioni precedenti)

- RAM con 20 schede: da 1492 a 637 MB (−57%, v1.2.3).
- CPU a riposo: circa 0,05%.
- Eseguibile: 27,7 MB (v1.5.0).

## 7. Come pubblicare una nuova versione

1. Alza `version` in `crates/app/Cargo.toml`.
2. Fai commit e push su `main`.
3. La Action `Release` costruisce e pubblica.
4. Le app installate propongono l'aggiornamento.

## 8. Prossimi passi consigliati

1. Provare l'avviso HTTPS con un sito solo `http://` e premere "Apri comunque".
2. Valutare la firma del codice per togliere l'avviso di SmartScreen.
