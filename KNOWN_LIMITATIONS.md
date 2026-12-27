# KNOWN_LIMITATIONS.md

- Estensioni del Chrome Web Store non supportate (sostituite da funzioni native + userscript).
- Chrome Sync ufficiale non disponibile per browser terzi (sostituito dal Sync cifrato su Drive).
- Google Keep senza API pubblica (pannello web temporaneo).
- Password e cookie di Chrome non decifrabili direttamente (import tramite CSV).
- EcoQoS/priorità ridotta sui renderer sospesi e `EmptyWorkingSet`: non applicati, perché WebView2 non permette di associare in modo affidabile un renderer a una scheda; la riduzione RAM si basa su `TrySuspend` + `MemoryUsageTargetLevel=Low` e sulla distruzione della WebView (ibernazione).
- RAM e CPU "per scheda" nel Monitor sono stime (RAM totale WebView2 divisa per le schede vive); la CPU mostrata è quella della shell.
- Le schede ibernate ripristinano immagine, scorrimento, campi e indirizzi indietro/avanti (vedi "Ibernazione invisibile"); le pagine indietro/avanti vengono ricaricate, non riprese dalla memoria.
- Il prompt dei permessi (camera/microfono/...) è quello nativo di WebView2, non un overlay egui; dalla v1.5.0 i `window.open` con dimensioni o posizione sono popup veri, quelli semplici restano schede.


