# SPEC.md — "Chrust": Browser Windows in Puro Rust + Ecosistema Google

> Documento master. È l'unica fonte di verità del progetto. Leggilo per intero prima di iniziare e rileggilo dopo ogni *auto-compact* del contesto.
> File di supporto che **devi creare tu nella Fase 0**: `CLAUDE.md` (riassunto delle regole operative di §0, §2.4, §3, §7 e comandi di verifica), `PROGRESS.md` (checklist granulare di ogni requisito di §5 e di ogni fase di §9), `DECISIONS.md` (registro decisioni), `KNOWN_LIMITATIONS.md` (limiti reali documentati).

---

## 0. DIREZIONE DI PROGETTO, STILE E METODO

Sei uno sviluppatore di sistemi esperto in Rust, Win32, COM e Microsoft Edge WebView2. Rispondi in italiano; identificatori in inglese sobrio e concreto.

**Obiettivo:** `Chrust` deve sembrare e comportarsi come un progetto open source serio scritto da ingegneri con gusto e competenza (stile **Firefox, Vivaldi, Qutebrowser, Chrome classico**), mai come una demo generata da IA.

1. **Metodo incrementale e trasparente:**
   - Prima di cambiare una parte esistente, indica concretamente cosa nel codice/UI attuale sembra "IA" e cosa proponi al posto suo.
   - Fai modifiche piccole e mirate, senza riscrivere da zero ciò che già funziona.
   - Se c'è un vero dubbio su una scelta di design o UX, **chiedi all'utente** invece di inventare. Per i soli dettagli tecnici di basso livello Win32/COM usa pure i fallback di §10 annotandoli in `DECISIONS.md` / `KNOWN_LIMITATIONS.md`.
2. **Codice Rust sobrio e idiomatico:**
   - Niente commenti ovvi, niente emoji, niente docblock gonfiati.
   - Nomi concreti di dominio (evita `Manager`, `Handler`, `Service`, `Helper`).
   - Niente astrazioni premature o trait inutili: se una funzione basta, usa una funzione.
   - Vietati `todo!()`, `unimplemented!()`, placeholder, `unwrap()` sparsi o `println!` di debug.
   - Documentazione e `README.md` tecnici, asciutti, senza emoji né frasi enfatiche.
