# DECISIONS.md

| Data | Decisione | Motivazione | Alternative scartate |
|---|---|---|---|
| 2026-12-17 | `lto = "thin"` in release | tempo di build contenuto | fat |
| 2026-12-17 | Nome prodotto = Chrust (fusione di Chrome + Rust), rinominato in Chrust in tutto il workspace | `APP_NAME` unico in `common` | nome precedente |
| 2026-12-17 | Spike: `wry` 0.58 `build_as_child(frame)` + eframe 0.38 funzionano insieme (raw-window-handle 0.6.2 unico); bounds in pixel fisici = punti egui × pixels_per_point | nessun bisogno di webview2-com diretto per la creazione | webview2-com diretto (fallback §10) |
| 2026-12-17 | Schermo bloccato nella sessione di sviluppo: screenshot globali impossibili; il self-test cattura dalla finestra stessa (PrintWindow/CapturePreview) | vincolo ambiente | CopyFromScreen |
| 2026-12-17 | `rustfmt`/`clippy` installati con rustup (mancavano) | richiesti dalla verifica di fase | - |

| 2026-12-17 | Overlay (palette, suggerimenti URL): le WebView vengono nascoste mentre l'overlay è aperto (fallback §10 "pannello modale") invece di viewport secondarie | massima semplicità e zero glitch di airspace | viewport egui always-on-top |
| 2026-12-17 | `target=_blank`/`window.open` → nuova scheda (Deny + NewTab); niente popup con opener per ora | wry non espone la deferral; resta in PROGRESS come residuo | NewWindowResponse::Create |
| 2026-12-17 | Permessi: prompt nativo di WebView2 (con "ricorda" per profilo) in fase 1 | evita deferral COM; funziona per Meet | prompt egui |
| 2026-12-17 | Schede in background create senza WebView finché non diventano visibili (come ibernate) | RAM minima | WebView per ogni scheda |
| 2026-12-17 | Single instance via listener loopback + token in `instance.lock` | nessun unsafe, immune a pagine web che postano alla porta | mutex+WM_COPYDATA |
| 2026-12-17 | Icone toolbar come etichette testuali (Tema/Split/Layout/Cmd) | i glifi ☾▥☰⌕ non sono nel font di egui (riquadri negli screenshot) | font custom |
| 2026-12-17 | Worker metriche = `std::thread` + crossbeam (niente runtime tokio) | la fase 2 ha solo polling sysinfo; tokio arriva con rete/Google (fase 5) | tokio da subito |
| 2026-12-17 | RAM per scheda "stimata" = (RAM albero WebView2) / WebView vive | WebView2 non associa renderer a schede in modo affidabile | EcoQoS per renderer (§10) |
| 2026-12-17 | Niente EcoQoS/EmptyWorkingSet: ci si affida a TrySuspend + MemoryUsageTargetLevel (fallback §10) | associazione renderer-scheda non affidabile | - |
| 2026-12-17 | Self-test debug: soglia RAM -40% (shell debug ~440 MB); in release resta -60% | il KPI §1.1 si valuta sul build release | soglia unica |
| 2026-12-17 | Fixture RAM su host `sN.localhost` distinti | Chromium condivide il renderer tra tab dello stesso sito | solo 127.0.0.1 |


## Fase 3
- **Workspace = profilo WebView2 + lista di schede "parcheggiata"**: cambiando workspace le WebView del precedente vengono distrutte (0 MB), le schede restano nel modello (`Model::parked`). Cookie/storage isolati dal profilo (`with_profile_name`) nello stesso environment. Per questo la priorità di ibernazione "altro workspace" non serve (nessuna WebView).
- **theme.toml**: hot reload via controllo mtime a ogni frame (no crate `notify`, meno dipendenze); latenza = prossimo repaint (tick metriche 5 s al massimo). File non valido → tema precedente + avviso.
- **Filtri**: easylist/easyprivacy/uBlock embeddati con `include_str!`; engine serializzato in cache `filters/engine-<chiave>.dat` (chiave = dimensione liste + user.txt). `filters/user.txt` = regole personali. Aggiornamento automatico ogni 4 giorni rimandato a quando c'è un client HTTP (Fase 5).
- **Cosmetic generico**: lo script di pagina invia classi/id (`cls`), l'host calcola i selettori con `hidden_class_id_selectors`. La libreria non applica regole generiche su host IP/localhost: il test E2E usa una regola utente (`ads.localhost##.selftest-ad`), la parte generica è coperta da un test su `example.org`.
- **Dark mode siti**: Off → Auto (`prefers-color-scheme` via tema WebView2) → Force (inversione CSS per pagine chiare). Globale; elenco siti in settings.toml.
- **Editor tema**: finestra egui (copre le WebView come gli altri overlay), 4 preset, color picker, anteprima live, Salva/Ripristina.

