# PROGRESS.md

## Fase 0 — Fondamenta
- [x] Toolchain verificata (rustc 1.100.1, MSVC ok, WebView2 159.0.4402.55)
- [x] .cargo/config.toml CRT statico
- [x] CLAUDE.md, DECISIONS.md, KNOWN_LIMITATIONS.md, PROGRESS.md
- [x] Workspace con 10 crate
- [x] common: percorsi, errori, messaggi, logging, panic hook
- [x] Spike eframe + WebView child (resize, DPI)
- [x] fmt/clippy/test + backup fase-0

## Fase 1 — Browser utilizzabile (§3, §5.1, §5.2, §5.4, nuova scheda, sessione, single instance, permessi, download, fullscreen, context menu)
- [x] engine: WebView child (wry) con ambiente condiviso, bounds in pixel fisici aggiornati solo se cambiati, show/hide per scheda
- [x] Eventi WebView -> coda main thread (titolo, URL, caricamento, nuova scheda, IPC max 64 KB, download)
- [x] Scorciatoie con focus nella pagina (AcceleratorKeyPressed) + scorciatoie egui (§5.1.3, tranne bookmark/cronologia/download/Ctrl+Alt+n/Ctrl+B/Ctrl+,: fasi successive)
- [x] Schede: nuova/chiudi/riapri (pila 25)/duplica/pin/mute (stato)/chiudi altre/destra/drag&drop, orizzontali e verticali
- [x] Barra URL: URL o ricerca Google, scorciatoie youtube/drive/gmail/maps, suggerimenti da schede aperte/chiuse (overlay con WebView nascoste)
- [x] Nuova Scheda nativa egui (0 MB) con siti recenti
- [x] Temi Chiaro/Scuro/Sistema (WCAG AA verificato da test), Split View con divisore trascinabile, Command Palette (schede + comandi + ricerca)
- [x] Zoom, find (window.find), stampa, DevTools, view-source, fullscreen F11 e fullscreen video, pagina "scheda arrestata" (ProcessFailed)
- [x] Sessione: ripristino con solo la scheda attiva caricata; single instance con token su loopback; check WebView2 Runtime
- [x] Self-test fase 1 (20 check + 4 screenshot + DPI 100/125/150) verde; unit test model/omnibox/palette/tema/shortcuts
- [ ] Residui di Fase 1 NON fatti: popup con window.opener (NewWindow deferral), prompt permessi egui (per ora prompt nativo WebView2), menu contestuale personalizzato, favicon reali, pagina/barra Download (per ora solo avviso), contatore risultati find, barra preferiti/zoom per sito (richiedono storage, Fase 4), barra titolo DWM scura, tasti mouse 4/5
## Fase 2 — Risorse (§5.5 + Monitor)
- [x] resource_mgr: Clock iniettabile (SystemClock accelerabile / ManualClock), profili Eco/Bilanciato/Workstation con soglie e tetti da tabella, rilevamento HW
- [x] Policy pura: Congela (soft) / Iberna (hard), esclusioni (visibile, pin->solo Congelata, audio, camera/mic, form sporco, download, whitelist meet.google.com), tetto RAM LRU fino al 90%, pressione memoria <10% (13 unit test)
- [x] engine: TrySuspend + MemoryUsageTargetLevel Low/Normal (hide -> suspend -> low; resume -> show -> normal), audio (IsDocumentPlayingAudio), mute, stato pagina (scroll/dirty), tracciamento getUserMedia/getDisplayMedia
- [x] Ibernazione: salva URL/titolo/scroll, distrugge la WebView; riattivazione ricrea e ripristina lo scroll a fine caricamento
- [x] Metriche su worker thread (sysinfo, albero processi Chrust + msedgewebview2) ogni 5 s; notifica "Liberati X MB"; contatore RAM risparmiata
- [x] Monitor Risorse (Maiusc+Esc / palette): stato, RAM stimata, inattività, motivo di protezione, Congela/Iberna/Termina, "Iberna tutte le schede inattive"
- [x] Self-test fase 2 (33 check): 20 schede, soft/hard con orologio accelerato, audio/dirty/visibili protette, risveglio frozen < 100 ms, scroll ripristinato, screenshot monitor
- [ ] Residui Fase 2: EcoQoS e K32EmptyWorkingSet sui renderer (associazione renderer<->scheda non disponibile, vedi KNOWN_LIMITATIONS), miniatura WebP, CPU per scheda, cronologia back/forward della scheda ibernata (si ripristina solo l'URL corrente), KPI RAM -60% da misurare in release (Fase 7)
## Fase 3 — AdBlock & Workspace (§5.6, §5.3, dark mode, theme.toml)
- [x] Blocco pubblicità (liste embedded, cache engine, WebResourceRequested 403, contatore + shield per sito, cosmetico, user.txt)
- [x] Userscript/CSS utente, dark mode siti (Off/Auto/Force), settings.toml, Workspace con profili isolati (Ctrl+Alt+1..9), theme.toml hot-reload + editor
- [x] Selftest fase 3: 51 check verdi; clippy/test verdi; backup fase-3
- [ ] Residui Fase 3: aggiornamento automatico liste ogni 4 giorni (serve client HTTP, Fase 5), abilitazione/disabilitazione singoli userscript da UI, cookie di sessione persi cambiando workspace (vedi KNOWN_LIMITATIONS)
## Restyle — stile desktop nativo (CLAUDE.md §1-§3)
- [x] Rimossi rail Opera, schede a isola, preset/accenti, card statistiche; tema Sistema/Chiaro/Scuro con accento DWM e Segoe UI/Consolas; raggio 3 px; finestra Aspetto; Nuova Scheda essenziale
## Fase 4 — Dati e password (§5.7, §5.8 — nessun onboarding)
- [x] storage (SQLite WAL, FTS5, migrazioni, attore su thread dedicato), importer (Chrome/Edge: preferiti, cronologia, CSV password), vault (Argon2id + AES-256-GCM con header come AAD, DPAPI, Windows Hello, generatore, auto-lock 15 min)
- [x] Pagine native senza WebView: Cronologia (Ctrl+H), Segnalibri (Ctrl+Maiusc+O, Ctrl+D, barra Ctrl+Maiusc+B), Download (Ctrl+J), Password (Ctrl+Maiusc+L); Nuova Scheda con siti piu visitati; zoom per sito
- [x] Autofill su origine esatta (HTTPS o localhost) solo dopo clic su "Compila"; proposta di salvataggio dopo l'invio del modulo; clipboard pulita dopo 30 s
- [x] Selftest fase 4 (74 check) verde
- [ ] Residui Fase 4: permessi per sito persistiti (solo prompt WebView2), blocco archivio al blocco di Windows, import password solo via CSV
## Fase 5 — Google (§5.9, §5.10)
- [x] google_hub (OAuth PKCE, Gmail, Calendar, Drive, Tasks), pannello Ctrl+B, pagina Account Google, sync cifrato
- [x] Selftest fase 5 (88 check cumulativi) verde
- [x] Revisione di sicurezza fase 5 (URL non http(s) rifiutati, id workspace validati, google_client non piu sincronizzato) e backup fase-5
## Fase 6 — Impostazioni & Windows (§5.11, §5.12)
- [x] Pagina Impostazioni, icona, manifest, installazione/aggiornamento/disinstallazione, registrazione browser, titolo scuro
- [x] Selftest fase 6 (93 check cumulativi) verde
- [ ] Jump list e toast (vedi KNOWN_LIMITATIONS)
## Fase 7 — Rifinitura e release
- [x] Audit (nessun todo!/unimplemented!/dbg!, nessun unwrap/expect fuori dai test), CRT statico, exe unico
- [x] Selftest release fasi 1-6 (93 check) verde; installazione e disinstallazione provate
- [x] `dist\\Chrust.exe`, README, GUIDA_AVVIO_E_GOOGLE_CLOUD.md, KPI misurati in KNOWN_LIMITATIONS
## Redesign UI (mockup chiaro/scuro in `assets\ui_reference_*.jpg`)
- [x] Striscia workspace (~30 px), barra unificata (~40 px, URL ~52% centrata, scudo/pillola tracker/split/stella nella barra, avatar, pillola "Assistente"), sidebar 215 px a gruppi con footer RAM + profilo, pannelli incorniciati con header 28 px, pannello destro 260 px (Google Hub, Azioni rapide, Appunti rapidi, pillola Zero Tracker)
- [x] Popover: workspace, profilo, info sito, tracker, userscript, menu principale + "Altri strumenti", disposizione vista divisa, menu contestuali scheda e gruppo
- [x] Selftest: `light_split/dark_split/dark_strip_split/popup_*.png`; fmt/clippy/test verdi, selftest release fasi 1-6 (102 check) verde, `dist\Chrust.exe` aggiornato, backup `backup\ui-mockup`
## v1.1.0 — Revisione UI, Home, Impostazioni, animazioni
- [x] Barra URL: focus Win32 riportato alla finestra eframe (`SetFocus`) dopo i clic fuori dalle WebView, select-all solo al primo focus, pillola cliccabile su tutta la superficie, dropdown live (azione primaria, schede aperte, segnalibri, cronologia, scorciatoie `youtube/gmail/drive/calendar/maps/github`, Google Autocomplete con debounce 150 ms disattivabile)
- [x] Home nativa `chrust://newtab`: sfondo da file (jpg/png/webp/bmp, copia in `%LOCALAPPDATA%\Chrust\wallpapers`) o 6 preset + "Pagina minima", oscuramento 0-80 %, orologio, ricerca centrale con dropdown, griglia siti rapidi (modifica/fissa/rimuovi/aggiungi), drawer "Personalizza Home"
- [x] Impostazioni riscritte (10 categorie, widgets condivisi, scorciatoie rimappabili, AdBlock live senza riavvio, slider RAM live, CRUD workspace, userscript on/off, selettore colori con bordo, preset tema, raggio 0..16)
- [x] Pagine native (cronologia, segnalibri, download, password, account Google) in stile card con badge, pillola di ricerca e dialog file nativo per CSV
- [x] Micro-animazioni (switch, segmented, pannello destro, hover schede/pulsanti, righe, drawer, dropdown) con `animate_*`: nessun repaint continuo (CPU a riposo 0,00 % su 30 s)
- [x] Icona senza i 3 "ponti" bianchi sulla corona (`scripts/make_icon.py`)
- [x] Selftest fase 7 (AdBlock live, motore ricerca, slider RAM, CRUD workspace, userscript, sfondo Home) + `newtab_home/settings_studio/settings_appearance/omnibox_suggestions.png`; fmt/clippy/test verdi; `dist\Chrust.exe` aggiornato; backup `backup\v1.1.0`
## v1.2.0 — Menu, login Google via sessione web, personalizzazione, RAM aggressiva
- [x] Menu: `out.covering` include ogni popup egui aperto (`Popup::is_any_open` + `any_popup_open`); menu scheda/workspace/barra con larghezza fissa, `menu_row` dimensionata su testo+scorciatoia, sottomenu "Sposta nel gruppo" con freccia, "Rinomina scheda...", "Iberna/Risveglia scheda"; popover workspace con nomi troncati (`…`); pillola sync grigia se spenta
- [x] Login Google senza Client ID: sessione web rilevata dai cookie (`CookieManager::GetCookies`, solo presenza di SID/SAPISID), nome/email dal DOM Google, non lette Gmail dal feed atom o dal titolo; card "Account Google collegato" in `chrust://google`, Impostazioni, profilo, sidebar e pannello Ctrl+B (Gmail/Calendar/Drive/Meet/Tasks + Affianca); Client ID/Secret/password archivio in "Opzioni avanzate sviluppatori"
- [x] Personalizzazione: menu tasto destro su pillola/righe workspace (rinomina, icona 8x + colore 8x, fissa in cima, su/giu, iberna, cancella cookie, nuovo, elimina), menu tasto destro barra con 12 interruttori, scritte personalizzate + "Ripristina scritte predefinite", scala UI 85-125 %, titolo scheda personalizzato
- [x] RAM: flag Chromium (`--process-per-site`, `--renderer-process-limit`, disattivate le feature pesanti, cache disco/media limitate), "Modalita' Ultra-Risparmio RAM" (attiva con profilo Eco), `ICoreWebView2_19::SetMemoryUsageTargetLevel` LOW/NORMAL, `EmptyWorkingSet` sui renderer di schede congelate/in background da >30 s
- [x] Selftest fase 7 estesa (142 check, passi 127-149) con screenshot `context_menu_*`, `google_account*.png`, `google_panel_web.png`, `settings_google/perf/bar_labels.png`; fmt/clippy/test/release verdi
## v1.2.1 — Correzioni dall'audit completo
- [x] Barra indirizzi/lucchetto non falsificabili dalla pagina (IPC `loc` limitato all'origine reale)
- [x] SmartScreen e isolamento dei siti sempre attivi; conferma per i download eseguibili; download mai sovrascritti; Annulla/Apri nell'elenco download; download orfani chiusi all'avvio
- [x] Vault con doppia copia durevole e ripristino automatico; conferma eliminazione voce; nessuna ricreazione sopra un archivio esistente
- [x] Salvataggi atomici di sessione/impostazioni/tema; copia del `settings.toml` illeggibile
- [x] Suggerimenti Google opt-in e mai per indirizzi/URL/email
- [x] Firma Authenticode Microsoft verificata sul setup WebView2
- [x] Sync: rifiutati bundle con KDF debole; single-instance con token crittografico e connessioni parallele; compilazione credenziali con controllo `location.origin`
- [x] Selftest import CSV indipendente dalla cartella di lancio; rimosso il campo favicon inutilizzato
- [x] fmt/clippy/test verdi (155 test), backup `backup\pre-audit-fix`
- [x] Security review delle correzioni (2 rilievi minori corretti: estensioni rischiose ampliate, scadenza totale per i client single-instance); selftest release fase 7 verde (149/149, screenshot controllati); `dist\Chrust.exe` e `dist\Chrust-Setup.exe` ricostruiti dallo stesso binario; backup `backup\v1.2.1-audit`
- [x] v1.2.2: screen reader (AccessKit + nomi accessibili), costo filtro richieste misurato nel selftest, motivo reale dei download falliti + "Riprova", autoplay standard di Chrome (opzione per riattivarlo), messaggi `dirty`/`media` verificati, `cargo audit` pulito; security review (2 rilievi minori corretti); fmt/clippy verdi, 157 test, selftest release fase 7 151/151; `dist\` aggiornato; backup `backup\v1.2.2-audit`
- [x] Confronto visivo degli screenshot v1.2.2 a schermo attivo: selftest fase 7 151/151, 37 screenshot non vuoti, controllati a vista
- [x] v1.2.3: contrasto WCAG AA verificato da test su tutti i preset (verde/rosso/ambra di stato, accento chiaro, testo secondario Nord/Sabbia, interruttore spento, titoli delle schede ibernate); Ultra-Risparmio RAM automatico sui PC <= 8 GB; fmt/clippy verdi, 159 test, selftest release fase 7 151/151 (RAM 1492 -> 637 MB, -57%), screenshot chiaro/scuro controllati; `dist\` aggiornato; backup `backup\v1.2.3`
- [x] v1.2.4: download con "Salva con nome" di Windows (opzione, attiva di default; eseguibili: conferma e poi percorso); primo test end-to-end dei download nel selftest (diretto, Salva con nome confermato e annullato, cartella isolata); popup/menu/palette sopra la pagina senza piu' nasconderla (regione Win32 con buchi); fmt/clippy verdi, 162 test, security review PASS, selftest release fase 7 155/155 (RAM 1526 -> 639 MB, -58%); `dist\` aggiornato; backup `backup\v1.2.4`
- [x] v1.3.0: aggiornamento automatico da GitHub Releases (popup "Aggiornamento disponibile", barra di download, verifica SHA-256, sostituzione dell'exe, riavvio con ripristino delle schede; opzione in Impostazioni > Generale > Aggiornamenti); GitHub Action che pubblica la release a ogni cambio di versione; fmt/clippy verdi, 167 test, security review PASS (rinforzi LOW applicati), selftest release fase 7 161/161 con 4 controlli nuovi e screenshot del popup controllati
- [x] v1.3.1: release di prova dell aggiornamento automatico (solo cambio di versione)
- [x] v1.4.0: avvio piu' veloce (niente attesa di un'istanza gia' chiusa: -420 ms; tempi di avvio nel log), finestra spostabile come ogni app (barra del titolo nativa con aggancio ai bordi), gruppi colorati in stile Chrome nella barra in alto, colori del browser presi dalla foto della Home, avvio/Home/ricerca separati per workspace; fmt/clippy verdi, 172 test, selftest release fase 7 166/166, screenshot controllati
- [x] v1.4.0 (seguito): vista divisa con quanti riquadri si vuole (aggiungi, chiudi, sposta, divisori trascinabili, disposizioni), Home che resta dentro i riquadri stretti; 174 test, selftest fase 7 168/168 (screenshot da rifare a schermo sbloccato)
- [x] v1.4.0 (fine): scheda trascinata fuori dalla finestra (o "Sposta in una nuova finestra") apre una nuova finestra Chrust sullo stesso profilo; password e impostazioni sicure con piu' finestre; 176 test, selftest fase 7 170/170, screenshot della finestra staccata controllato
- [x] v1.4.0: clic destro su una foto -> Apri in nuova scheda, Salva immagine con nome, Copia immagine, Copia indirizzo, Cerca sul web; 178 test, selftest fase 7 175/175 (immagine davvero negli appunti), screenshot del menu controllato
- [x] v1.4.1: schede, gruppi (anche compressi) e vista divisa restano uguali dopo un aggiornamento; piu' finestre (nuovo avvio, Ctrl+N, menu); pulsante e popup Download con barra di avanzamento; + accanto ai quattro quadrati; casetta = pagina di avvio o Google
- [x] v1.5.0: Solo HTTPS con avviso, protezione dal tracciamento Base/Bilanciata/Rigorosa, schede ibernate pronte al passaggio del mouse, colore principale a scelta
- [x] v1.5.0: scorciatoie della barra indirizzi solo a parole intere (youtube, github, calendar): "yt dlp" e' una ricerca normale
- [x] v1.5.0: popup veri per accessi di lavoro/SSO; scorciatoie personali della barra indirizzi nelle impostazioni; selftest 181/181 (l'avviso Solo HTTPS non e' nel selftest e non e' stato verificato a schermo)

## Funzioni 2026 (versione 1.6.0)
- [x] 1. Aggiornamenti indistruttibili: firma Ed25519, sorvegliante, ripristino di programma e dati, copia prima delle migrazioni; strumento `chrust-firma`; revisione di sicurezza (3 rilievi alti, 2 medi: corretti); 7 scenari reali in installazione temporanea (`scripts/prova_aggiornamento.py`)
- [x] 20 (prima parte). Modalita' sicura automatica, crash di un riquadro senza perdere la scheda, "Attendi/Termina" per le pagine bloccate; selftest gruppo `crash`
- [x] 2. Ibernazione invisibile: immagine subito (21-41 ms), scorrimento, riquadri interni, campi non sensibili, indietro/avanti anche dopo il riavvio; schede riaperte con gruppo, posizione e cronologia; selftest gruppo `ibernazione` (23 controlli)
- [x] 3. Identita' per scheda: profili con nome e colore, "Riapri come..." e "Affianca come...", identita' temporanee, accessi di sessione conservati al cambio di workspace; selftest gruppo `identita` (19 controlli)
- [x] 4. Macchina del tempo: linea del tempo con dettaglio e immagini, ripristino di tutto, di un workspace, di una finestra o di una scheda, annullabile; avviso con "Riaprile tutte" dopo molte chiusure; selftest gruppo `tempo` (14 controlli: 20 schede e una finestra recuperate dal database)
- [x] 5. Memoria personale del web: indice locale con estratto e data, esclusioni, limiti, cancellazione con la cronologia; selftest gruppo `memoria` (10 controlli) e test con 10.000 pagine
- [x] 6. Centro di comando unico: ricerca su schede di tutti i workspace, segnalibri, cronologia, memoria, download, impostazioni e azioni; frasi concatenate con anteprima e "Annulla"; scorciatoie unificate; selftest gruppo `comando` (16 controlli con tasti veri dentro la pagina)
- [x] 7. Regole automatiche: 5 eventi, condizioni, 10 azioni, editor, prova senza agire, modalita' di prova, registro del perche', protezione dai cicli; selftest gruppo `regole` (13 controlli)
- [x] 8. Motore risorse predittivo: impara le sequenze, prepara la prossima scheda a parita' di RAM, spiega ogni decisione e il confronto nel Monitor risorse; selftest gruppo `predittivo` (attese 287 -> 0 ms, RAM invariata)
- [-] 9. Assistente locale: fatto e poi tolto su richiesta (2026-12-22); il codice resta nella storia, commit 8688047
- [-] 10. Sincronizzazione senza Google: cartella e WebDAV tolti su richiesta (2026-12-22; storia: commit dce1b04). Restano su Google Drive le correzioni, l'unione voce per voce, le versioni precedenti e la pagina `chrust://sync`; selftest gruppo `sincronia` su un Drive finto
- [x] 11. Estensioni vere: aggiunta da cartella, permessi spiegati, attivazione per identita', elenco di compatibilita'; provate Dark Reader 4.9.137, uBlock Origin Lite 2026.1218.1630 e Vimium 2.4.2, attive anche dopo il riavvio (`scripts/prova_estensioni.py`); selftest gruppo `estensioni`
- [x] 12. Siti come app: collegamento nel menu Start con icona del sito, finestra senza barre, identita' dedicata, notifiche a nome dell'app, link esterni alla finestra principale, rimozione con o senza dati; selftest gruppo `app` (27 controlli: due app dello stesso sito con account diversi aperte dai loro collegamenti)
- [x] 13. Archivio offline e lettura: copia MHTML con data e indirizzo, modalita' lettura (F9) con carattere, misura, larghezza ed evidenziazioni, confronto tra due versioni, ricerca da Ctrl+K; selftest gruppo `archivio` (31 controlli, con il server che non risponde piu')
- [x] 14. Progetti: schede, note Markdown salvate mentre si scrive, segnalibri, download e pagine archiviate; apertura e chiusura con un clic o da Ctrl+K, esportazione per Obsidian; selftest gruppo `progetti` (24 controlli) e riavvio vero con `scripts/prova_progetti.py` (8 + 17 controlli)
- [x] 15. Registratore di azioni: registrazione con gesti veri, passaggi modificabili, variabili e ripetizioni, siti approvati uno per uno, conferme e arresto sempre visibile; selftest gruppo `azioni` (27 controlli: procedura di 10 passaggi riuscita 20 volte su 20)
- [x] 16. Scudo anti-truffa: controlli solo locali, pagina coperta con motivo e confronto, siti approvati, interruttore nelle impostazioni; selftest gruppo `scudo` (16 controlli) e set di prova con 60 imitazioni e oltre 8000 siti veri
- [x] 17. Siti usa e getta: ricorda sempre, fino alla chiusura della scheda o per 1, 7, 30, 90 giorni; pannello `chrust://sites` con tracker bloccati, cookie, dati e permessi revocabili; selftest gruppo `siti` (30 controlli)
- [x] 19. Centro multimediale: elenco di tutte le schede che suonano, pausa, volume, silenzia, mini-player sempre in primo piano, salto alla scheda, audio abbassato durante le chiamate; selftest gruppo `media` (15 controlli: 3 schede insieme, mini-player ancora visibile cambiando workspace)
- [x] 20 (completata). Autodiagnosi e riparazione: controllo di database, impostazioni, archivio, filtri, WebView2, disco; copie buone automatiche, riparazione con originale da parte, rapporto da leggere e condividere; `scripts/prova_guasti.py`: 20 guasti su 14 file, avvio riuscito e spiegato 20 volte su 20
- [-] 18. Ponte con il telefono: tolto dal piano su richiesta (2026-12-22), mai scritto

## Dopo la 1.6.0 — finestre condivise, gruppi salvati, Claude
- [x] Stesse schede, gruppi e workspace in ogni finestra; nessuna scheda persa all'avvio, chiudendo una finestra o salvando insieme
- [x] Gruppi con nome salvati con i loro siti e riapribili
- [x] Pannello di Claude al posto dell'assistente, ponte MCP, permessi per sito e conferme
- [x] Prove: gruppi `finestre` e `claude` del selftest, `scripts/prova_finestre.py`
- [ ] Da provare con un account Claude connesso: conversazione vera e comando dal telefono

## Revisione di sicurezza completa (2026-12-23)
- [x] Audit di tutto il codice con verifica indipendente di ogni rilievo, correzioni e prove nuove
- [x] Revisione finale delle correzioni (6 rilievi, corretti)
- [ ] Da pubblicare: serve una versione nuova, firmata dall'autore

## Chrust comandato da ogni Claude sul PC (2026-12-25)
- [x] Pulsante "Collega" per app Claude e Claude Code (terminale, VS Code, scheda Code); Chrust si apre da solo; domanda subito sui siti nuovi; annullare o fermare da Claude ferma Chrust
- [x] Revisione di sicurezza (4 rilievi, corretti); selftest gruppo `app_claude`
- [x] Versione 1.9.0 preparata; la firma e la pubblicazione le fa l'autore
- [ ] Da provare dopo l'installazione: chat dell'app Claude con Chrust chiuso

## Schermata di privacy (2026-12-25)
- [x] Ctrl+Maiusc+Spazio+P copre tutto a schermo intero con l'occhio sospettoso; la stessa combinazione la toglie; selftest gruppo `privacy`
- [ ] Da provare a mano: la combinazione premuta con il cursore dentro una pagina (sul desktop nascosto la tastiera non si simula)

## Password da RustPass (2026-12-26)
- [x] Causa: l'estensione RustPass non ha una finestrella e aspetta `action.onClicked`, che WebView2 non manda mai; il clic non faceva nulla. RustPass inoltre non sapeva rispondere con le voci
- [x] Riquadro sotto il pulsante delle estensioni, con voci del sito, ricerca, stati chiuso/bloccato/da autorizzare; compilazione nel mondo isolato (`app/fill.js`), usata anche dall'archivio di Chrust
- [x] Selftest gruppo `rustpass` con un RustPass finto; `scripts/prova_rustpass.py` lo ripete con il canale vero di RustPass e un vault finto
- [x] Revisione di sicurezza (2 rilievi medi corretti: risposta in ritardo su un altro sito, sottodomini)
- [x] Compilazione automatica (`app/autofill.rs`, `app/auto.js`, 2026-12-27): modulo semplice, due passaggi, piu' voci con l'ultima scelta, avviso accanto al campo, interruttore `rustpass_autofill`. Selftest gruppo `rustpass_auto`
- [x] Revisione di sicurezza della compilazione automatica (schede usate da Claude, presenza misurata su tutto il PC, moduli verso altri siti, campi coperti: corretti)
- [x] Installazione e aggiornamento facoltativi di RustPass da Chrust (`rustpass_setup.rs`, `app/passwords.rs`), con firma legata a nome e versione. Selftest gruppo `password`
- [x] "Vuoi importare le tue password?" nel benvenuto e nelle Impostazioni, sei fonti, anteprima, eliminazione del CSV solo su richiesta
- [x] Eseguibili senza dati personali: `scripts/prepara_release.py` e `chrust-firma controlla`
- [ ] Da provare a mano: installazione di RustPass dalla release pubblicata
- [x] Compilazione automatica su siti veri: confermata dall'autore
- [ ] Da provare a mano: consenso e sblocco nella finestra vera di RustPass, ritorno del fuoco a Chrust, siti veri
- [x] Chiave di RustPass nella barra; editor delle scorciatoie rifatto (Ctrl non chiude piu' la scelta, conflitti confermati, Togli, ripristino singolo); selftest `tasti`
- [x] Versione 1.10.1 preparata; la firma la fa l'autore