3. **Non indovinare le API dei crate:** leggi il sorgente in `%USERPROFILE%\.cargo\registry\src\` o la documentazione ufficiale.
4. **Tutto resta in locale. Niente Git, niente GitHub:** non eseguire `git init` né altri comandi git, non caricare file online. Usa `backup\fase-N\` per i punti di ripristino locali.
5. **Verifica continua:** `cargo fmt --all` + `cargo clippy --workspace --all-targets -- -D warnings` + `cargo test --workspace` + self-test `--selftest` quando modifichi il comportamento runtime.

---

## 1. PRODOTTO

- **Nome:** `Chrust` (costante `APP_NAME` in un unico punto, facilmente rinominabile). Eseguibile: `Chrust.exe`.
- **Piattaforma:** solo Windows 10 (21H2+) / Windows 11, x86_64, uso personale su più PC dell'utente.
- **Hardware minimo garantito:** Intel Core i3 7ª gen (2 core / 4 thread, Intel HD Graphics 620), 16 GB RAM. **Hardware massimo:** workstation 64 GB RAM. Il browser si auto-adatta.
- **Motore web:** Microsoft Edge WebView2 Runtime (Evergreen, già installato su Windows). Compatibilità siti identica a Chrome/Edge (Gmail, Docs, Sheets, Meet, YouTube, Drive...).
- **Interfaccia:** 100% Rust nativo con `eframe`/`egui` (nessun HTML/CSS per la UI del browser).

### 1.1 Obiettivi misurabili (KPI verificati dal self-test, §8.3)

| KPI | Target |
|---|---|
| Avvio a finestra utilizzabile (cold start, release) | < 1,5 s su i3 7ª gen |
| RAM processo shell `Chrust.exe` (senza contare i processi WebView2) | < 80 MB |
| CPU della shell UI a riposo (nessuna interazione, 10 s) | < 0,5 % |
| RAM di una scheda in stato *Ibernata* | 0 MB (WebView distrutta) |
| RAM totale con 20 schede aperte, 2 attive, 18 inattive oltre la soglia Hard Unload | ≥ 60 % in meno rispetto a tenerle tutte attive |
| Dimensione `Chrust.exe` release | < 40 MB |
| Crash della shell durante self-test completo | 0 |

---

## 2. STACK E ARCHITETTURA

### 2.1 Cargo Workspace

```
Chrust/ (root = C:\Projects\rust-google-browser)
├─ Cargo.toml              # [workspace], [workspace.dependencies], [profile.*]
├─ crates/
│  ├─ app/                 # bin "Chrust": main, avvio, single-instance, CLI, self-test runner
│  ├─ ui/                  # shell egui: schede, barra URL, sidebar, palette, impostazioni, monitor
│  ├─ engine/              # gestione WebView2: tab, profili, eventi, bounds, sospensione
│  ├─ resource_mgr/        # profilo HW, policy ibernazione, EcoQoS, tetto RAM, metriche
│  ├─ adblock_ext/         # adblock (Brave), userscript, custom CSS, dark mode forzata
│  ├─ storage/             # SQLite: cronologia, segnalibri, sessioni, impostazioni, download
│  ├─ vault/               # password manager: Argon2id + AES-256-GCM, Windows Hello, DPAPI
│  ├─ importer/            # import da Chrome (bookmarks, history, CSV password)
│  ├─ google_hub/          # OAuth PKCE, Gmail/Calendar/Drive/Tasks, sync appDataFolder
│  └─ common/              # tipi condivisi, errori, messaggi tra thread, percorsi, config
├─ assets/                 # icona .ico, font, liste filtri di default, theme di default
├─ scripts/                # measure.ps1 (solo per lo sviluppo)
├─ dist/                   # Chrust.exe finale (unico file da distribuire)
├─ tests/fixtures/         # pagine HTML locali per i test E2E
├─ SPEC.md  CLAUDE.md  PROGRESS.md  DECISIONS.md  KNOWN_LIMITATIONS.md
└─ README.md  GUIDA_AVVIO_E_GOOGLE_CLOUD.md
```

### 2.2 Crate consigliati (usa `cargo add` per prendere le ultime versioni compatibili; verifica con `cargo tree -d`)

| Area | Crate |
|---|---|
| UI | `eframe` (backend `wgpu` con fallback DX12→DX11, oppure `glow` se wgpu dà problemi con Intel HD 620 — decidi con il self-test e registra in DECISIONS.md), `egui`, `egui_extras` (immagini) |
| WebView | `wry` (child webview), `webview2-com` (accesso COM avanzato), `windows` (Win32/WinRT) |
| Async/thread | `tokio` (rt-multi-thread, solo worker), `crossbeam-channel` |
| Rete | `reqwest` (features `rustls-tls`, `json`, senza OpenSSL) |
| Dati | `rusqlite` (feature `bundled`), `serde`, `serde_json`, `toml`, `uuid`, `time` o `chrono` |
| Crypto | `argon2`, `aes-gcm`, `rand`, `zeroize`, `sha2`, `base64` |
| Adblock | `adblock` (crate di Brave) |
| Sistema | `sysinfo`, `directories`, `notify` (hot-reload theme.toml), `single-instance` o mutex Win32 nominato |
| Log/errori | `tracing`, `tracing-subscriber`, `tracing-appender`, `thiserror`, `anyhow` |
| Fuzzy | `nucleo-matcher` o `fuzzy-matcher` |
| Test | `wiremock` (mock API Google), `tempfile`, `assert_matches` |

Vincolo **"UN SOLO FILE"**: il prodotto finale è **un unico `Chrust.exe` portabile** che si copia su qualsiasi PC Windows 10/11 dell'utente e funziona da solo, senza installare nient'altro.
- Nessuna dipendenza da OpenSSL e nessuna DLL esterna oltre a quelle di sistema Windows e al WebView2 Runtime (già presente su Windows 10/11).
- Loader WebView2 linkato staticamente (nessun `WebView2Loader.dll`).
- **CRT statico** (`.cargo/config.toml` → `[target.x86_64-pc-windows-msvc] rustflags = ["-C", "target-feature=+crt-static"]`): nessun Visual C++ Redistributable richiesto sui PC di destinazione.
- Tutte le risorse incorporate nell'exe con `include_bytes!`/`include_str!`: icona, font, temi predefiniti, liste filtri adblock iniziali, script JS iniettati, pagine fixture escluse (solo test). Al primo avvio vengono estratte in `%LOCALAPPDATA%\Chrust\` solo se serve.
- Verifica nella Fase 7 con `dumpbin /dependents` (dagli MSVC Build Tools) che l'exe dipenda solo da DLL di sistema Windows.

### 2.3 Percorsi dati

- Dati utente: `%LOCALAPPDATA%\Chrust\` → `profiles\<workspace>\` (dati WebView2), `Chrust.db` (SQLite), `vault.bin`, `theme.toml`, `settings.toml`, `userscripts\`, `usercss\`, `filters\`, `logs\` (rotazione giornaliera, max 7 file), `thumbnails\`.
- Mai scrivere nella cartella dell'eseguibile (deve funzionare anche da `Program Files`).

### 2.4 Modello di threading (OBBLIGATORIO)

- **Main thread (STA, COM inizializzato apartment-threaded):** event loop `eframe`, tutti gli oggetti `wry::WebView` / `ICoreWebView2*`. Questi oggetti **non sono `Send`** e non devono mai lasciare il main thread.
- **Worker:** runtime `tokio` multi-thread dedicato (2 worker thread massimo su macchine ≤ 4 thread logici) per rete, SQLite, crittografia, parsing liste filtri, metriche `sysinfo`.
- Comunicazione: canali `crossbeam-channel` (worker → UI: enum `UiEvent`; UI → worker: enum `Command`). Ogni messaggio verso la UI chiama `egui::Context::request_repaint()`.
- Gli eventi WebView2 (callback COM) scrivono in una coda del main thread e chiamano `request_repaint()`; nessun lavoro pesante dentro le callback.
- **Vietato** `request_repaint()` incondizionato a ogni frame. Animazioni solo con `request_repaint_after` limitato e solo mentre l'animazione è in corso.

---

## 3. GUARDRAIL TECNICI WIN32 / WEBVIEW2 (leggere tutti prima della Fase 1)

1. **Child WebView nella finestra eframe:** crea le WebView con `WebViewBuilder::build_as_child(...)` usando l'handle della finestra eframe (`eframe::Frame` / `CreationContext` implementano `HasWindowHandle`). Allinea la major di `raw-window-handle` tra `winit`/`eframe` e `wry` (controlla `cargo tree -i raw-window-handle`). Se non allineabili, ottieni l'`HWND` grezzo e passa per `webview2-com` direttamente.
2. **DPI / scaling:** egui lavora in *points*, WebView2 in pixel fisici. Converti sempre i rettangoli moltiplicando per `ctx.pixels_per_point()` e arrotondando. Gestisci il cambio di monitor/DPI (`WM_DPICHANGED` / evento egui) riposizionando tutte le WebView visibili. Testa al 100 %, 125 %, 150 %.
3. **Posizionamento:** ad ogni frame in cui il rettangolo del contenuto cambia (resize, toggle sidebar, cambio layout schede, splitter), aggiorna i bounds solo se diversi dal frame precedente (evita chiamate COM inutili).
4. **Airspace / Z-order:** le WebView child coprono sempre il canvas egui. Per overlay sopra il contenuto (Command Palette, suggerimenti barra URL, menu, popup autofill, dialoghi permessi, impostazioni) usa **viewport egui secondarie** (`show_viewport_immediate`, senza decorazioni, `always_on_top`, posizionate in coordinate schermo sopra la finestra principale). Fallback ammesso solo per pannelli modali a schermo pieno (Impostazioni, Gestore Password): nascondi la WebView e mostra al suo posto l'ultimo screenshot cachato (`CapturePreview`). Zero glitch visivi: verifica con screenshot nel self-test.
5. **Scorciatoie da tastiera quando il focus è nella pagina:** i tasti premuti dentro una WebView NON arrivano a egui. Registra `AcceleratorKeyPressed` sul `ICoreWebView2Controller` di ogni scheda, intercetta le scorciatoie del browser (§5.1.3), marca l'evento come gestito e inoltralo alla UI via coda. Le altre combinazioni restano alla pagina.
6. **Focus:** clic sulla UI egui → la WebView perde il focus (`MoveFocus` solo quando si torna nella pagina); dopo navigazione dalla barra URL, porta il focus alla pagina; `Ctrl+L`/`F6` riporta il focus alla barra URL.
7. **Nuove finestre / popup:** gestisci `NewWindowRequested`:
   - link `target=_blank`, `Ctrl+clic`, clic centrale → nuova scheda (in background per Ctrl/centrale);
   - popup con `window.opener` necessario (es. "Accedi con Google" su siti terzi, pagamenti) → crea una WebView nello **stesso environment/profilo** e assegnala come `NewWindow` (deferral), mostrata in una finestra popup separata ridimensionata alle dimensioni richieste.
8. **Login Google:** non modificare lo user-agent di default di WebView2 (Google lo accetta come Edge), così il login nelle schede normali funziona. Per l'OAuth delle API (§5.9) apri l'URL di consenso in una scheda normale di Chrust con redirect loopback `127.0.0.1`; se Google risponde `disallowed_useragent`, passa automaticamente al browser predefinito di sistema (`ShellExecuteW`) con lo stesso redirect loopback. Implementa entrambe le vie con selezione automatica e registra il comportamento osservato in DECISIONS.md.
9. **Sospensione:** `ICoreWebView2_3::TrySuspend` funziona **solo se la WebView è nascosta** (`IsVisible = false` sul controller). Sequenza corretta: nascondi → `TrySuspend` → attendi callback → applica `MemoryUsageTargetLevel = LOW` (`ICoreWebView2_19`) se disponibile. Riattivazione: `Resume` → `IsVisible = true` → `MemoryUsageTargetLevel = NORMAL`.
10. **Processi WebView2:** usa **un solo `CoreWebView2Environment`** per tutta l'app (un solo browser process condiviso). I Workspace/account multipli usano **profili** dello stesso environment (`ICoreWebView2ControllerOptions::ProfileName` via `webview2-com`), non cartelle dati separate (che duplicherebbero il browser process). Fallback: cartelle dati separate con `WebContext`, documentato.
11. **PID e EcoQoS:** ottieni i processi tramite `ICoreWebView2Environment8::GetProcessInfos` / evento `ProcessInfosChanged` e, dove disponibile, `GetProcessExtendedInfos` per associare i renderer alle schede. Applica EcoQoS (`SetProcessInformation` + `PROCESS_POWER_THROTTLING_EXECUTION_SPEED`) e priorità ridotta **solo ai renderer di schede sospese**, mai al browser process o al GPU process. Rimuovi EcoQoS quando la scheda torna attiva. Se l'associazione renderer↔scheda non è affidabile, applica EcoQoS solo a renderer che non ospitano schede visibili.
12. **Robustezza:** gestisci `ProcessFailed` (renderer crash → pagina "Questa scheda si è arrestata" con pulsante Ricarica; browser process crash → ricrea environment e ripristina tutte le schede dalla sessione). Nessun `unwrap()` su risultati COM/IO nel codice di produzione.
13. **WebView2 Runtime assente:** all'avvio verifica la versione (`GetAvailableCoreWebView2BrowserVersionString`); se assente, mostra un dialogo nativo con link al download ufficiale e termina pulitamente.
14. **Fullscreen video:** `ContainsFullScreenElementChanged` → finestra a schermo intero, UI nascosta, `Esc` esce.
15. **Permessi:** `PermissionRequested` (camera, microfono, notifiche, posizione, appunti, download multipli) → prompt egui ancorato sotto la barra URL (viewport overlay) con "Consenti / Blocca / Ricorda per questo sito"; decisioni salvate in SQLite per profilo. Meet deve funzionare con camera e microfono.
16. **Menu contestuale:** usa `ContextMenuRequested` per aggiungere voci personalizzate (Apri in nuova scheda, Apri in Split View, Cerca su Google "testo", Salva password...) mantenendo quelle native utili (Copia, Incolla, Ispeziona).

---

## 4. AVVIO DIRETTO (NESSUN ONBOARDING)

- Il browser si apre subito pronto all'uso con i colori e il font nativi di Windows: **nessuna schermata di benvenuto, nessun wizard di onboarding, nessuna dashboard promozionale**.
- L'importazione da Chrome, il vault password e il collegamento all'account Google si configurano normalmente dalle rispettive sezioni sobrie di Impostazioni quando l'utente lo desidera. Nessun errore o banner invadente se Google non è collegato.

---

## 5. SPECIFICHE FUNZIONALI (con criteri di accettazione)

### 5.1 Shell, schede e navigazione

**5.1.1 Funzioni**
- Schede: nuova, chiudi, riapri chiusa (pila di 25), duplica, fissa (pin), silenzia audio (icona altoparlante cliccabile), sposta con drag & drop, chiudi altre / a destra, ricarica, ricarica forzata, indicatore caricamento, favicon, titolo, tooltip URL.
- Navigazione: indietro/avanti (anche tasti mouse 4/5), ricarica/stop, home, zoom per sito (salvato), ricerca nella pagina (barra egui con contatore risultati, tramite `window.find`/script dedicato), stampa (`Ctrl+P` nativo), salva pagina, visualizza sorgente, DevTools (`F12`).
- Barra URL: URL o ricerca Google (`https://www.google.com/search?q=`), completamento da cronologia/segnalibri/schede aperte con suggerimenti in overlay, icona lucchetto/stato HTTPS, scorciatoie di ricerca (`youtube `, `drive `, `gmail `, `maps `), incolla e vai.
- Download: gestore nativo (barra in basso + pagina download), avanzamento, pausa/riprendi/annulla, apri file, mostra nella cartella; cartella predefinita = Download di Windows.
- Pagina Nuova Scheda nativa egui (senza WebView = 0 MB): essenziale e sobria (pagina vuota pulita o elenco compatto siti recenti/segnalibri opzionale, senza contatori "marketing", senza card giganti o slogan).
- Ripristino sessione all'avvio (tutte le schede tornano in stato *Ibernata*, solo l'ultima attiva viene caricata → avvio leggerissimo).
- Single instance: un secondo avvio di `Chrust.exe <url>` apre l'URL in una nuova scheda dell'istanza esistente.