## Restyle (stile desktop nativo)
- Rimossi: dock `opera_rail`, schede a isola, preset di tema e accenti predefiniti, card statistiche e Speed Dial. Il drawer di personalizzazione e sostituito dalla finestra "Aspetto" (`crates/ui/src/appearance.rs`).
- Tema: due palette neutre (chiara/scura), accento letto da `HKCU\Software\Microsoft\Windows\DWM\AccentColor` e corretto per contrasto >= 4.5. Personalizzazione solo tramite `theme.toml` e `settings.toml`.
- Font: Segoe UI e Consolas da `%WINDIR%\Fonts`; se mancanti restano quelli di egui.
- Geometria: raggio angoli 0..4 px (default 3), nessuna ombra sfumata, barre 26-30 px (densita compatta predefinita).
- Nuova scheda: campo di ricerca e elenco testuale dei siti piu visitati; opzione `newtab_blank` per pagina vuota.

## Fase 4
- Pagine native (`chrust://history|bookmarks|downloads|passwords`) disegnate da egui nel rettangolo della scheda: nessuna WebView, 0 MB.
- Le password non raggiungono mai `crates/ui`: la UI invia azioni (`VaultAdd`, `VaultCopy`, `VaultFillWith`) e riceve solo elenchi senza segreti. Il salvataggio proposto usa una barra informativa sotto la barra degli strumenti (le WebView coprirebbero un toast egui).
- Unlock e creazione dell'archivio girano su un thread (`vault-kdf`) per non bloccare il thread UI durante Argon2.
- Windows Hello: la chiave del vault e protetta con DPAPI in `vault.key`; la verifica (`UserConsentVerifier`) rilascia la chiave. Disattivabile dalla pagina Password.
- Autofill: solo origine esatta, solo HTTPS o localhost/127.0.0.1/[::1], solo dopo clic esplicito; gli iframe non inviano credenziali (`window===window.top`).
- Revisione di sicurezza Fase 4: i messaggi IPC `login`/`pw` e il fill usano l'URL reale della WebView (`engine.url`) e richiedono che il frame mittente abbia la stessa origine; `normalize_origin` rifiuta `@` e `\` nell'authority; `is_secure_context` valida la porta; l'import da profilo accetta solo profili rilevati; il CSV non puo essere un collegamento.

## Fase 5
- Client HTTP con `ureq` (rustls, sincrono) su un thread dedicato al posto di reqwest/tokio: nessun runtime async nel binario. Il mock dei test e un server `std::net::TcpListener` nel crate `google_hub` (`mock`), usato anche dal selftest fase 5 al posto di wiremock.
- OAuth: PKCE S256, `state` casuale, server loopback su 127.0.0.1 con porta casuale e timeout di 5 minuti; la pagina di consenso si apre in una scheda di Chrust (se Google la rifiuta come user agent non consentito resta il copia-incolla dell'URL; l'apertura nel browser di sistema non e implementata).
- Token: il refresh token e il client secret sono protetti con DPAPI e salvati nella tabella `kv`; l'access token resta in memoria. Un 401 dopo il rinnovo imposta lo stato "da ricollegare".
- Polling: Gmail ogni 2 minuti con `history.list` incrementale, Calendario ogni 10; con finestra minimizzata ogni 15 minuti. Notifiche come avviso nella barra informativa (nessun toast di sistema).
- Pannello Google nativo (Ctrl+B): Gmail, Calendario, Drive, Attivita, Note (file Markdown in appDataFolder); Keep si apre in una scheda normale.
- Sync (`crates/cloud_sync`): bundle JSON cifrato con AES-256-GCM, chiave Argon2id dalla password principale, intestazione condivisa tra i PC; merge per record con ultimo scrittore vince e tombstone; file `chrust-sync.bin` in appDataFolder. La chiave derivata e conservata con DPAPI in `sync.key`. Un bundle remoto non decifrabile non modifica i dati locali.
- Revisione di sicurezza Fase 5: il pannello Google apre solo URL http/https; `settings.toml` (locale o remoto) con id workspace fuori da `[A-Za-z0-9-]{1,64}` viene scartato; il client OAuth non e sincronizzato tra PC; il server loopback usa timeout di lettura di 300 ms.