## Fase 3
- Il blocco pubblicità esclude solo le web-app sensibili di Google Workspace/Auth (`accounts.google.com`, `mail.google.com`, `docs.google.com`, `drive.google.com`, `meet.google.com`, `calendar.google.com`, `contacts.google.com`, `keep.google.com`) per non rompere editor e chiamate, mentre resta **attivo su YouTube (`youtube.com`) e Google Search (`www.google.com`)**.
- Aggiornamento automatico delle liste filtro non ancora attivo (liste incluse nell'eseguibile).
- Dark mode "Force" è un'inversione CSS: immagini/video sono ri-invertiti ma alcune pagine possono avere resa imperfetta.
- Cosmetic filtering generico non applicato su host IP/localhost (limite della libreria `adblock`).
- Cambiando workspace le WebView del precedente vengono chiuse, tranne una per profilo che conserva i cookie di sessione (vedi "Identita' per scheda").
- Userscript `@run-at document-start`: `document.documentElement` può non esistere ancora (come negli altri gestori di userscript).

## Fase 4
- L'archivio password si blocca per inattivita (15 min), quando si blocca la sessione di Windows e anche a finestra nascosta.
- I parametri Argon2 usano sempre il profilo Eco (64 MiB, t=3) indipendentemente dall'hardware.
- Le credenziali in attesa di salvataggio restano in memoria al massimo 3 minuti. L'azzeramento della memoria e' al meglio: i campi di testo e i passaggi intermedi possono conservarne copie.
- Lo zoom per sito si applica alla creazione della WebView; navigando verso un altro host nella stessa scheda resta lo zoom della scheda.
- L'import da Chrome/Edge legge solo preferiti e cronologia dei profili locali; le password richiedono l'export CSV.
- Gli appunti: una password copiata chiede a Windows di restare fuori dalla cronologia (Win+V) e dagli appunti cloud, e sparisce dopo 30 s; un programma che ignora la richiesta puo' comunque leggerla, e la pulizia non avviene se l'app si chiude prima.
- `vault.key` e protetta con DPAPI senza entropia aggiuntiva: un processo dello stesso utente puo ottenere la chiave. Windows Hello e un controllo applicativo, non una barriera contro codice dello stesso utente.
- Sovrascrittura del CSV importato non efficace su SSD o file system con journaling.
- Google: l'accesso normale (accounts.google.com) non richiede configurazione. Solo il Sync cifrato su Drive e le API avanzate richiedono un Client ID OAuth proprio (procedura nella pagina "Account Google"); con app in "Test" i token scadono dopo 7 giorni.
- Notifiche di sistema: usano il fumetto dell'icona nell'area di notifica (Windows le mostra come toast con il nome "Chrust"), non le API toast WinRT: niente pulsanti di risposta rapida e niente immagine del mittente. Se "Non disturbare" e' attivo finiscono solo nel Centro notifiche.
- Sync: i userscript non sono ancora inclusi nel bundle; le impostazioni remote si applicano al riavvio; la cronologia sincronizzata e limitata a 90 giorni.
- Keep non ha API pubbliche per account personali: si apre keep.google.com in una scheda normale.
- Jump list della barra delle applicazioni non implementata (richiede IPropertyStore/PROPVARIANT); "Nuova scheda" resta disponibile da riga di comando e dal menu.
- Dopo l'aggiornamento dell'exe installato l'istanza in esecuzione va riavviata a mano.

## Misure della release (Windows 11, 14 thread, 31 GB RAM, Intel integrata)
- Eseguibile: 23,2 MB (target < 40 MB). Nessuna DLL del runtime C/C++ importata (CRT statico).
- RAM della sola shell (private bytes, nuova scheda): circa 77 MB (target < 80 MB). Ottenuta con il renderer `glow` di eframe; con `wgpu` erano circa 420 MB.
- CPU a riposo: 0,05 % (target < 0,5 %).
- Avvio fino alla finestra visibile: 2,1-2,7 s (target < 1,5 s, non raggiunto). Circa 0,8 s passano prima di `main` (caricamento dell'exe e scansione antivirus aziendale), circa 0,7 s per finestra e contesto GL, il resto per WebView2 e il ripristino della sessione.
- Riduzione RAM con 20 schede (16 ibernate, 4 protette perche visibile/audio/modulo modificato): 41 % (target 60 %, non raggiunto): il processo browser, GPU e rete di WebView2 resta condiviso e pesa circa 800 MB.
- Contenuti DRM: dipendono da WebView2; non verificati su Netflix, Spotify e Prime Video in questo ambiente.
- L'exe non e firmato: SmartScreen puo mostrare "Windows ha protetto il PC" al primo avvio (Ulteriori informazioni, Esegui comunque).
- Password e cookie di Chrome non sono decifrabili direttamente: import via CSV, login ai siti da rifare una volta.
## Redesign UI
- Il popup tracker mostra totale pagina/sessione (non le categorie Pubblicitari/Analisi/Social/Fingerprinting: l'engine non le distingue).
- Non replicati perche senza funzione reale (Nuova finestra esiste dalla v1.4.0): incognito, Estensioni, Navigazione ospite, scorrimento sincronizzato. Il dialogo "Chiudere la finestra?" non c'e': la X nasconde nell'area di notifica (o chiude se l'opzione e' spenta) e le schede vengono sempre ripristinate.
- Verifica visiva fatta sulle due immagini panoramiche e sui popover del selftest; i 60 PNG di `ui_spec\` non sono stati confrontati uno a uno.
- L'installazione utente in `%LOCALAPPDATA%\Programs\Chrust` non era presente: non reinstallata.
## v1.1.0
- Cambio cartella download: effettivo per le schede create dopo la modifica.
- Con finestre molto strette (< ~750 px logici con pannello destro aperto) Impostazioni e pagine native vanno a capo/compattano i controlli.
- Google Autocomplete invia il testo digitato a suggestqueries.google.com: disattivabile in Impostazioni > Privacy.
- I PNG di `ui_spec\` non sono stati confrontati uno a uno per le nuove pagine (Home, Impostazioni): ispezione visiva sugli screenshot del selftest.
## v1.2.0
- Il limite dei processi renderer (`--renderer-process-limit`, anche Ultra) vale dal prossimo avvio: l'ambiente WebView2 e' condiviso e gli argomenti si applicano solo al primo creato.
- Le mail non lette compaiono solo dopo aver aperto almeno una scheda Gmail (feed atom same-origin); il formato del feed puo' cambiare.
- Nome/email Google sono estratti dal DOM (aria-label dell'account): se Google cambia markup resta "Account Google attivo".
- Il trim per-renderer (`EmptyWorkingSet`) e' euristico: associa i renderer agli host dei frame delle schede nascoste.
- Il menu contestuale scheda in fondo alla sidebar puo' toccare il bordo inferiore della finestra a 900 px di altezza.
## v1.2.1 (audit)
- Accessibilita': AccessKit attivo (feature `accesskit` di eframe), si accende solo quando uno screen reader interroga la finestra. Pulsanti, interruttori, schede, menu e scelte disegnati a mano hanno un nome (`ui::a11y`); i contenuti delle pagine web sono esposti da WebView2 stesso. Non verificato con NVDA/Assistente vocale reali, solo tramite l'albero AccessKit nei test.
- Filtro `WebResourceRequested("*")`: costo misurato a ogni selftest (`request_filter_cost_measured`: numero di richieste, media e massimo in microsecondi, soglia media < 1 ms).
- "Riprova" su un download fallito richiede di nuovo l'URL dalla scheda attiva: se l'URL non e' un allegato la pagina viene aperta invece di essere scaricata; `blob:`/`data:` non sono ripetibili.
- L'exe non e' firmato (nessun certificato di firma del codice disponibile): SmartScreen di Windows puo' avvisare al primo avvio.
- `cargo audit` (556 crate): nessuna vulnerabilita' nota; 3 avvisi "non mantenuto" (`zbus_names`, `zvariant`, `zvariant_derive`) su dipendenze solo Linux, non compilate per Windows.
## v1.2.3
- Contrasto: garantito 4,5:1 per i testi dei preset; i bordi decorativi e il testo dei controlli disabilitati restano piu' tenui (esenti WCAG). Con il tema "Personalizzato" i colori sono scelti dall'utente e il contrasto non e' garantito; testo sopra gli sfondi fotografici della Home dipende dall'immagine.
- RAM: con 20 schede la memoria scende del 57% (1492 -> 637 MB); il resto e' il processo browser/rete di WebView2 condiviso, non riducibile da Chrust senza togliere protezioni (isolamento dei siti, SmartScreen).
- Ritaglio sotto i popup: rettangolare, quindi agli angoli arrotondati dei popup si vede per qualche pixel lo sfondo della finestra invece della pagina.
- "Salva con nome": i file scaricati senza estensione non hanno filtro di tipo (solo "Tutti i file").

## v1.3.0
- L'eseguibile non ha firma Authenticode (SmartScreen puo' avvisare al primo avvio). L'autenticita' degli aggiornamenti e' garantita dalla firma Ed25519: vedi "Aggiornamenti firmati".
- Il selftest verifica controllo, popup, download, SHA-256 e firma; la sostituzione reale dell'exe, il riavvio e il ripristino li prova `scripts/prova_aggiornamento.py` in un'installazione temporanea.
- Le copie con versione precedente alla 1.3.0 non hanno l'aggiornamento automatico: vanno aggiornate una volta a mano con `Chrust-Setup.exe`.
- Se Chrust e' installato in una cartella senza permessi di scrittura, l'aggiornamento fallisce con un messaggio (l'installazione standard e' in `%LOCALAPPDATA%\Programs\Chrust`, scrivibile).

## v1.4.0
- Una scheda trascinata fuori apre una finestra aggiuntiva (processo separato sullo stesso profilo): la pagina viene ricaricata, non spostata col suo stato (moduli compilati, posizione nei video). "Esci" chiude solo la finestra da cui lo scegli.
- Le impostazioni cambiate in una finestra arrivano nelle altre al loro prossimo avvio (nessuna finestra annulla pero' le modifiche dell'altra). Schede, gruppi e workspace invece si aggiornano subito ovunque.
- Vista divisa: tutti i riquadri seguono la stessa direzione (affiancati o uno sopra l'altro), niente griglie miste.
- La barra del titolo nativa vale per la zona libera della barra in alto; non c'e' il menu "Snap Layouts" di Windows 11 al passaggio sul pulsante Ingrandisci.
- I colori dalla foto si calcolano quando la Home carica la foto la prima volta; poi restano in cache.
- Menu del clic destro di Chrust solo sulle immagini: testo, link e pagina usano ancora il menu di WebView2. Le voci "Descrivi l'immagine con l'IA" e "Ispeziona" del mockup non ci sono (manca un servizio IA; gli strumenti per sviluppatori restano dal menu principale).
- "Solo HTTPS": un modulo inviato (POST) verso un sito http pubblico viene riaperto in https senza i dati inviati; le porte non standard (es. :8080) restano in http.
- La pre-apertura al passaggio del mouse esegue per un attimo la pagina ripristinata anche se poi non la apri.
- Il selftest automatico non prova l'avviso "Connessione non sicura": dopo la simulazione d'aggiornamento il test non riceve sempre altri fotogrammi, quindi termina col controllo della protezione dal tracciamento. L'avviso NON e' stato verificato a schermo nell'app reale e "Apri comunque" non e' provato fino in fondo: sono coperte solo la logica degli indirizzi (test unitari) e, in un giro precedente del selftest, l'attivazione dell'avviso. Per provarlo a mano c'e' la variabile `CHRUST_HTTPS_TEST_PORT`.
- Le finestre popup vere (window.open con dimensioni) sono finestre di WebView2: senza barra di Chrust, adblock e scorciatoie.

## Aggiornamenti firmati
- **Gli aggiornamenti dipendono dalla chiave privata dell'autore**: la pubblica e' in `crates/app/assets/update_key.pub` dalla 1.6.0. Se la privata o la sua password si perdono, le copie installate non accettano piu' aggiornamenti e vanno reinstallate a mano.
- Le copie fino alla 1.5.0 non conoscono la firma: il primo passaggio a una versione nuova usa ancora solo HTTPS e SHA-256.
- La firma garantisce che il file l'hai approvato tu, non che il sorgente sia sano. La bozza su GitHub nasce senza eseguibili: si compila e si firma in locale. Le note di versione mostrate nel popup non sono firmate.
- Se il PC si spegne nell'istante tra le due rinomine dell'eseguibile, `Chrust.exe` puo' mancare: basta rinominare `Chrust.exe.old`.
- La copia dei dati comprende database, impostazioni, tema, sessione, archivio password e filtri personali, non i profili WebView2 (cookie e cache), che nessuna versione di Chrust modifica.
- Una versione che si avvia bene e si guasta dopo i primi 8 secondi non viene annullata.
- Modalita' sicura: tre chiusure forzate entro 8 secondi dall'avvio contano come avvii falliti. L'avviso "non risponde" arriva solo quando provi a usare la pagina bloccata (e' WebView2 ad accorgersene).
## Ibernazione invisibile
- Le pagine che ricostruiscono il contenuto dopo il caricamento (feed infiniti) possono non raggiungere lo stesso punto: Chrust ci prova per 2,5 secondi, poi mostra la pagina dov'e'.
- Campi in riquadri di altri siti (iframe), editor ricchi (`contenteditable`) e menu a scelta multipla non vengono salvati: quelle schede restano protette dall'ibernazione automatica.
- L'esclusione dei campi sensibili si basa su tipo, nome, etichetta e contenuto: un campo sensibile con un nome qualunque ("campo1") e un valore qualunque verrebbe salvato, cifrato, su questo PC.
- Se Chrust viene chiuso a forza, manca la fotografia delle pagine cambiate negli ultimi 5 secondi.
## Identita' per scheda
- Un'identita' si elimina con i suoi dati solo se ha una pagina aperta: e' WebView2 a cancellare il profilo. Chrust lo chiede invece di lasciare dati orfani.
- I file scaricati e le autorizzazioni date a Windows da un'identita' temporanea restano.
- Con poca RAM la pagina che conserva gli accessi di un workspace viene chiusa e i cookie di sessione si perdono, come prima.
## Macchina del tempo
- Le istantanee contengono indirizzi e titoli in chiaro, come la cronologia nello stesso database.
- Le pagine si ricaricano dal sito: se il contenuto e' cambiato, torna quello di oggi. Moduli compilati e accessi scaduti non tornano.
- Le istantanee le registra la finestra principale o, se e' chiusa, un'altra finestra aperta.
## Memoria personale
- L'archivio non e' cifrato: lo legge chi usa il tuo account Windows o un programma avviato da te.
- Le esclusioni si basano su un elenco e sul contenuto della pagina: un sito privato che non sembra tale (un portale interno con dominio pubblico) va escluso a mano.
- Le pagine che cambiano contenuto senza cambiare indirizzo vengono ricordate com'erano dopo i primi 8 secondi, al massimo una volta al giorno.
## Centro di comando
- Le frasi sono in italiano e seguono schemi fissi ("apri X in vista divisa nel workspace Y e poi ..."); un nome sbagliato non produce nulla.
- Con il cursore in un riquadro di un altro sito (editor incorporati) Ctrl+B e Ctrl+K vanno alla pagina anche se li' non si sta scrivendo.
## Regole automatiche
- Se un sito con identita' propria viene raggiunto con l'invio di un modulo (POST) da un'altra identita', si riapre senza i dati inviati.
- Tema scuro del sito e "non ibernare" decisi da una regola valgono fino alla chiusura di Chrust e non modificano le tue impostazioni.
- Il registro resta in memoria: si svuota alla chiusura. Le regole a orario scattano solo con Chrust aperto.
## Motore predittivo
- La misura riguarda una sequenza ripetuta su pagine di prova locali: con un uso irregolare prepara poco o nulla, e si mette in pausa se sbaglia spesso.
- Impara per sito, non per singola pagina: con due schede dello stesso sito ne prepara una sola. Le abitudini si cancellano con la cronologia.
## Sincronizzazione
- **Non provata con un account Google vero:** e' verificata contro un Google Drive finto che conserva davvero i file, anche con scritture troncate e accesso negato.
- Il secondo PC della prova automatica e' simulato con lo stesso codice di scambio, non e' una seconda finestra di Chrust.
- Drive non offre scritture condizionate: si confronta il contenuto prima e lo si rilegge dopo. Se due PC scrivono nello stesso istante, il secondo riunisce e riprova.
- Se due PC cambiano la stessa voce, vince la modifica piu' recente secondo l'orologio dei PC; l'altra resta nelle versioni precedenti.
- Le impostazioni della 1.5.0 e quelle nuove non si scambiano: aggiorna tutti i PC. Il PC aggiornato per ultimo prende le impostazioni degli altri. Segnalibri, cronologia, password e permessi restano compatibili.
- Sfondi scelti da un file, estensioni e pagine archiviate non si sincronizzano.
- Script oltre 1 MB restano sul PC.
- Versioni precedenti e ripristino si usano dalla finestra principale. Le versioni non contengono cronologia ne' schede aperte.
## Estensioni
- Solo cartelle scompattate con manifest 3. Nessun supporto al Chrome Web Store, nessun aggiornamento automatico: per aggiornare si ripete l'aggiunta con la versione nuova.
- **Non funzionano** `tabs.create`, `windows.create`, `action.openPopup` e `sidePanel.open`: un'estensione che ne ha bisogno puo' fermarsi, e i suoi comandi "apri in una nuova scheda" non aprono nulla.
- Appena installata, un'estensione puo' non agire sulla prima pagina ricaricata (visto con Vimium 1 volta su 3): ricarica di nuovo. Dopo il riavvio ha funzionato 3 volte su 3.
- Una scheda chiesta da un'estensione resta una pagina invisibile fino alla chiusura di Chrust e occupa memoria.
- La finestrella dell'estensione si apre in una scheda normale, quindi "la scheda attiva" per lei e' se stessa.
- **Non verificato:** se compaiono le notifiche e le voci nel menu contestuale delle estensioni, se partono le loro scorciatoie da tastiera.
- Chrust non controlla il codice delle estensioni. Non si sincronizzano tra PC.
- Il motore non avvisa un'estensione del clic sul suo pulsante (`action.onClicked`): quelle senza finestrella non fanno nulla. RustPass funziona perche' il riquadro e' di Chrust.

## Password da RustPass
- Dopo un aggiornamento di RustPass, o se si cancella il file scaricato da Chrust, il programma aperto resta quello di prima finche' non lo si chiude.
- Disinstallando Chrust, RustPass resta: si toglie dalle app di Windows. Disinstallando RustPass, la sua estensione resta in Chrust.
- Dal CSV non entrano codici a due fattori, cartelle, carte e documenti: l'anteprima lo dice e il file non viene proposto per l'eliminazione.
- Gli eseguibili non hanno una firma Authenticode: Windows puo' avvisare al primo avvio.
- Il consenso di RustPass vale per il percorso di `Chrust.exe`: un programma che gira con il tuo utente e controlla quel file, o il processo di Chrust, puo' chiedere le voci a vault sbloccato.
- Di RustPass si controlla l'utente di Windows, non il programma: a RustPass chiuso, un altro tuo programma potrebbe fingersi lui e proporre voci sue. Non riceve password.
- La porta non conta: su `localhost` e `127.0.0.1` applicazioni diverse vedono le stesse voci.
- La compilazione automatica riconosce i moduli da campi, pulsanti, titoli e indirizzo: nel dubbio non scrive, e resta il riquadro. Un'iscrizione senza nessun indizio (ne' `new-password`, ne' parole, ne' seconda password) puo' sembrare un accesso.
- Un sito riceve la password appena la pagina di accesso si apre, prima di Invio, come negli altri browser che compilano da soli: se il sito stesso e' compromesso, puo' leggerla.
- I moduli che mandano i dati a un dominio diverso non si compilano da soli.
- Dare una password conta come uso di RustPass e ne rimanda il blocco. Da sola Chrust la chiede solo in primo piano e dopo un nuovo gesto della persona.
- I moduli di accesso dentro un riquadro (iframe) o in un componente chiuso non si compilano.
- Dopo la compilazione qualche copia della password resta nella memoria di Chrust e del motore, non azzerata.

## Immagini delle pagine ibernate
- Un modulo con password o carta dentro un riquadro (iframe) di un altro sito non e' leggibile da Chrust: l'immagine viene esclusa solo se il riquadro sembra di pagamento. Una password in un riquadro di accesso esterno resta comunque coperta dai pallini.

## Siti come app
- **Non verificato a mano:** l'aspetto del collegamento nel menu Start vero e sulla barra delle applicazioni, e la comparsa delle notifiche a nome dell'app. La prova automatica usa una cartella Start di prova e apre davvero i file `.lnk`.
- Un'app ha una pagina sola: i collegamenti interni che chiedono una scheda nuova aprono un'altra finestra della stessa app.
- Il riconoscimento delle pagine di accesso (che restano nell'app) si basa su parole nell'indirizzo: un accesso insolito puo' aprirsi nella finestra principale. In quel caso apri prima il sito con la sua identita' in Chrust ed entra da li'.
- Nella finestra di un'app non ci sono palette, archivio password da sbloccare, estensioni da gestire: si usano dalla finestra principale.
- Se cambi un'impostazione che richiede il riavvio (accelerazione, estensioni) mentre un'app e' aperta, vale solo dopo aver chiuso anche le app.
- Le app non si sincronizzano tra PC. Se l'icona non si puo' leggere dal sito, si usa quella di Chrust.

## Archivio e lettura
- La copia contiene cio' che la pagina ha gia' caricato: immagini che compaiono solo scorrendo e video possono mancare. Scorri la pagina prima di salvarla.
- Copia massima 96 MB. Le copie e il loro testo restano in chiaro sul disco, come i file scaricati: per una pagina riservata valuta se salvarla.
- Il testo da leggere si sceglie con regole semplici (articolo, contenuto principale, blocco con piu' testo): su alcuni siti puo' comprendere menu o saltare parti. Immagini, tabelle complesse e link non compaiono nella lettura; ci sono nella copia completa.
- Il confronto e' tra i testi, un paragrafo alla volta: non segnala immagini o aspetto cambiati.
- Le pagine archiviate non si sincronizzano e non entrano nella copia automatica prima di un aggiornamento (restano pero' dove sono).
- Cancellare la cronologia non tocca l'archivio: le pagine salvate si eliminano da `chrust://archive`.

## Progetti
- I progetti non si sincronizzano tra PC.
- Rinominare dal menu del gruppo un gruppo che appartiene a un progetto lo stacca dal progetto: per rinominarlo usa `chrust://projects`.
- Le note modificate in Obsidian non tornano in Chrust: l'esportazione va in un verso solo.
- L'esportazione contiene il testo delle pagine archiviate, non la copia completa ne' le immagini; i file scaricati sono collegamenti alla loro posizione, non copie.
- **Non verificato:** l'apertura della cartella dentro Obsidian, che non e' installato su questo PC. Il formato (titoli, collegamenti `[[...]]`, evidenziazioni `==...==`) segue la sua documentazione.

## Registratore di azioni
- Solo la pagina principale: niente azioni dentro riquadri (iframe) di altri siti, trascinamenti, caricamento di file o menu che si aprono solo passando il mouse.
- Un pulsante che invia o elimina senza dirlo (per esempio solo un'icona senza nome) puo' non essere riconosciuto: aggiungi tu "Chiedi conferma" nel passaggio.
- Se un collegamento apre un'altra scheda, la procedura va in pausa: registra il sito in una scheda sola.
- Il riconoscimento di pagamenti e controlli anti-robot si basa sui segni piu' comuni: resta attento a cio' che confermi.
- Alcuni siti vietano l'automazione nelle loro condizioni d'uso: valuta tu dove usarla.
- **Non verificato:** siti veri. La prova usa due pagine locali che imitano un modulo d'ordine.

## Scudo anti-truffa
- Riconosce i nomi, non il contenuto: una copia perfetta su un dominio che non somiglia a nessuno dei tuoi non viene coperta (resta l'avviso della prima volta e SmartScreen).
- Un'imitazione viene coperta appena si apre, anche se non chiede ancora una password: su quel sito puoi sempre scegliere "Ho controllato".
- Le finestrelle aperte da un sito (popup di accesso) non hanno la barra di Chrust e non vengono coperte; ci pensa SmartScreen.
- "Prima volta" si basa sulla cronologia: con meno di 30 pagine in cronologia, o dopo averla cancellata, l'avviso e' meno preciso.
- I falsi allarmi noti del set di prova sono `titter.com` e `revolt.tv`: basta approvarli una volta.

## Siti usa e getta
- Un sito a tempo non condivide gli accessi con gli altri: "Accedi con Google" va rifatto dentro quel sito.
- Se da una scheda usa e getta segui un collegamento verso un altro sito, anche quello resta in quell'identita' e non ritrova i tuoi accessi: aprilo in una scheda nuova.
- La pulizia del profilo comune conosce gli indirizzi presenti in cronologia: se l'hai cancellata, dati di sottodomini mai piu' visitati possono restare. La durata scelta dopo elimina invece tutto.
- I dati di un tracker salvati visitando altri siti non si toccano: appartengono a quei siti.
- Le durate valgono solo su questo PC e non si sincronizzano. Le scadenze si controllano mentre Chrust e' aperto.

## Centro multimediale
- Un sito che suona senza un elemento audio o video (giochi, sintetizzatori) o dentro un riquadro di un altro sito si puo' solo silenziare: pausa e volume non lo raggiungono.
- Il mini-player c'e' solo dove il sito lo permette; i video protetti possono rifiutarlo. Chrust non lo forza.
- La chiamata si riconosce quando una scheda di Chrust usa microfono o fotocamera: le chiamate di altri programmi non contano.
- **Non verificato:** una chiamata vera (la prova simula l'avviso di microfono in uso) e siti video veri.

## Autodiagnosi
- Le copie buone nascono dopo il primo avvio riuscito con questa versione: prima di allora un file rovinato riparte dai valori iniziali.
- Se il database e' rovinato, cio' che era nelle pagine danneggiate e non nella copia va perso; il file originale resta in `backup\\riparazioni`.
- Con un'app (funzione 12) aperta prima di Chrust le riparazioni si rimandano: i file sono in uso.
- Le estensioni, gli script e le pagine archiviate non vengono controllati uno per uno.
- `backup\\riparazioni` non si svuota da sola: contiene i tuoi file originali.

## Finestre condivise
- La stessa scheda aperta in due finestre e' caricata due volte: una pagina gia' a schermo non salta altrove se navighi dall'altra finestra; il nuovo indirizzo vale quando la riapri.
- Scheda in uso, vista divisa, pagine vuote e Impostazioni restano di ciascuna finestra.
- Se la finestra principale si chiude e ne resta aperta un'altra, area di notifica, aggiornamenti e sincronizzazione si fermano fino al prossimo avvio di Chrust. Le schede no.
- Una finestra della 1.6.0 rimasta aperta durante l'aggiornamento non vede le schede condivise: va chiusa e riaperta.

## Claude
- Serve Claude Code installato, con un account Claude: Chrust lo avvia e non vede le credenziali. L'uso conta nei limiti del piano.
- Il testo delle pagine che Claude legge viene inviato ad Anthropic. Per questo ogni sito va consentito, anche quelli interni di lavoro: verifica che le regole della tua azienda lo permettano. Dei siti non consentiti Claude non riceve nemmeno il nome; vede i nomi di workspace e gruppi.
- Claude legge il testo, non le immagini: grafici, mappe, video, documenti PDF e riquadri di altri siti (iframe) non li vede. Niente caricamento di file, trascinamento o menu al passaggio del mouse.
- I pulsanti che inviano o cancellano si riconoscono dal tipo e dalla scritta (italiano e inglese). Un pulsante con sola icona e senza nome chiede comunque conferma. I gestori aggiunti dal sito via script non si vedono: un pulsante con una scritta innocua puo' fare altro.
- Le istruzioni nascoste in una pagina possono confondere il modello: per questo permessi e conferme li chiede Chrust, non Claude. Leggi sempre che cosa stai confermando.
- Portare su un sito cio' che Claude ha letto in un altro si chiede ogni volta, o una volta per conversazione. Dal telefono serve un consenso per ogni sito di destinazione. Resta possibile che un sito con piu' utenti (posta, documenti) porti dati da un account all'altro dello stesso sito.
- Durante un'azione di Claude la scheda non puo' passare a siti non consentiti: un accesso che rimanda a un altro sito si ferma finche' non lo consenti.
- Tra il controllo di un pulsante e il clic passano pochi millisecondi in cui la pagina puo' spostare un riquadro di un altro sito sotto il puntatore.
- **App Claude e Claude Code:** Chrust si puo' comandare solo da programmi su questo PC. Da claude.ai nel browser e dalle sessioni cloud no: servirebbe esporre Chrust su Internet. L'estensione Claude in Chrome comanda Chrome, Edge e simili, non Chrust: WebView2 non ha le funzioni che le servono (schede e pannello laterale). In VS Code vale l'estensione Claude Code.
- Dopo "Collega" l'app Claude va chiusa del tutto e riaperta. Anche Claude chiede il permesso di usare gli strumenti di Chrust: e' una domanda sua, si puo' rispondere "consenti sempre". Le domande di Chrust restano.
- Con il collegamento acceso Chrust rimette la sua voce a ogni avvio: per toglierla usa "Scollega". Se disinstalli Chrust con Claude aperto, il file del programma puo' restare finche' Claude non si chiude.
- **Non verificato dal vivo:** la chat dell'app Claude e l'apertura automatica di Chrust installato. Il ponte e' provato con Claude Code 2.1.358 vero.
- Dal telefono: il PC deve restare acceso e sbloccato, con Chrust e il terminale di Claude Code aperti. Le conferme si danno nell'app Claude.
- Le regole della documentazione di Anthropic permettono di usare il proprio Claude Code con il proprio abbonamento; un prodotto offerto ad altri deve usare una chiave API. Prima di pubblicizzare la funzione ad altri utenti conviene chiederlo ad Anthropic.

## Revisione di sicurezza del 23 dicembre 2026
- Le protezioni (Solo HTTPS, scudo, blocco pubblicita', aggiornamenti, blocco dell'archivio) valgono PC per PC: non si sincronizzano piu'.
- Script e stili personali arrivati da un altro PC restano spenti finche' non li accendi qui. Una regola che sposta i download in una cartella mai usata su questo PC va aperta e salvata da qui.
- Dalla sincronizzazione entrano solo indirizzi http e https: i segnalibri a file locali non viaggiano.
- Le finestre che una pagina apre senza un tuo clic sono bloccate; un avviso permette di aprirle o di consentirle a quel sito.
- Un sito con il certificato non valido resta senza lucchetto e senza password fino al riavvio di Chrust, anche se nel frattempo lo sistema.
- "Trova nella pagina": quando c'e' una corrispondenza la pagina puo' leggere il testo selezionato.
- `backup\riparazioni` si ripulisce delle voci eliminate solo se il file rovinato si riesce ad aprire.
- `CHRUST_DATA_DIR` e `CHRUST_ENGINE_ARGS` restano letti dall'ambiente: chi puo' impostarli esegue gia' programmi come te.