**5.1.2 Accettazione:** navigazione su almeno 3 pagine fixture locali + `https://www.google.com` (se rete disponibile); back/forward; 10 schede aperte/chiuse senza leak (handle WebView rilasciati, verificato col conteggio istanze); nuova scheda da `target=_blank`.

**5.1.3 Scorciatoie (funzionano sia con focus UI sia con focus pagina)**

| Tasto | Azione |
|---|---|
| `Ctrl+T` / `Ctrl+W` / `Ctrl+Shift+T` | nuova / chiudi / riapri scheda |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` / `Ctrl+1..9` | scheda successiva / precedente / n-esima (9 = ultima) |
| `Ctrl+L` / `F6` / `Alt+D` | focus barra URL |
| `Ctrl+K` | Command Palette |
| `Ctrl+F` | trova nella pagina |
| `Ctrl+R` / `F5` / `Ctrl+F5` | ricarica / ricarica forzata |
| `Alt+←` / `Alt+→` | indietro / avanti |
| `Ctrl+D` | aggiungi segnalibro |
| `Ctrl+H` / `Ctrl+J` | cronologia / download |
| `Ctrl+Shift+B` | mostra/nascondi barra preferiti |
| `Ctrl+B` | mostra/nascondi Google Sidebar |
| `Ctrl+Shift+S` | attiva/disattiva Split View |
| `Ctrl+Shift+V` | alterna schede orizzontali/verticali |
| `Ctrl+Alt+1..9` | passa al Workspace n |
| `Ctrl+ +` / `Ctrl+ -` / `Ctrl+0` | zoom |
| `F11` / `F12` | schermo intero / DevTools |
| `Ctrl+,` | impostazioni |

Tutte rimappabili in `settings.toml` e nella pagina Impostazioni → Scorciatoie.

### 5.2 Interfaccia, layout e temi (Design System Completo in `ui_spec\`)

- **Riferimento visivo obbligatorio al pixel:** la cartella `ui_spec\` contiene le panoramiche complete (`00_panoramica_chiaro.jpg`, `00_panoramica_scuro.jpg`) e **60 PNG di dettaglio** divisi in 6 aree (`01_Barra_superiore`, `02_Barra_strumenti`, `03_Barra_laterale`, `04_Vista_divisa`, `05_Pannello_Assistente`, `06_Menu_principali_e_contestuali`). Ogni barra, scheda, gruppo, popup (tracker bloccati, risparmio memoria, profilo, segnalibro, autofill password, download, permessi, suggerimenti URL) e menu principale/contestuale deve replicare fedelmente quei PNG sia in Tema Chiaro sia in Tema Scuro (declinato con la palette di `00_panoramica_scuro.jpg`), senza incorporare `ui_spec\` nel binario finale.

### 5.3 Workspaces e multi-account Google

- Workspace = gruppo di schede + profilo WebView2 (cookie, login, storage isolati). Default: `Personale`. L'utente crea/rinomina/elimina/colora/assegna icona ai Workspace.
- Due Workspace con account Google diversi restano **entrambi loggati** contemporaneamente.
- Commutazione rapida (`Ctrl+Alt+n`, selettore in barra schede o in alto alla sidebar verticale). Le schede dei Workspace non attivi sono candidate prioritarie all'ibernazione.
- Ogni Workspace può essere collegato a un account Google della Sidebar (§5.9): la Sidebar mostra i dati dell'account del Workspace corrente.
- **Accettazione:** test E2E che imposta un cookie in Workspace A e verifica che non sia visibile in Workspace B.

### 5.4 Command Palette (`Ctrl+K`)

- Overlay (viewport egui) centrato in alto, input con ricerca fuzzy incrementale < 16 ms su 10.000 elementi.
- Fonti: schede aperte/ibernate (tutti i Workspace), segnalibri, cronologia, file Google Drive (ricerca remota asincrona con debounce 250 ms, risultati aggiunti quando arrivano), comandi del browser (tutte le azioni del §5.1.3 + "Cambia tema", "Importa da Chrome", "Iberna tutte le schede inattive", "Apri impostazioni"...), ricerca Google del testo digitato.
- Navigazione con frecce, `Invio` apre, `Ctrl+Invio` apre in nuova scheda, `Shift+Invio` apre in Split View, `Esc` chiude.

### 5.5 Risparmio RAM e CPU (cuore del progetto)

**5.5.1 Profilo hardware automatico (rilevato all'avvio, sovrascrivibile)**

| Profilo | Condizione | Soft Suspend | Hard Unload | Tetto RAM default |
|---|---|---|---|---|
| `Eco` | ≤ 4 thread logici **oppure** ≤ 16 GB RAM | 3 min | 10 min | 2 GB |
| `Bilanciato` | casi intermedi | 5 min | 20 min | 4 GB |
| `Workstation` | ≥ 32 GB RAM **e** ≥ 8 thread | 10 min | 45 min | 8 GB |

Su `Eco` anche: preload disattivato, smooth scrolling di egui ridotto, thumbnail a qualità minore, worker tokio = 2.

**5.5.2 Stati scheda:** `Attiva` → `Congelata` (Soft) → `Ibernata` (Hard). Visualizzati in UI (icona/opacità diversa sulla scheda).

- **Congelata:** sequenza §3.9 + EcoQoS sul renderer (§3.11) + `K32EmptyWorkingSet` sul renderer. Risveglio < 100 ms senza ricaricare.
- **Ibernata:** prima di distruggere, salva URL, titolo, favicon, `scrollX/scrollY`, cronologia di navigazione della scheda (lista URL indietro/avanti, ripristinata almeno come URL corrente + lista interna per i pulsanti) e una miniatura WebP ≤ 30 KB (`CapturePreview`). Poi **distruggi** la WebView (drop + `Close` sul controller). Al clic: ricrea, naviga all'URL, ripristina scroll a `DOMContentLoaded`.
- **Mai sospendere/ibernare:** schede visibili (anche in Split View), fissate (pin: al massimo *Congelata*, mai *Ibernata*, opzione configurabile), con audio in riproduzione (`IsDocumentPlayingAudio`), con camera/microfono/condivisione schermo attivi (Meet), domini in whitelist (default: `meet.google.com`, configurabile), pagine con form modificati non inviati (script iniettato che notifica `dirty` via `postMessage` / `WebMessageReceived`), download in corso avviati da quella scheda.
- **Tetto massimo RAM:** il resource manager misura ogni 5 s (solo worker thread, `sysinfo` limitato ai PID del proprio albero di processi) la RAM totale di `Chrust.exe` + processi `msedgewebview2.exe` figli. Oltre il tetto: iberna le schede idonee in ordine LRU fino a scendere sotto il 90 % del tetto. Notifica discreta in UI "Liberati X MB".
- **Pressione memoria di sistema:** se la RAM libera di Windows scende sotto il 10 %, applica subito Hard Unload a tutte le schede idonee non usate negli ultimi 2 minuti.
- **Monitor Risorse** (pannello egui, `Shift+Esc`): per scheda RAM stimata, CPU, stato, ultimo uso, pulsanti "Congela / Iberna / Termina"; totale browser; contatore "RAM risparmiata" (somma delle RAM misurate al momento dell'ibernazione).
- **Accettazione (unit test):** policy LRU, esclusioni, soglie dei profili, calcolo tetto RAM, con orologio iniettabile (trait `Clock`) per test deterministici. **(E2E):** §8.3 verifica le transizioni di stato e il calo di RAM.

### 5.6 AdBlock, Userscript, Custom CSS

- Motore `adblock` (Brave) con EasyList + EasyPrivacy + uBlock filtri base (+ lista cookie-banner opzionale). Liste predefinite **incluse in `assets/filters/`** (funziona offline al primo avvio) e aggiornate automaticamente ogni 4 giorni in background. Motore serializzato su disco (`serialize`/`deserialize`) per avvio istantaneo; ricostruzione solo su worker thread.
- Blocco di rete: `AddWebResourceRequestedFilter("*", ALL)` + evento `WebResourceRequested` → se bloccato, risposta vuota `403`. Il check deve costare < 0,1 ms per richiesta (il motore vive in un `Arc` leggibile dal main thread; nessun lock lento).
- Filtri cosmetici: CSS di nascondimento generato dal motore iniettato a `DOMContentLoaded` per dominio.
- Contatore elementi bloccati sull'icona scudo nella barra URL; clic → disattiva per il sito (whitelist salvata).
- Userscript `.js` (header stile Greasemonkey `@match`, `@run-at`) e Custom CSS per dominio da `%LOCALAPPDATA%\Chrust\userscripts\` e `usercss\`, gestibili da Impostazioni (abilita/disabilita, apri cartella, ricarica).
- **Accettazione (unit test):** URL di test noti bloccati/permessi; matching `@match`. **(E2E):** fixture locale con una richiesta a un dominio pubblicitario noto → bloccata.
- Non deve mai rompere Gmail, Docs, Meet, YouTube, Drive (whitelist di sicurezza per domini `*.google.com` essenziali se necessario, documentata).

### 5.7 Storage e importazione da Chrome

- SQLite (`rusqlite` bundled, WAL, accesso solo da worker thread tramite un attore dedicato): cronologia (FTS5 su titolo+URL), segnalibri (cartelle, ordine, barra preferiti), sessioni/Workspace/schede, permessi per sito, zoom per sito, download, impostazioni varie. Migrazioni versionate (`user_version`).
- Pagine native egui: Cronologia (ricerca, eliminazione per intervallo: ultima ora/giorno/tutto), Segnalibri (gestore con drag & drop), Download.
- **Importa da Chrome (1 clic):** rileva i profili in `%LOCALAPPDATA%\Google\Chrome\User Data\` (`Local State` → nomi profili), l'utente sceglie (preselezionato `Default`):
  - `Bookmarks` (JSON) → segnalibri con cartelle;
  - `History` (copia in `%TEMP%` prima di aprire, funziona anche con Chrome aperto) → cronologia;
  - Password: Chrome usa crittografia *app-bound* non decifrabile da terzi → **guidare l'utente** a esportare il CSV (pulsante che apre `chrome://password-manager/settings` in Chrome via `ShellExecuteW` se possibile, con istruzioni) e importare il CSV nel vault, poi proporre di cancellare il CSV in modo sicuro.
  - Supporta anche Edge (`%LOCALAPPDATA%\Microsoft\Edge\User Data\`) con lo stesso codice.
- **Accettazione (unit test):** parser con fixture JSON/SQLite/CSV reali-anonimizzate in `tests/fixtures/`.

### 5.8 Password Manager (Zero-Knowledge)

- Vault `vault.bin`: chiave derivata da Master Password con **Argon2id** (parametri adattivi: ~64 MiB / 3 iterazioni su `Eco`, 256 MiB su `Workstation`, salvati nell'header), cifratura **AES-256-GCM** con nonce casuale per ogni salvataggio, header versionato, `zeroize` su chiavi e password in memoria.
- **Windows Hello:** se disponibile (`UserConsentVerifier::CheckAvailabilityAsync`), la chiave del vault viene protetta con DPAPI (`CryptProtectData`, ambito utente) e rilasciata solo dopo verifica Hello. Per una app Win32 usa `IUserConsentVerifierInterop::RequestVerificationForWindowAsync` con l'`HWND` della finestra principale (altrimenti il dialogo compare dietro). Fallback automatico: Master Password.
- Blocco automatico dopo 15 min di inattività (configurabile) e al blocco di Windows.
- Gestore egui: elenco, ricerca, aggiungi/modifica/elimina, generatore password, copia negli appunti con pulizia automatica dopo 30 s, rilevamento password duplicate/deboli.
- **Autofill:** script iniettato rileva form di login e invia `origin` + struttura via `WebMessageReceived`; Chrust mostra un piccolo overlay "Compila con Chrust" (viewport egui) solo se esistono credenziali per **quell'origine esatta** (schema+host+porta) e la pagina è HTTPS (o `localhost`). Compila solo dopo clic esplicito. Proposta di salvataggio/aggiornamento credenziali dopo invio form. Nessun dato del vault viene mai esposto a script di pagina senza azione utente.
- **Accettazione (unit test):** round-trip cifratura, password errata rifiutata, manomissione ciphertext rilevata (tag GCM), migrazione header; Hello astratto dietro un trait con mock.

### 5.9 Ecosistema Google (API ufficiali, Client ID personale gratuito)

- **OAuth 2.0 Desktop con PKCE** e redirect loopback `http://127.0.0.1:<porta_casuale>` (server HTTP minimale su worker, timeout 5 min). Scope minimi:
  `openid email profile`, `gmail.modify`, `calendar.readonly`, `drive.file` + `drive.metadata.readonly` + `drive.appdata`, `tasks`.
- Più account Google collegabili (uno per Workspace). Refresh token cifrati con DPAPI in SQLite; refresh automatico; revoca da Impostazioni.
- Gestione errori: offline, token scaduto/revocato (badge "Riconnetti"), quota (backoff esponenziale con jitter). Polling: Gmail ogni 2 min (usa `history.list` incrementale dopo la prima sincronizzazione), Calendar ogni 10 min, solo con finestra non minimizzata o ogni 15 min se minimizzata.
- **Google Sidebar nativa egui** (`Ctrl+B`, destra, ridimensionabile, collassabile; 0 WebView):
  - **Gmail:** non lette (badge anche sull'icona), ultimi 20 thread (mittente, oggetto, snippet, ora), "Segna come letto", "Archivia", clic → apre il thread in una scheda (`https://mail.google.com/mail/u/<email>/#inbox/<id>`). Notifica Windows (toast) per nuove mail, disattivabile.
  - **Calendar:** eventi di oggi e domani, evento in corso evidenziato, pulsante "Entra in Meet" (`hangoutLink`/`conferenceData`), notifica 5 min prima.
  - **Drive:** ricerca file (nome/contenuto), recenti, clic → apre in scheda. Integrato nella Command Palette.
  - **Tasks:** liste e attività, aggiungi/completa/elimina.
  - **Note rapide:** blocco note Markdown semplice salvato come file in `appDataFolder` (sync tra PC).
  - **Keep:** non esiste API pubblica per account personali → pulsante che apre `keep.google.com` in un **pannello WebView temporaneo** nella sidebar, distrutto (0 MB) appena chiuso. Documenta in `KNOWN_LIMITATIONS.md`.
- **Accettazione (test con `wiremock`):** parsing risposte Gmail/Calendar/Drive/Tasks, refresh token, gestione 401/403/429, PKCE (verifier/challenge corretti).

### 5.10 Sincronizzazione tra i PC (Google Drive `appDataFolder`)

- Bundle JSON cifrato AES-256-GCM con chiave derivata dalla Master Password del vault (stessa su tutti i PC → zero-knowledge, Google vede solo byte cifrati) contenente: segnalibri, cronologia ultimi 90 giorni, Workspace e schede aperte (visibili come "Schede su altri PC" nella palette e nella pagina Nuova Scheda), impostazioni e `theme.toml`, permessi per sito, userscript/CSS, vault password.
- Merge **per record** con UUID + `updated_at` + tombstone per le eliminazioni (last-writer-wins per record, mai sovrascrittura totale). `device_id` per PC.
- Sync all'avvio, ogni 10 min se ci sono modifiche, e alla chiusura (max 3 s, poi rinuncia). Indicatore stato sync in Impostazioni e icona discreta.
- **Accettazione (unit test):** merge con conflitti, tombstone, due dispositivi simulati, round-trip cifratura bundle, bundle corrotto non distrugge i dati locali.

### 5.11 Impostazioni

Pagina nativa egui (`Ctrl+,`) con sezioni: Generale (pagina iniziale, motore ricerca, browser predefinito), Aspetto (tema, editor colori, layout, densità, font), Schede e Prestazioni (profilo HW, soglie, tetto RAM, whitelist, monitor), Privacy e AdBlock (liste, whitelist, cancella dati di navigazione per profilo), Password (Hello, master password, import/export CSV), Account Google (collega/scollega, Client ID), Sync, Workspace, Scorciatoie, Userscript/CSS, Avanzate (log, cartella dati, reset). Ogni impostazione salvata in `settings.toml` con effetto immediato.

### 5.12 Integrazione Windows

- Icona `.ico` multi-risoluzione embedded (`winres`/`embed-resource`), manifest con DPI awareness `PerMonitorV2`, nome e versione nel file.
- **Auto-installazione dall'exe (nessuno script, nessun privilegio admin):** quando `Chrust.exe` viene avviato da una posizione diversa da `%LOCALAPPDATA%\Programs\Chrust\` (es. Download, chiavetta USB, Desktop), mostra una piccola finestra egui "Installa Chrust su questo PC" con pulsante unico **Installa** (e link "Usa senza installare"). L'installazione:
  - copia se stesso in `%LOCALAPPDATA%\Programs\Chrust\Chrust.exe`;
  - crea i collegamenti nel Menu Start e sul Desktop (`IShellLinkW`);
  - registra Chrust come browser selezionabile in HKCU (`Software\Clients\StartMenuInternet\Chrust`, `RegisteredApplications`, ProgID `ChrustHTML` per `http`, `https`, `.html`, `.htm`, `.pdf`) e la voce in "App installate" di Windows (`HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Chrust`) con disinstallazione tramite `Chrust.exe --uninstall`;
  - avvia la copia installata e chiude quella temporanea; poi propone (una volta) di impostarlo come browser predefinito aprendo `ms-settings:defaultapps`.
- **Aggiornamento manuale semplice:** se si avvia un `Chrust.exe` con versione più recente di quella installata, il pulsante diventa **Aggiorna** (sostituisce l'exe installato chiudendo prima l'istanza in esecuzione; dati utente intatti).
- `Chrust.exe --uninstall`: rimuove collegamenti, chiavi di registro ed exe installato; chiede se eliminare anche i dati utente in `%LOCALAPPDATA%\Chrust\`.
- Jump list / menu tasto destro sulla taskbar: "Nuova scheda", "Nuova finestra" (opzionale), "Workspace...".
- Supporto multi-finestra: trascinare una scheda fuori crea una nuova finestra (se troppo complesso per la stabilità: "Sposta in nuova finestra" dal menu scheda; registra in DECISIONS.md).

---

## 6. SICUREZZA E PRIVACY

- Nessuna telemetria. Nessuna chiamata di rete non richiesta oltre: aggiornamento liste filtri, API Google (se collegato), siti visitati.
- Segreti (token, chiavi) mai nei log; `tracing` con filtro che redige campi sensibili.
- Bridge JS ↔ Rust: valida ogni messaggio (schema JSON, origine della pagina, dimensione massima 64 KB). Nessuna funzione Rust esposta in modo generico alle pagine.
- DevTools disponibili ma nessun flag che disabiliti la sicurezza (`--disable-web-security` vietato).
- SmartScreen di WebView2 lasciato attivo.

---

## 7. QUALITÀ DEL CODICE

- Rust edition più recente stabile supportata dal toolchain installato (`rustc 1.100+`).
- `#![deny(unsafe_op_in_unsafe_fn)]`; ogni blocco `unsafe` (COM/Win32) con commento `// SAFETY:`; wrapper sicuri nei crate `engine`/`resource_mgr`, nessun `unsafe` in `ui`.
- Errori con `thiserror` nelle librerie e `anyhow` nel binario; mai `unwrap()`/`expect()` in produzione salvo invarianti documentate.
- Log in `%LOCALAPPDATA%\Chrust\logs\`, livello `info` in release, `debug` con `--verbose`.
- Panic hook che scrive un crash report nei log e mostra un dialogo con "Riavvia Chrust" (ripristina la sessione).

---

## 8. TEST E VERIFICA AUTONOMA (Claude Code non può cliccare: deve verificare da solo)

### 8.1 Unit test
Per ogni crate con logica: vedi i punti **Accettazione** di §5. Obiettivo: logica pura separata dagli effetti (trait per `Clock`, `HttpClient`, `HelloVerifier`, `ProcessInspector`).

### 8.2 Integration test
`google_hub` con `wiremock`; `storage` con DB temporaneo; `importer` con fixture; `vault` round-trip su file temporanei.

### 8.3 Self-test E2E reale: `Chrust.exe --selftest [--phase N] [--report path.json]`
Avvia il browser vero (finestra visibile, profilo dati temporaneo isolato in `%TEMP%`), serve `tests/fixtures/` tramite un server HTTP locale interno e esegue uno scenario scriptato, poi esce con codice `0` (ok) o `1` (fallito) e scrive un report JSON. Scenario cumulativo per fase:
1. Avvio, finestra pronta, misura tempo di avvio; apre 3 schede su fixture locali; navigazione, back/forward; `target=_blank` → nuova scheda; ridimensiona la finestra e verifica i bounds WebView (DPI-corretti); attiva Split View; cambia tema Chiaro ↔ Scuro e layout Orizzontale ↔ Verticale; apre e chiude la Command Palette. **Screenshot** della finestra intera (via `PrintWindow`/`BitBlt` + `CapturePreview`) in `target/selftest/` per ogni stato: `light_horizontal.png`, `dark_vertical.png`, `split_view.png`, `palette.png`.
2. Apre 20 schede, forza (comando debug) Soft Suspend e Hard Unload con orologio accelerato, verifica stati, misura RAM prima/dopo (KPI §1.1), verifica che una scheda con audio fixture e una con form "dirty" NON vengano ibernate, ripristino scroll dopo riattivazione.
3. Verifica blocco di una richiesta pubblicitaria nota nella fixture, iniezione userscript, isolamento cookie tra Workspace.
4. Salva/legge segnalibri e cronologia, importa fixture Chrome, crea vault, salva credenziale, autofill su fixture login `localhost`.
5. Google hub contro server mock locale (variabile d'ambiente per base URL), sidebar popolata, sync bundle round-trip su storage mock.
6. Misura KPI finali (RAM shell, CPU idle 10 s, dimensione exe) in release.

**Dopo ogni esecuzione, apri e guarda gli screenshot** generati (sono immagini PNG leggibili) per verificare visivamente che l'interfaccia sia corretta, allineata, leggibile in chiaro e in scuro, senza WebView fuori posto o overlay nascosti. Correggi finché non sono puliti.

### 8.4 `scripts/measure.ps1`
Misura RAM (working set + private bytes) di `Chrust.exe` e di tutti i processi WebView2 discendenti, CPU media su 10 s; stampa tabella e JSON.

---

## 9. PIANO DI ESECUZIONE A FASI (con Definition of Done)

> Alla fine di **ogni** fase: `cargo fmt --all` → `cargo clippy --workspace --all-targets -- -D warnings` → `cargo test --workspace` → `cargo run -p app -- --selftest --phase N` → controlla screenshot → aggiorna `PROGRESS.md` → copia di backup in `backup\fase-N\`.

- **Fase 0 — Fondamenta:** verifica toolchain (`rustc`, `cargo`, MSVC link, WebView2 Runtime), creazione di `.cargo/config.toml` con CRT statico, creazione di `CLAUDE.md`, `PROGRESS.md`, `DECISIONS.md`, `KNOWN_LIMITATIONS.md`, workspace con tutti i crate vuoti ma compilanti, `common` (percorsi, errori, messaggi), logging, panic hook. **Spike di rischio:** finestra eframe con UNA WebView child che carica una pagina, ridimensionabile e DPI-corretta. Non proseguire finché lo spike non funziona (registra la soluzione in DECISIONS.md).
- **Fase 1 — Browser utilizzabile:** §3 completo, §5.1, §5.2, §5.4 (senza fonte Drive), pagina Nuova Scheda, sessione, single instance, permessi, download, fullscreen, menu contestuale. Self-test fase 1 + screenshot puliti.
- **Fase 2 — Risorse:** §5.5 completo + Monitor Risorse. Unit test policy + self-test fase 2 con KPI RAM.
- **Fase 3 — AdBlock & Workspace:** §5.6, §5.3, dark mode forzata, `theme.toml` hot-reload ed editor temi.
- **Fase 4 — Dati e password:** §5.7, §5.8, pagine sobrie e tabellari Cronologia/Segnalibri/Download (nessun onboarding).
- **Fase 5 — Google:** §5.9, §5.10, fonte Drive nella palette, pagina Account Google con procedura guidata Client ID.
- **Fase 6 — Impostazioni & Windows:** §5.11, §5.12, icona, manifest, auto-installazione/aggiornamento/disinstallazione dall'exe, jump list, toast.
- **Fase 7 — Rifinitura e release:**
  - `[profile.release]`: `opt-level = 3`, `lto = "fat"` (o `"thin"` se il tempo di build supera 10 min), `codegen-units = 1`, `panic = "abort"` solo se il panic hook resta funzionante (altrimenti `unwind`), `strip = true`.
  - Audit: `rg -n "todo!|unimplemented!|dbg!|FIXME|XXX"` = 0 risultati; `rg -n "unwrap\(\)|expect\("` solo in test o con commento di invariante.
  - Self-test completo in release (`--selftest` tutte le fasi) + `scripts/measure.ps1` → KPI §1.1 rispettati (se un KPI non è raggiungibile, ottimizza; se impossibile, documenta il valore reale in `KNOWN_LIMITATIONS.md`).
  - Documentazione in italiano: `README.md` (cos'è, come si avvia, scorciatoie, dove sono i dati), `GUIDA_AVVIO_E_GOOGLE_CLOUD.md` (vedi §11), `KNOWN_LIMITATIONS.md`, `DECISIONS.md` aggiornato.
  - Copia l'exe finale in `dist\Chrust.exe` e verifica: `dumpbin /dependents` mostra solo DLL di sistema; avviandolo da `dist\` compare la finestra di installazione; l'installazione crea collegamenti e voce in "App installate"; il collegamento sul Desktop avvia Chrust; `--uninstall` rimuove tutto. Al termine reinstalla Chrust per l'utente corrente così è pronto all'uso.
  - Backup finale in `backup\v1.0.0\`.

**Definition of Done finale:** tutte le caselle di `PROGRESS.md` spuntate, test verdi, self-test release verde, KPI misurati e riportati nel README, `dist\Chrust.exe` presente come **unico file** autosufficiente (copiandolo su un altro PC Windows 10/11 si installa e funziona da solo), Chrust installato su questo PC con collegamento sul Desktop.

---

## 10. FALLBACK PREDEFINITI (usali senza chiedere)

| Problema | Fallback |
|---|---|
| `wry` non espone un'API necessaria (profili, request filter, TrySuspend, AcceleratorKey) | Accedi a `ICoreWebView2Controller`/`ICoreWebView2` via `WebViewExtWindows::controller()` e `webview2-com` |
| `wry` + `eframe` incompatibili come child window | Usa direttamente `webview2-com` (`CreateCoreWebView2EnvironmentWithOptions` + `CreateCoreWebView2Controller` sull'HWND di eframe) |
| `wgpu` instabile su Intel HD 620 | backend `glow` (OpenGL) |
| Profili WebView2 (`ProfileName`) non disponibili | cartelle dati separate per Workspace (documenta il costo RAM) |
| Associazione renderer↔scheda impossibile | EcoQoS solo su renderer senza schede visibili; altrimenti affidati a `TrySuspend` + `MemoryUsageTargetLevel` |
| Windows Hello non disponibile sul PC | Master Password |
| Google blocca il consenso OAuth in WebView | browser di sistema con loopback |
| Overlay viewport egui con problemi di posizionamento | pannello modale con WebView nascosta + screenshot cachato |
| Drag di schede tra finestre instabile | "Sposta in nuova finestra" da menu |
| Toast nativi problematici | notifica in-app nella barra di stato |

---

## 11. CONTENUTO OBBLIGATORIO DI `GUIDA_AVVIO_E_GOOGLE_CLOUD.md`

Guida in italiano, passo-passo, con URL esatti:
1. Come installare Chrust su un PC: copiare `Chrust.exe` (es. via chiavetta o Drive), fare doppio clic, premere **Installa**. Cosa fa il primo avvio. Come aggiornare (avviare il nuovo exe → **Aggiorna**) e come disinstallare.
2. Creare il progetto su https://console.cloud.google.com/ (gratuito, nessuna carta richiesta).
3. Abilitare: Gmail API, Google Calendar API, Google Drive API, Google Tasks API.
4. Schermata di consenso OAuth: tipo *Esterno*, aggiungere la propria email come utente di test, aggiungere gli scope del §5.9.
5. **Importante:** impostare lo stato di pubblicazione su **"In produzione"** (senza verifica) per evitare che i refresh token scadano ogni 7 giorni come succede in modalità *Test*; al primo accesso Google mostrerà "App non verificata" → *Avanzate* → *Vai a Chrust (non sicura)*: è normale perché l'app è tua.
6. Creare credenziali *ID client OAuth* di tipo **App desktop**, copiare Client ID e Client Secret, incollarli in Chrust → Impostazioni → Account Google → Collega.
7. Ripetere solo il collegamento (non la creazione del progetto) sugli altri PC, oppure lasciare che il Sync porti le impostazioni (il Client ID viaggia nel bundle cifrato; il login va confermato su ogni PC).
8. Risoluzione problemi comuni (errore `redirect_uri_mismatch`, `access_denied`, token scaduto, quota).

---

## 12. LIMITI REALI DA DOCUMENTARE IN `KNOWN_LIMITATIONS.md` (onestà verso l'utente)

- Estensioni del Chrome Web Store non supportate (sostituite da funzioni native + userscript).
- Chrome Sync ufficiale non disponibile per browser terzi (sostituito dal Sync cifrato su Drive).
- Google Keep senza API pubblica (pannello web temporaneo).
- Password e cookie di Chrome non decifrabili direttamente (import tramite CSV; login ai siti da rifare una volta).
- Contenuti DRM: dipendono dal supporto di WebView2 (PlayReady sì; verifica e annota il comportamento di Netflix/Spotify/Prime).
- L'exe non è firmato digitalmente: al primo avvio su un PC Windows potrebbe mostrare SmartScreen "Windows ha protetto il PC" → *Ulteriori informazioni* → *Esegui comunque* (una sola volta per PC). Spiegalo anche nella guida §11 punto 1.
- Qualsiasi altro limite scoperto durante lo sviluppo, con il valore reale misurato.