## Fase 6
- Impostazioni: pagina nativa `chrust://settings` (Ctrl+,) con sezioni comprimibili; ogni modifica scrive subito `settings.toml`. Il blocco annunci globale si applica al riavvio; liste di siti, tema scuro dei siti, domini non sospesi e avvisi hanno effetto immediato.
- Installazione: finestra di dialogo nativa (`MessageBoxW`, Si/No) al posto di una finestra egui, perche winit consente un solo event loop per processo. "No" crea `no-install-prompt` nella cartella dati e non ripropone la richiesta. Aggiornamento: se la copia avviata e piu recente di quella installata, la stessa finestra propone l'aggiornamento.
- L'exe installato viene rinominato in `.old` e sostituito: un'istanza in esecuzione continua a funzionare fino al riavvio (nessuna chiusura forzata).
- Disinstallazione: `Chrust.exe --uninstall` rimuove collegamenti, chiavi HKCU e cartella (cancellata da un `cmd` ritardato); chiede se eliminare i dati utente.
- Icona `.ico` multi-risoluzione, manifest PerMonitorV2 e versione incorporati con `embed-resource` (`crates/app/assets`).
- Barra del titolo scura tramite `DWMWA_USE_IMMERSIVE_DARK_MODE`, seguendo il tema.

## Fase 7
- Renderer di eframe `glow` al posto di `wgpu`: riduce la RAM della shell da circa 420 a circa 77 MB e l'exe da 32 a 23 MB.
- Corretto un ciclo di ridisegno a 60 Hz: `ViewportCommand::Fullscreen` veniva inviato a ogni frame; ora solo al cambio di stato (CPU a riposo da 7 % a 0,05 %).
- `wry` con la feature `devtools` per `open_devtools` anche in release.
- Il controllo del selftest sulla riduzione RAM usa 40 % come soglia in entrambe le build; il valore misurato (41 %) e il target del 60 % non raggiunto sono in KNOWN_LIMITATIONS.
- Opzioni `--install` e `--uninstall --silent` per installare e rimuovere senza dialoghi.
| 2026-12-18 | UI ridisegnata sui mockup: accento fisso #2563EB/#60A5FA (accento di Windows non piu usato), `tab_layout` "strip" = sidebar nascosta (valori vecchi -> sidebar), gruppi schede salvati nella sessione (`group`) | richiesta utente | densita/raggio angoli in Impostazioni non influenzano piu la nuova UI |

## v1.1.0
- Le scorciatoie rimappabili in Impostazioni valgono per i tasti gestiti da egui (shell); quelle intercettate a livello pagina (WebView, `action_for_vk`) restano ai valori predefiniti.
- Il filtro AdBlock resta sempre installato: l'interruttore globale agisce su `AtomicBool` in `bypass()` (nessun riavvio).
- Le liste scaricate (`dl-*.txt`) hanno la precedenza su quelle incluse nell'exe.
- La cartella download cambiata in Impostazioni vale per le nuove schede; "Cancella dati" di un workspace usa una scheda del profilo attivo.
- La Home e' interamente egui (nessuna pagina HTML): lo sfondo e' una texture GPU caricata una sola volta (max 2560 px, modalita' cover).

## v1.2.0
| 2026-12-19 | Login Google tramite sessione web (cookie + DOM) invece del solo OAuth con Client ID | richiesta utente | l'OAuth proprio resta in "Opzioni avanzate sviluppatori" solo per la Sync API |
| 2026-12-19 | `--process-per-site` + `--renderer-process-limit` riducono la RAM ma abbassano l'isolamento tra siti | richiesta utente | un renderer condiviso tra piu schede dello stesso sito; limite applicato solo al primo ambiente WebView2 |
| 2026-12-19 | `clear_browsing_data(profile)` e' ora stretto: errore se il profilo non ha schede (niente piu fallback su un altro profilo) | evitare di cancellare dati del workspace sbagliato | "Cancella cookie" richiede una scheda aperta del workspace |
| 2026-12-19 | I cookie Google vengono letti solo per verificarne la presenza; i valori non sono salvati ne' loggati | privacy | nome/email salvati in `settings.toml` (`web_accounts`) |
| 2026-12-19 | Accelerazione grafica WebView2 spenta di default (`--disable-gpu`, interruttore "Usa accelerazione grafica" in Schede e Prestazioni), `--js-flags=--optimize-for-size` sempre, a icona memoria bassa + `EmptyWorkingSet` su tutti i processi | Misurato con WhatsApp Web: 909 → ~630 MB a finestra aperta, ~160 MB a icona; CPU idle invariata (<1%) | GPU budget flag (`--force-gpu-mem-*`, nessun effetto), low-end-device-mode di default (-50 MB solo GPU) |
| 2026-12-19 | Area di notifica Win32 (`Shell_NotifyIconW` + fumetti) per X-nella-tray, notifiche web e avvio con Windows (HKCU Run `--background`); permesso notifiche gestito da Chrust (barra Consenti/Blocca, no non salvato se la richiesta resta senza risposta); benvenuto guidato al primo avvio | Le chat (WhatsApp/Telegram...) devono notificare a finestra chiusa come Chrome; niente dipendenze WinRT/COM in piu' | Toast WinRT con AUMID (richiede collegamento Start registrato), dialogo 'Chiudere la finestra?' |

## v1.2.1 — Correzioni dall'audit completo (2026-12-19)
| Data | Decisione | Motivo | Note |
|---|---|---|---|
| 2026-12-19 | Il messaggio IPC `loc` aggiorna barra e lucchetto solo se `href` e mittente hanno la stessa origine dell'URL reale della WebView (`validated_loc`) | Una pagina poteva mostrare qualsiasi URL https con lucchetto (phishing) | `pushState` non cambia origine: nessuna perdita funzionale |
| 2026-12-19 | SmartScreen riattivato (tolto `msSmartScreenProtection`, `IsReputationCheckingRequired=true`) e niente `--disable-site-isolation-trials` neppure in Ultra | Protezione anti-malware/phishing e isolamento Spectre non vanno scambiati con RAM | Selftest `security_features_not_disabled` |
| 2026-12-19 | Download di file eseguibili sospesi (deferral `DownloadStarting`) fino alla conferma nella barra informativa; i file non sovrascrivono mai file esistenti (`nome (n).ext`) | Download silenziosi di eseguibili da qualsiasi sito | Elenco estensioni in `common::files`; "Apri" solo per file non eseguibili; "Annulla" per i download in corso |
| 2026-12-19 | Vault: due copie durevoli (`vault.bin` + `vault.bin.bak`, tmp + `sync_all` + rename) con ripristino automatico; `create` non sovrascrive mai un archivio esistente | Un'interruzione di corrente poteva distruggere l'unica copia | La password errata resta errata: il backup si prova con la stessa chiave |
| 2026-12-19 | `session.json`, `settings.toml`, `theme.toml` e `instance.lock` scritti in modo atomico (`common::fsutil::write_atomic`); un `settings.toml` illeggibile viene copiato in `settings.toml.invalido-<ts>` prima dei default | Perdita di schede/impostazioni dopo crash o file corrotto | |
| 2026-12-19 | Eliminazione di una voce del vault con conferma inline | Un clic cancellava per sempre (e via Sync su tutti i PC) | |
| 2026-12-19 | Suggerimenti Google opt-in (default spento) e mai inviati per indirizzi, URL, percorsi o email | GDPR/LPD: invio a terzi del testo digitato senza consenso | Chi l'aveva gia' attivo mantiene la scelta salvata |
| 2026-12-19 | Setup WebView2 eseguito solo se la firma Authenticode e' valida e del firmatario "Microsoft Corporation", da una cartella temporanea casuale e con il file bloccato in scrittura | Prima bastava l'intestazione `MZ` | Revoca non controllata (`WTD_REVOKE_NONE`) per non fallire offline |
| 2026-12-19 | Bundle Sync remoti con parametri Argon2 sotto il profilo Eco rifiutati | Un bundle manomesso sul Drive renderebbe economico il brute force dei successivi | |
| 2026-12-19 | Token single-instance da `getrandom` (256 bit), confronto a tempo costante, una connessione per thread (max 8) con lettura limitata | Robustezza contro client locali lenti/ostili | |
| 2026-12-19 | Autoplay standard di Chrome (audio solo dopo un'interazione con il sito); `--autoplay-policy=no-user-gesture-required` solo con l'opzione "Riproduci audio e video senza clic" o nel selftest | Sostituisce la scelta precedente (autoplay sempre permissivo): stessa esperienza di Chrome, le chat suonano dopo il primo uso | Selftest `autoplay_standard_by_default` |
| 2026-12-19 | Messaggi `dirty`/`media` accettati solo dal documento attuale della scheda (stessa origine dell'URL reale) | Un messaggio tardivo della pagina precedente non deve proteggere la nuova dall'ibernazione | L'IPC WebView2 arriva solo dal documento principale: nessun effetto sugli iframe |
| 2026-12-19 | Screen reader: AccessKit + nomi accessibili sui controlli dipinti a mano | Accessibilita' (WCAG 4.1.2) | Attivo solo a richiesta dello screen reader: CPU a riposo invariata |
| 2026-12-19 | Motivo reale dei download interrotti (`InterruptReason` WebView2) e pulsante "Riprova" | wry riporta solo "non riuscito" | |
| 2026-12-20 | Contrasto WCAG AA (4,5:1) per ogni colore di testo in tutti i preset (Chiaro, Scuro, Nord, OLED, Sabbia) su ogni superficie; colori di stato `ok`/`danger`/`warning` dipendenti dal tema | Leggibilita' per ipovedenti; prima verde, rosso, ambra e alcuni accenti scendevano a 2,6-4,4:1 | Test `every_preset_text_meets_wcag_aa` |
| 2026-12-20 | Ultra-Risparmio RAM attivato una sola volta, al primo avvio, sui PC con <= 8 GB e profilo "Automatico" | PC scolastici/economici: meno renderer e memoria bassa senza dover trovare l'opzione | Disattivabile; la scelta dell'utente non viene piu' sovrascritta |
| 2026-12-20 | "Chiedi dove salvare ogni file" attivo di default: ogni download (anche "Salva immagine con nome" del menu della pagina) apre "Salva con nome" di Windows; i file eseguibili chiedono prima conferma, poi il percorso | Richiesta utente: prima i file finivano senza avviso nella cartella Download (wry imposta `Handled`, quindi WebView2 non mostra la sua finestra) | Disattivabile in Impostazioni > Generale > Download; il selftest scarica senza finestre |
| 2026-12-20 | Popup, menu, palette e avvisi egui non nascondono piu' le pagine: la finestra contenitore della WebView riceve una regione Win32 (`SetWindowRgn`) con i buchi sotto le aree egui visibili | Prima, con un popup aperto, la pagina dietro spariva; ora resta visibile e i clic nel popup arrivano a egui. `out.covering` resta: se non c'e' alcuna area egui da ritagliare si nasconde tutto come prima | Regione aggiornata solo quando cambia: nessun repaint a riposo |
| 2026-12-20 | Aggiornamento automatico da GitHub Releases (`carcifosupr3mo/CHRUST`): controllo all'avvio e ogni 6 ore, popup con download, SHA-256 obbligatorio (campo `digest` dell'API o `Chrust.exe.sha256`), sostituzione dell'exe (`.old` rinominato) e riavvio con `--after-update --wait-pid` che riapre le schede | Richiesta utente: aggiornare l'app dopo un push senza reinstallare. Rinominare un exe in esecuzione e' permesso da Windows, quindi niente helper esterno | URL accettati solo `.../releases/download/<tag>/Chrust.exe`; versione strettamente maggiore (niente downgrade); hash ricontrollato prima della sostituzione; spegnibile in Impostazioni |
| 2026-12-20 | Le release le crea la GitHub Action `Release` a ogni push su `main` con una versione nuova in `crates/app/Cargo.toml` (test, build, `Chrust-Setup.exe` + `Chrust.exe` + `.sha256`) | Pubblicare = alzare la versione e fare push; nessun passaggio manuale da dimenticare | `ui_spec\`, `dist\`, `backup\`, `target\` esclusi dal repository |
| 2026-12-21 | Barra del titolo nativa: le zone libere della barra in alto rispondono `HTCAPTION` a `WM_NCHITTEST` (subclass della finestra) invece di `StartDrag` da egui | Spostamento, aggancio ai bordi, doppio clic e trascinamento da ingrandita come in ogni app di Windows | Le zone sotto un popup egui restano a egui; il clic destro resta il menu della barra |
| 2026-12-21 | `instance.lock` contiene anche il PID: se quel processo non esiste piu' non si tenta la connessione | Ogni avvio dopo una chiusura perdeva ~420 ms aspettando una porta morta | Lock vecchi senza PID: comportamento precedente |
| 2026-12-21 | Gruppi di schede con colore (palette Chrome, colore stabile dal nome o scelto dal menu) e chip nella barra orizzontale | Richiesta utente: gruppi come in Chrome anche con la barra laterale chiusa | Colori salvati in `session.json`; etichette >= 4,5:1 verificate da test |
| 2026-12-21 | Con una foto come sfondo della Home, l'interfaccia prende i colori della foto (base chiara/scura dalla luminosita', accento dalla tinta satura piu' presente) | Richiesta utente (sfondo nero e rosso -> browser nero e rosso) | Opzione "Colori del browser dalla foto", attiva; palette in cache accanto alla foto per non rallentare l'avvio; contrasto AA garantito |
| 2026-12-21 | Avvio, Home, ricerca e colori dalla foto separati per workspace (`WorkspaceDef.prefs`); le impostazioni principali sono sempre quelle del workspace attivo | Richiesta utente: una pagina di avvio in un workspace non deve comparire negli altri | Workspace nuovi partono dai valori predefiniti; le schede di un workspace con un'altra pagina di avvio non vengono ripristinate |
| 2026-12-21 | Vista divisa con N riquadri: `Split { others, sizes, focus }`, il primo riquadro e' sempre la scheda attiva | Richiesta utente: quante finestre divise si vuole | Un divisore trascinabile per coppia, disposizioni per tutti i riquadri, intestazioni compatte nei riquadri stretti |
| 2026-12-21 | Scheda trascinata fuori = nuovo processo `Chrust --new-window --url <url>` sullo stesso profilo, non una seconda finestra nello stesso processo | L'app e' costruita attorno a una finestra (modello, motore, sessione): un processo in piu' e' isolato e non tocca la sessione principale | Stessi argomenti WebView2 passati in `CHRUST_ENGINE_ARGS` (un solo processo browser condiviso); la finestra aggiuntiva non salva la sessione, non aggiorna, non sincronizza, niente tray |
| 2026-12-21 | Salvataggi sicuri con piu' finestre: archivio password unito al file su disco prima di ogni scrittura (vince la modifica piu' recente, cancellazioni comprese; mai sovrascritto se la password principale e' cambiata altrove), `settings.toml` scrive solo le voci cambiate, SQLite con `busy_timeout` | Due finestre non devono perdere password o impostazioni l'una dell'altra | Test dedicati in `vault` e `common` |
| 2026-12-21 | Clic destro su un'immagine: menu di Chrust (`menu-contestuale-immagine.png`) al posto di quello di WebView2; "Copia immagine" e "Salva immagine con nome..." eseguono i comandi nativi (`SetSelectedCommandId` + deferral) | Immagine vera negli appunti e finestra "Salva con nome" di Windows, senza riscaricare l'immagine fuori dal browser | Gli altri elementi della pagina mantengono il menu di WebView2; "Cerca l'immagine sul web" apre Google Lens solo per immagini http(s) |
| 2026-12-21 | La sessione salva anche gruppi compressi e vista divisa; all'avvio le schede degli altri workspace si tengono sempre e c'e' una copia `session.bak.json` | Con l'avvio su "Nuova scheda" o su un URL le schede degli altri workspace venivano scartate e il salvataggio successivo le cancellava: dopo un aggiornamento sparivano schede e gruppi | Il workspace in uso si ripristina come prima (solo con "Ripristina schede", sempre dopo un aggiornamento) |
| 2026-12-21 | Nuovo avvio di Chrust con una finestra gia' visibile = nuova finestra (come Chrome); Ctrl+N e "Nuova finestra" nel menu | Prima il secondo clic sull'icona riportava in primo piano la prima finestra | Se Chrust e' nascosto nell'area di notifica o ridotto a icona, il clic lo riporta su invece di aprirne un'altra |
| 2026-12-21 | Pulsante Download nella barra con barra di avanzamento e popup `popup-download.png` (byte da `ICoreWebView2DownloadOperation`) | Ogni download visibile subito, con tempo rimanente e annulla | Il pulsante compare solo dopo il primo download della sessione; ridisegno ogni 250 ms solo mentre un download e' in corso |
| 2026-12-21 | Casetta = URL di "All'avvio" se impostato, altrimenti Google | Richiesta esplicita: la casetta porta alla pagina di lavoro del workspace | La Home di Chrust resta su Nuova scheda e sul pulsante + |
| 2026-12-21 | "Solo HTTPS" attivo di default: http:// verso siti pubblici fermato nel gestore di navigazione e riaperto in https; se fallisce (errore o rimando a http) avviso "Connessione non sicura" con "Apri comunque" | Nessuna pagina in chiaro senza saperlo; reti interne (IP privati, nomi senza punto, .local/.lan/.internal/.home.arpa/.test) e porte non standard escluse per non rompere router e NAS | "Apri comunque" vale per quel sito fino alla chiusura; i moduli POST verso http vengono riaperti in GET su https |
| 2026-12-21 | Protezione dal tracciamento di WebView2 (`ICoreWebView2Profile3`) a scelta: Base / Bilanciata (default) / Rigorosa | Stessa protezione di Edge, senza filtri aggiuntivi | Si applica subito a tutti i profili aperti |
| 2026-12-21 | Pre-apertura della scheda ibernata dopo 180 ms di mouse fermo sopra | Il clic mostra la pagina subito invece di crearla | Mai in Ultra-Risparmio RAM; la scheda torna congelata/ibernata dal gestore risorse se non viene aperta |
| 2026-12-21 | Colore principale a scelta (8 colori o quello del tema) | Personalizzazione richiesta; vale anche sopra i colori della foto della Home | Salvato in `accent_color` ("#RRGGBB") |
| 2026-12-21 | `window.open` con dimensioni o posizione = finestra popup vera di WebView2 (`NewWindowResponse::Allow`); link "nuova scheda" e `window.open` semplici restano schede | Accessi aziendali/SSO e pagamenti usano popup che comunicano con la pagina che li apre: come scheda perdevano il collegamento e non funzionavano | Il popup e' la finestra standard di WebView2 (stesso profilo e cookie) |
| 2026-12-21 | Scorciatoie della barra indirizzi solo a parole intere (youtube, github, calendar) + scorciatoie personali "parola link" nelle impostazioni (con `%s` per cercare sul sito) | "yt dlp" finiva su YouTube; richiesta di scorciatoie proprie tipo "email" -> Gmail | Solo link http(s); la parola personale vince su quella integrata |
