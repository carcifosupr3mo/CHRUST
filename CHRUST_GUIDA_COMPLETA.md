# Chrust — la guida completa

Versione **1.10.1** · aggiornata al 1 gennaio 2027

## Indice
1. [Che cos'è](#1-che-cosè)
2. [Installarlo, aggiornarlo, rimuoverlo](#2-installarlo-aggiornarlo-rimuoverlo)
3. [Come è fatta la finestra](#3-come-è-fatta-la-finestra)
4. [Schede, gruppi, workspace, finestre](#4-schede-gruppi-workspace-finestre)
5. [Barra degli indirizzi](#5-barra-degli-indirizzi)
6. [Sicurezza e privacy](#6-sicurezza-e-privacy)
7. [Password](#7-password)
8. [Download, immagini, popup](#8-download-immagini-popup)
9. [RAM e prestazioni](#9-ram-e-prestazioni)
10. [Personalizzazione](#10-personalizzazione)
11. [Google e sincronizzazione](#11-google-e-sincronizzazione)
12. [Scorciatoie da tastiera](#12-scorciatoie-da-tastiera)
13. [Tutte le impostazioni](#13-tutte-le-impostazioni)
14. [Problemi comuni](#14-problemi-comuni)
15. [Com'è costruito](#15-comè-costruito)
16. [Sviluppo e pubblicazione](#16-sviluppo-e-pubblicazione)
17. [Storia del progetto](#17-storia-del-progetto)
18. [Cosa è verificato e cosa no](#18-cosa-è-verificato-e-cosa-no)
19. [Limiti noti](#19-limiti-noti)

---

## 1. Che cos'è

Chrust è un browser per Windows 10 e 11 (64 bit) scritto in Rust.

- **Le pagine web** sono mostrate da WebView2, il motore di Microsoft Edge. I siti funzionano quindi come in Chrome o Edge.
- **L'interfaccia** (barre, schede, menu, impostazioni) è nativa, disegnata con egui.
- **L'obiettivo** è consumare meno RAM, restare personalizzabile e proteggere chi naviga.

Il codice è su https://github.com/carcifosupr3mo/CHRUST.

## 2. Installarlo, aggiornarlo, rimuoverlo

### Installazione
1. Scarica `Chrust-Setup.exe` dall'[ultima release](https://github.com/carcifosupr3mo/CHRUST/releases/latest) e avvialo.
2. Windows può mostrare "Windows ha protetto il PC", perché l'eseguibile non è firmato. Premi **Ulteriori informazioni** e poi **Esegui comunque**.
3. Chrust chiede se installarsi:
   - **Sì:** si copia in `%LOCALAPPDATA%\Programs\Chrust`, crea i collegamenti e si registra tra i browser, senza permessi di amministratore.
   - **No:** lo usi senza installarlo.

### Aggiornamento automatico
Chrust controlla all'avvio e ogni 6 ore. Quando c'è una versione nuova mostra "Aggiornamento disponibile". Con **Aggiorna ora**:
1. controlla la firma dell'autore: senza una firma valida non scarica nulla;
2. scarica il file, con la barra di avanzamento, e ne verifica l'impronta SHA-256;
3. copia database e impostazioni, sostituisce il programma e riavvia;
4. riapre schede, gruppi e vista divisa com'erano.

**Se la nuova versione non parte**, la precedente riprende il suo posto da sola, con i dati e le schede di prima, e ti dice cosa è successo. Quella versione non viene più proposta automaticamente.

I due comportamenti si spengono in Impostazioni → Generale → Aggiornamenti. La verifica della firma no.

### Rimozione
Da "App installate" di Windows, oppure con `Chrust.exe --uninstall`. Ti viene chiesto se cancellare anche i tuoi dati.

### Opzioni da riga di comando

| Opzione | Effetto |
|---|---|
| `--portable` | non propone l'installazione |
| `--install` | installa senza domande |
| `--uninstall --silent` | rimuove senza domande, conservando i dati |
| `--new-window --url <indirizzo>` | apre una finestra aggiuntiva |
| `--open <indirizzo>` | usata da Windows per i collegamenti: ciò che segue è solo un indirizzo |
| `--safe-mode` | parte senza script, stili personali, regole ed estensioni |

### Dove stanno i dati
In `%LOCALAPPDATA%\Chrust`: impostazioni (`settings.toml`), tema (`theme.toml`), sessione, cronologia, segnalibri e istantanee (`Chrust.db`), memoria personale (`memoria.db`, se accesa), archivio password, immagini cifrate delle schede (`thumbnails`), copie di sicurezza (`backup`), sfondi e log.

## 3. Come è fatta la finestra

- **Striscia in alto:** workspace (e gruppi, quando la barra laterale è nascosta).
- **Barra strumenti:** indietro, avanti, ricarica, casetta, panoramica schede, **+**, indirizzo, download, vista divisa, estensioni, impostazioni, profilo, Claude, menu.
- **Barra laterale:** schede divise per gruppi, con RAM usata e profilo in basso.
- **Area centrale:** la pagina, o più pagine in vista divisa.
- **Pannello destro:** Google, azioni rapide sulla pagina e appunti.

**La casetta** apre l'indirizzo impostato in "All'avvio" per quel workspace; se non c'è, apre Google.

## 4. Schede, gruppi, workspace, finestre

### Schede
Puoi aprirle, chiuderle, riaprirle (fino a 25), duplicarle, fissarle, silenziarle, rinominarle, trascinarle e ibernarle a mano. Il clic destro apre il menu della scheda.

### Gruppi
Gruppi colorati in stile Chrome, comprimibili. Si gestiscono dal clic destro. Dai un nome a un gruppo (anche alla sezione "Schede") e i suoi siti restano salvati: **Chiudi gruppo** lo lascia nella barra con il solo contorno, un clic lo riapre. **Elimina gruppo** lo toglie davvero.

### Workspace
Sono ambienti separati, per esempio "Personale" e "Lavoro". Ognuno ha:
- schede proprie;
- cookie e accessi propri;
- pagina di avvio, Home, ricerca e colori propri.

Puoi rinominarli, cambiare icona e colore, riordinarli, ibernarli o cancellarne i cookie.

### Identità: più account dello stesso sito
Un'identità è un insieme di accessi separato, con un nome e un colore, che dai alla singola scheda. Per esempio due Gmail aperte fianco a fianco nella stessa finestra.

- **Creale** in Impostazioni → Workspace → Identità.
- **Usale** dal clic destro sulla scheda: "Riapri come..." cambia account a quella scheda, "Affianca come..." apre la stessa pagina accanto con un altro account.
- La scheda porta la linea del colore dell'identità; i collegamenti che apri da lì restano nella stessa identità.
- **Identità temporanea:** non lascia cronologia, sessione né accessi, e sparisce chiudendo la sua ultima scheda. I file che scarichi restano.

### Regole automatiche
Nel menu principale. Una regola dice: **quando** succede qualcosa, **se** valgono le condizioni, **allora** Chrust agisce. Per esempio: "i siti di lavoro si aprono sempre con l'identità Lavoro".

- **Quando:** si apre un sito, a una certa ora, cambia il workspace, la RAM è poca, finisce un download.
- **Se:** workspace, fascia oraria, giorni.
- **Allora:** identità, workspace, silenzia, tema o sito scuro, vista divisa, non ibernare, iberna le inattive, sposta il download in una cartella.

Con **Prova senza agire** vedi quali regole scatterebbero per un indirizzo e perché. Ogni regola può stare in **modalità di prova**: scrive nel registro cosa farebbe, senza farlo. Nessuna regola può eseguire programmi, inviare dati, leggere password o abbassare le protezioni.

### Più finestre
Con **Ctrl+N**, con "Nuova finestra" nel menu, cliccando di nuovo l'icona di Chrust o trascinando una scheda fuori dalla finestra.

Tutte le finestre mostrano le stesse schede, gli stessi gruppi e gli stessi workspace: ciò che apri, chiudi o rinomini in una compare nelle altre. Chiudere una finestra non chiude le schede. Ogni finestra ha però la sua scheda in uso e la sua vista divisa.

### Vista divisa
Più pagine insieme, affiancate o una sopra l'altra, con divisori trascinabili. **Ctrl+Maiusc+S**.

### Macchina del tempo
Nel menu principale. Chrust ricorda com'erano finestre, workspace, schede e gruppi, e ti fa tornare a un momento passato: tutto, un workspace o una sola scheda.

- Se chiudi molte schede di fila compare una barra con **Riaprile tutte**.
- Ogni ripristino si può annullare.
- Funziona anche dopo un riavvio. Le schede temporanee non vengono mai registrate.

### Memoria personale
Ritrova una pagina ricordando solo di cosa parlava, per esempio "ricetta lievito madre". È **spenta** finché non la accendi dalla sua pagina nel menu.

- Conserva sul PC il testo delle pagine che leggi per almeno 8 secondi. Niente viene inviato altrove.
- Non entrano mai schede temporanee, pagine con password o pagamenti, posta, chat, banche e i siti che escludi tu.
- **L'archivio non è cifrato:** chi usa il tuo account Windows può leggerlo.
- Si cancella con la cronologia. Spazio e durata si scelgono dalla pagina.

### Sessione
Alla riapertura ritrovi le schede. Solo quella attiva viene caricata subito, le altre quando le apri.

## 5. Barra degli indirizzi

Scrivi un indirizzo o una ricerca. I suggerimenti arrivano da schede aperte, segnalibri e cronologia.

### Scorciatoie integrate (parola intera)

| Scrivi | Va su |
|---|---|
| `youtube` | YouTube |
| `gmail` | Gmail |
| `drive` | Google Drive |
| `calendar` | Google Calendar |
| `maps` | Google Maps |
| `github` | GitHub |

Da sola la parola apre il sito; con del testo dopo ci cerca dentro, per esempio `youtube gatti`.

### Le tue scorciatoie
In Impostazioni → Privacy → "Scorciatoie della barra indirizzi" scrivi una parola e un link.

- **Semplice:** `email` → `https://mail.google.com`. Scrivi `email` e premi Invio.
- **Con ricerca:** metti `%s` dove va il testo, per esempio `wiki` → `https://it.wikipedia.org/w/index.php?search=%s`. Poi scrivi `wiki Roma`.
- Se usi la stessa parola di una scorciatoia integrata, vince la tua.

### Centro di comando (Ctrl+K)
Una sola ricerca su schede di tutti i workspace, segnalibri, cronologia, memoria personale, download, impostazioni e azioni. Invio apre, Ctrl+Invio in una nuova scheda, Maiusc+Invio in vista divisa.

Capisce anche frasi, che puoi unire con "e poi". Prima di premere Invio vedi l'elenco di ciò che farà, e dopo puoi premere **Annulla**.

| Scrivi | Cosa fa |
|---|---|
| `apri GitHub in vista divisa nel workspace Lavoro` | passa a Lavoro e affianca GitHub |
| `apri gmail come Cliente Rossi` | apre Gmail con quell'identità |
| `apri example.com in una scheda temporanea` | senza lasciare tracce |
| `silenzia la scheda e poi sposta nel gruppo Musica` | due azioni in fila |
| `chiudi le altre schede` / `iberna le schede inattive` | |
| `attiva solo https` / `disattiva blocco annunci globale` | cambia un'impostazione |
| `zoom 125%` | |

## 6. Sicurezza e privacy

| Protezione | Cosa fa |
|---|---|
| Blocco pubblicità | filtra annunci e tracker, con contatore e scudo per sito |
| Solo HTTPS | porta i siti `http://` su `https://`; se non si può, avvisa |
| Tracciamento | livello Base, Bilanciata (predefinito) o Rigorosa |
| SmartScreen | avvisa su siti e file pericolosi |
| Isolamento dei siti | i siti restano separati tra loro |
| Download eseguibili | chiede conferma |
| Suggerimenti Google | spenti finché non li accendi |
| Barra indirizzi | una pagina non può falsificare indirizzo o lucchetto |

**Solo HTTPS in pratica.** Se un sito non ha HTTPS compare "Connessione non sicura":
- **Torna indietro:** lasci il sito;
- **Apri comunque:** il sito resta consentito fino alla chiusura del browser.

Router, stampanti e reti interne non vengono forzati.

**Cancellare i dati:** Impostazioni → Privacy → "Cancella dati di navigazione".

## 7. Password

L'archivio è cifrato (Argon2id + AES-256-GCM) e si apre con la password principale o con Windows Hello.

- Si blocca dopo 15 minuti di inattività.
- Compila i moduli solo quando premi **Compila**, e solo sul sito esatto per cui hai salvato la password.
- Propone di salvare dopo un accesso.
- Ha un generatore di password e svuota gli appunti dopo 30 secondi.
- **Importa le password** da Chrome, Edge, Firefox, Google Password Manager, Bitwarden o un altro file CSV. Chrust lo chiede al primo avvio; dopo lo trovi in **Impostazioni**, nella sezione delle password. Per ogni fonte ti spiega come esportare il file: Chrust non legge gli archivi degli altri programmi.
- Prima di importare vedi un'**anteprima** con i soli conteggi. Una password già salvata non viene sostituita. Alla fine Chrust propone di eliminare il CSV, che è in chiaro; se contiene dati che non sono entrati nell'archivio non lo propone e ti dice quali.

**Attenzione:** conserva la password principale, perché protegge tutto l'archivio.

### Password da RustPass
**RustPass** è un gestore di password separato e facoltativo: tiene tutto in un file cifrato sul tuo PC e Chrust lo usa per compilare gli accessi.

**Installarlo:** al primo avvio di Chrust, oppure da **Impostazioni**, sezione delle password, **Importa password o installa RustPass**. Premi **Installa RustPass**: Chrust lo scarica dalla propria pagina GitHub, controlla firma e impronta, lo installa solo per il tuo utente e aggiunge la sua estensione. Poi premi **Apri RustPass**: crei la master password e scegli se importare le password e da dove.

- **Aggiornamenti:** quando esce una versione nuova Chrust lo dice in una barra; si installa solo se premi **Aggiorna**. Se RustPass era aperto, chiudilo e riaprilo.
- **Disinstallarlo:** dalle app di Windows, voce **RustPass**. Il vault resta, a meno che tu non chieda di eliminarlo. L'estensione si toglie da **Gestisci estensioni**.
- Se lo avevi già per conto tuo, basta aggiungere la sua estensione (vedi [Estensioni](#estensioni)).

**La chiave nella barra** apre il riquadro con le password del sito. Se RustPass non c'è ancora, propone di installarlo. Si nasconde con il tasto destro sulla barra.

**Da solo:** quando apri la pagina di accesso di un sito salvato, Chrust riempie email e password e lascia il cursore nel campo giusto. Tu premi **Invio**. Se il sito chiede prima l'email e poi la password, Chrust riempie ogni passaggio quando compare.

- **Più accessi per lo stesso sito:** la prima volta scegli da un piccolo elenco accanto al campo. Poi Chrust usa sempre l'ultimo che hai scelto; per cambiarlo, sceglilo dal riquadro.
- **RustPass chiuso, bloccato o da autorizzare:** accanto al campo compare una riga con **Sblocca** o **Autorizza**. Se la chiudi con la croce, non torna finché RustPass non è di nuovo pronto.
- **Dove non compila:** iscrizioni, cambi di password, newsletter, contatti, campi che hai già scritto, siti senza connessione protetta o segnalati dallo scudo anti-truffa, schede temporanee e schede usate da Claude. Una scheda usata da Claude torna normale quando la ricarichi tu.
- **Per spegnerlo:** Impostazioni, sezione delle password, **Compila da solo gli accessi con RustPass**.

**A mano**, se un sito non viene riconosciuto o vuoi un altro accesso:

1. Premi l'icona del **puzzle** e scegli **RustPass**: si apre un piccolo riquadro con le password di quel sito.
2. Scegli una voce: utente e password vanno nei campi della pagina. Il modulo lo invii tu.

- **Cerca** trova anche le altre voci. Quelle di un altro sito non si inseriscono qui: un clic apre il loro sito. Con le frecce e Invio fai tutto da tastiera.
- **RustPass chiuso o bloccato:** il riquadro lo dice. Avvialo, oppure premi **Sblocca** e scrivi la master password in RustPass, mai in Chrust; il riquadro si aggiorna da solo.
- **La prima volta** premi **Autorizza** e poi **Consenti** nella finestra di RustPass. Vale finché RustPass resta aperto. Consenti solo se lo hai chiesto tu.
- Le password si inseriscono solo sullo stesso sito, con o senza `www`, e solo con connessione protetta. Chrust non le salva e non le scrive nei registri.

## 8. Download, immagini, popup

- **Download:** il pulsante nella barra mostra l'avanzamento. Dal popup puoi annullare o aprire il file; l'elenco completo è con **Ctrl+J**.
- **Salva con nome:** attivo di default. I file esistenti non vengono mai sovrascritti.
- **Immagini:** con il clic destro puoi aprirle in una nuova scheda, salvarle, copiarle, copiare l'indirizzo o cercarle sul web.
- **Popup:** le finestre aperte dai siti con una dimensione (accessi aziendali, pagamenti) si aprono come popup veri. I link "apri in nuova scheda" restano schede.

## 9. RAM e prestazioni

Chrust alleggerisce le schede che non usi.

| Stato | Cosa significa |
|---|---|
| Attiva | in uso |
| Congelata | ferma, si risveglia quasi subito |
| Ibernata | chiusa in memoria (0 MB); al clic la rivedi subito com'era, mentre si ricarica |

### Profili

| Profilo | Quando è automatico | Congela dopo | Iberna dopo | Limite RAM |
|---|---|---|---|---|
| Eco | fino a 4 thread o 16 GB | 3 min | 10 min | 2 GB |
| Bilanciato | gli altri PC | 5 min | 20 min | 4 GB |
| Workstation | almeno 32 GB e 8 thread | 10 min | 45 min | 8 GB |

**Non vengono ibernate** le schede visibili, con audio, con microfono o camera, con un modulo compilato a metà, con un download in corso o nei domini esclusi. Quelle fissate vengono solo congelate.

- **Ibernazione invisibile:** prima di chiudere una pagina Chrust ne conserva l'immagine, il punto in cui eri, i campi compilati e la cronologia indietro/avanti. Mai password, carte, codici o campi nascosti. I file sono cifrati, restano sul PC, occupano al massimo 64 MB e si cancellano da soli dopo 14 giorni. Si spegne in Schede e Prestazioni.
- **Ultra-Risparmio RAM:** automatico sui PC con 8 GB o meno.
- **Passaggio del mouse:** una scheda ibernata si prepara prima del clic (non in Ultra).
- **Motore predittivo:** impara quali schede apri in sequenza e prepara la prossima, ibernandone una improbabile: la RAM non cresce. Resta fermo a batteria e con poca memoria. Si spegne in Schede e Prestazioni.
- **Monitor risorse:** **Maiusc+Esc**. Mostra anche cosa ha deciso il motore predittivo, perché, e quanto tempo fa risparmiare.

## 10. Personalizzazione

- Tema Chiaro, Scuro o di Sistema, con preset.
- Colore principale a scelta.
- Home: foto o sfondo pronto, orologio, ricerca e siti rapidi.
- Con una foto nella Home, il browser ne riprende i colori.
- Dimensione dell'interfaccia dall'85% al 125%.
- Pulsanti della barra accendibili o spegnibili (clic destro sulla barra).
- Scritte personalizzate.
- Modalità scura forzata sui siti.
- Userscript e CSS personali.

## 11. Google e sincronizzazione

### Accesso normale
Accedi a Google come in qualsiasi browser. Non serve configurare niente.

### Funzioni avanzate (facoltative)
La sincronizzazione tra PC richiede un tuo Client ID Google, gratuito. In breve:
1. Su https://console.cloud.google.com crea un progetto.
2. Abilita le API Gmail, Calendar, Drive e Tasks.
3. Configura la schermata di consenso (tipo Esterno) e mettila "In produzione".
4. Crea un ID client di tipo **App desktop**.
5. Incolla ID e Secret nella pagina "Account Google" di Chrust.

I passaggi dettagliati, con l'elenco dei permessi, sono in `GUIDA_AVVIO_E_GOOGLE_CLOUD.md`.

### Sincronizzazione tra PC
Menu → **Sincronizzazione**. Usa **Google Drive**: collega l'account in Impostazioni, poi scegli una password di sincronizzazione, la stessa su tutti i PC.

- I dati sono cifrati sul PC prima di partire: Google conserva il file ma non può leggerlo. Senza la password non si recuperano.
- Viaggiano segnalibri, cronologia degli ultimi 90 giorni, schede aperte, permessi, password (con l'archivio sbloccato), impostazioni, tema, workspace, identità, regole, userscript e CSS. Mai cookie, immagini delle schede, memoria personale e schede temporanee.
- Se due PC lavorano senza rete, al ritorno si uniscono le modifiche di entrambi. Se il file su Drive si rovina, Chrust lo ricostruisce.
- **Versioni precedenti:** riportano ciò che è stato cancellato o cambiato, senza togliere le aggiunte successive. Non contengono la cronologia.

### Siti come app

Un sito puo' diventare un'app di Windows, con la sua finestra, la sua icona e i suoi accessi.

1. Apri il sito in una scheda.
2. Vai su `chrust://apps` (oppure Ctrl+K e scrivi "app").
3. Scegli il nome e gli accessi: **Nuovi, solo di questa app** (due app dello stesso sito possono usare due account) oppure **Gli stessi della scheda**.
4. Premi **Crea app**: la trovi nel menu Start, nella cartella "App di Chrust".

In alto resta sempre scritto l'indirizzo vero. Se esci dal sito compare "Sito esterno" e il pulsante per tornare. I link verso altri siti si aprono nella finestra principale di Chrust.

Per togliere un'app usa **Rimuovi** (gli accessi restano nella sua identita') o **Rimuovi con i dati** (cancella anche cookie e accessi). Con l'interruttore spento i collegamenti aprono il sito in una scheda normale.

### Archivio e modalità lettura

- **F9** apre la modalità lettura: solo il testo, con carattere, misura e larghezza a scelta. Seleziona del testo e premi **Evidenzia**.
- **Ctrl+Maiusc+E** salva la pagina intera nell'archivio, con data e indirizzo. Si ritrova da Ctrl+K scrivendo parole della pagina, anche senza Internet.
- In `chrust://archive` puoi leggere una pagina salvata, aprirne la **copia completa** (isolata: niente script, niente rete, niente cookie), vedere **cosa è cambiato** tra due versioni della stessa pagina ed eliminarla.
- Un collegamento dentro una copia non si apre da solo: prima compare l'avviso che porta su Internet.

### Progetti

In `chrust://projects` (o da Ctrl+K scrivendo il nome) raccogli tutto il materiale di un lavoro.

- **Crea progetto** con le schede aperte: finiscono in un gruppo con lo stesso nome. Le schede che aggiungi a quel gruppo fanno parte del progetto.
- **Chiudi** salva le schede e libera la memoria; **Apri** le rimette com'erano, anche dopo un riavvio, nello stesso workspace.
- **Note** in Markdown, salvate mentre scrivi, con anteprima.
- **Materiale:** i download e le pagine archiviate partiti dalle schede del progetto si aggiungono da soli; segnalibri e altro si cercano e si aggiungono.
- **Esporta per Obsidian** crea una cartella Markdown. Un file che hai modificato a mano non viene mai sovrascritto: la versione nuova si scrive accanto, con "da Chrust" nel nome.

### Registratore di azioni

Per rifare con un clic una sequenza noiosa su un sito. Pagina `chrust://macros`.

1. Apri il sito, poi premi **Registra su ...** e approva quel sito. Fai i passaggi come al solito; se finisci su un altro sito, scegli se approvarlo.
2. **Ferma e salva**: i passaggi si possono spostare, togliere e modificare. **Rendi variabile** fa chiedere un testo a ogni avvio.
3. **Avvia**, anche più volte di seguito.

- Prima di ogni invio o eliminazione compare la domanda: senza il tuo sì non succede nulla.
- Se un elemento manca, è cambiato o non è chiaro quale sia, la procedura si ferma e spiega a quale passaggio.
- Password, codici, pagamenti e controlli anti-robot non si registrano mai: in quei punti tocca a te.
- **Ferma** resta sempre visibile in alto. Le regole automatiche non possono avviare una procedura.

### Claude
Il pulsante **Claude** nella barra (o Ctrl+Maiusc+A) apre una chat accanto alla pagina. Claude legge i siti aperti, segue i link, compila i campi e riapre i tuoi gruppi.

**La prima volta:** serve Claude Code sul PC. Se manca o non hai effettuato l'accesso, il pannello ti guida. Chrust non vede la tua password.

**Che cosa può fare:**
- un sito nuovo lo consenti tu, solo per ora o per sempre (ingranaggio, *Siti consentiti*);
- ciò che invia, pubblica, accetta, compra o cancella si ferma finché non lo confermi;
- password, codici, pagamenti e controlli anti-robot restano a te; schede temporanee e pagine di Chrust sono escluse;
- **Ferma** è sempre in vista mentre lavora.

**Dall'app Claude, dal terminale o da VS Code:** pannello Claude, ingranaggio, *Collega*. Poi chiudi del tutto e riapri l'app Claude (in Claude Code comincia una sessione nuova) e scrivi, per esempio, "apri in Chrust il sito…". Se Chrust è chiuso si apre da solo. Siti nuovi, invii e cancellazioni si confermano sempre nella finestra di Chrust; *Ferma* vale anche qui, e per riprendere Chrust te lo chiede. *Scollega* toglie tutto.

**Dal telefono:** ingranaggio, *Collega il telefono*. Si apre un terminale: la prima volta chiede se fidarti della cartella di Chrust, scrivi `y`. Poi nell'app Claude apri *Code* e scegli la sessione *Chrust*. Le conferme arrivano sul telefono. Il PC deve restare acceso e sbloccato.

Il testo delle pagine che Claude legge viene inviato ad Anthropic: per i siti interni di lavoro verifica prima che sia permesso.

### Scudo anti-truffa

Appena apri una pagina, Chrust controlla se il suo indirizzo imita un sito che conosci: quelli del tuo archivio password e i marchi più copiati.

- Se è quasi certamente un falso, la pagina resta coperta e vedi il motivo e il confronto tra l'indirizzo aperto e quello vero. Puoi tornare indietro, andare al sito vero, oppure mostrarla se hai controllato.
- Se è solo la prima volta che visiti il sito, o la connessione non è cifrata, compare una riga di avviso.
- Il controllo avviene solo su questo PC e si aggiunge a SmartScreen. Si spegne in Impostazioni, "Navigazione sicura", dove puoi anche dimenticare i siti approvati.

### Siti usa e getta

In `chrust://sites` vedi il sito aperto per ultimo: tracker bloccati, cookie, dati salvati e permessi, ognuno revocabile con un clic. Lì scegli anche quanto a lungo può ricordarsi di te:

- **Fino alla chiusura della scheda**: chiusa la scheda non resta nulla.
- **1, 7, 30 o 90 giorni**: alla scadenza spariscono cookie, accessi e dati. L'ultimo giorno compare un avviso, da cui puoi rinnovare.
- **Ricorda sempre**: come tutti gli altri.

Quando scegli una durata, ciò che il sito aveva già lasciato viene eliminato e devi rifare l'accesso. Gli altri siti non si toccano mai.

### Centro multimediale

`chrust://media` (o Ctrl+K, "Centro multimediale") elenca tutto ciò che suona, in qualunque workspace: pausa, volume, silenzia e salto alla scheda.

- **Mini-player** apre il video in una finestrella sempre in primo piano, dove il sito lo permette. Resta visibile anche cambiando workspace.
- Durante una chiamata in una scheda gli altri audio si abbassano, poi tornano com'erano. Si spegne nella stessa pagina.

### Autodiagnosi

A ogni avvio Chrust controlla i suoi file. Se ne trova uno rovinato lo mette da parte, rimette l'ultima copia buona e te lo dice.

In `chrust://health` puoi controllare tutto quando vuoi (database, impostazioni, archivio password, filtri, WebView2, spazio su disco), riparare con un clic e leggere un **rapporto** da condividere: contiene solo versioni, esiti e interruttori, nessun indirizzo, password, nome o percorso.

### Estensioni
Menu → **Estensioni**, o l'icona del puzzle. Chrust usa estensioni Chromium **scompattate**: scarica il file .zip dal sito dell'autore, estrailo e scegli la cartella che contiene `manifest.json`.

- Prima di installare leggi cosa potrà fare, in parole semplici. Un'estensione con accesso a tutti i siti può leggere anche le password: aggiungila solo se ti fidi.
- Ogni estensione si attiva per workspace e identità. Nelle schede temporanee non gira mai.
- La pagina contiene l'elenco di cosa funziona e cosa no. Provate: Dark Reader, uBlock Origin Lite e Vimium. Non è il Chrome Web Store: alcune estensioni non funzioneranno.
- Se una non parte subito, ricarica la pagina o riavvia Chrust. In modalità sicura sono tutte in pausa.
- **RustPass** apre un riquadro con le password del sito: vedi [Password da RustPass](#password-da-rustpass).

## 12. Scorciatoie da tastiera

| Tasti | Azione |
|---|---|
| Ctrl+T | nuova scheda |
| Ctrl+N | nuova finestra |
| Ctrl+W | chiudi scheda |
| Ctrl+Maiusc+T | riapri scheda chiusa |
| Ctrl+Tab / Ctrl+Maiusc+Tab | scheda successiva / precedente |
| Ctrl+1…9 | vai a una scheda |
| Ctrl+Alt+1…9 | vai a un workspace |
| Ctrl+L, Alt+D, F6 | barra indirizzi |
| Ctrl+K | centro di comando |
| Ctrl+F | cerca nella pagina |
| Ctrl+R, F5 | ricarica |
| Ctrl+F5 | ricarica completa |
| Alt+← / Alt+→ | indietro / avanti |
| Ctrl + / − / 0 | zoom |
| Ctrl+H | cronologia |
| Ctrl+J | download |
| Ctrl+D | aggiungi ai segnalibri |
| Ctrl+Maiusc+E | salva la pagina nell'archivio |
| F9 | modalità lettura |
| Ctrl+Maiusc+O | segnalibri |
| Ctrl+Maiusc+B | barra dei segnalibri |
| Ctrl+Maiusc+L | password |
| Ctrl+Maiusc+A | Claude |
| Ctrl+B | pannello Google |
| Ctrl+Maiusc+S | vista divisa |
| Ctrl+Maiusc+V | cambia disposizione delle schede |
| Ctrl+virgola | impostazioni |
| Maiusc+Esc | monitor risorse |
| F11 | schermo intero |
| Ctrl+Maiusc+Spazio+P | schermata di privacy: copre tutto; la stessa combinazione la toglie |
| F12 | strumenti per sviluppatori |

La schermata di privacy ripara dagli sguardi: nasconde pagine, schede e titolo della finestra e chiude il mini-player. Non chiede una password: se ti allontani dal PC blocca Windows (Win+L).

Molte si possono cambiare in Impostazioni e valgono ovunque, anche con il cursore dentro la pagina. Mentre scrivi in un editor, Ctrl+B e Ctrl+K restano alla pagina.

**Cambiarne una:** Impostazioni → Scorciatoie da tastiera → **Modifica**, poi premi la nuova combinazione. Esc annulla.

- Se è già di un'altra azione, Chrust ti dice quale. Con **Usa qui** la sposti, e l'altra la perde.
- **Togli** lascia l'azione senza scorciatoia. La freccia circolare rimette quella originale; **Ripristina tutte** le rimette tutte.
- Non si possono usare le combinazioni di Windows, quelle per copiare e incollare e i tasti da soli, tranne F1…F24.

## 13. Tutte le impostazioni

| Sezione | Cosa trovi |
|---|---|
| Generale | avvio, motore di ricerca, cartella download, aggiornamenti, notifiche, area di notifica, avvio con Windows, browser predefinito, importazione |
| Aspetto e Home | tema, colori, Home, sfondo, dimensioni |
| Schede e Prestazioni | profilo risorse, Ultra-Risparmio, accelerazione grafica, riproduzione automatica, soglie, protezioni |
| Privacy e Blocco annunci | blocco, siti esclusi, modalità scura, suggerimenti, Solo HTTPS, tracciamento, scorciatoie, cancellazione dati |
| Workspace | crea, modifica, elimina |
| Password | archivio, Windows Hello, salvataggio, blocco automatico |
| Account Google e Sync | collegamento e sincronizzazione |
| Userscript e CSS | script e stili tuoi |
| Scorciatoie da tastiera | elenco e modifica |
| Sistema e Info | versione, cartella dati, log |

## 14. Problemi comuni

| Problema | Cosa fare |
|---|---|
| Avviso di Windows al primo avvio | Ulteriori informazioni → Esegui comunque |
| Chrust si chiude subito, più volte | al quarto avvio parte in **modalità sicura**, senza script e aggiunte: da lì sistema ciò che non va e premi "Riavvia normalmente" |
| Una pagina non risponde | nella barra che compare scegli "Attendi" o "Termina": le altre schede non ne risentono |
| Un sito di lavoro non apre la finestra di accesso | serve la 1.5.0 o successiva |
| Un sito interno non si apre | se è `http://`, usa "Apri comunque" o spegni Solo HTTPS |
| Un sito si vede male o non funziona | spegni il blocco annunci per quel sito dallo scudo |
| Nel pop-up di accesso mancano barre e pulsanti | è normale |
| Errore `redirect_uri_mismatch` | l'ID client Google non è di tipo App desktop |
| Errore `access_denied` | la tua email non è tra gli utenti di test |
| "Sessione scaduta o revocata" | pagina Account Google → Collega |

## 15. Com'è costruito

| Modulo (`crates/`) | Compito |
|---|---|
| `app` | programma, avvio, aggiornamenti, installazione, selftest |
| `ui` | tutta l'interfaccia (senza codice `unsafe`) |
| `engine` | WebView2, schede, filtro delle richieste |
| `adblock_ext` | blocco pubblicità, userscript, modalità scura |
| `resource_mgr` | congelamento e ibernazione |
| `storage` | database SQLite |
| `vault` | archivio password |
| `importer` | importazione da Chrome ed Edge |
| `google_hub` | Gmail, Calendar, Drive, Tasks |
| `cloud_sync` | sincronizzazione cifrata |
| `common` | percorsi, impostazioni, log |
| `rules` | decisione delle regole automatiche |
| `extensions` | lettura, permessi e copia delle estensioni |
| `release_sign` | verifica della firma degli aggiornamenti e strumento `chrust-firma` |

### Scelte principali
- Una pagina non visibile non ha una WebView finché non serve.
- Cronologia, segnalibri, download, password e impostazioni sono pagine native: non consumano memoria web.
- I salvataggi importanti sono atomici, per non corrompere i file se il PC si spegne.
- Il registro completo delle decisioni è in `DECISIONS.md`.

## 16. Sviluppo e pubblicazione

```powershell
cargo fmt --all
```
```powershell
cargo clippy --workspace --all-targets -- -D warnings
```
```powershell
cargo test --workspace
```
```powershell
cargo run -p app -- --selftest --portable --phase 7
```
```powershell
cargo build --release -p app
```

### Pubblicare una versione
1. Alza `version` in `crates/app/Cargo.toml`.
2. Fai commit e push su `main`: il messaggio diventa la descrizione dell'aggiornamento.
3. La Action `Release` esegue i test, prova la compilazione e prepara una **bozza senza file**, che nessuno riceve.
4. Compila gli stessi sorgenti sul tuo PC, indicando la cartella di RustPass. Lo script toglie dagli eseguibili i percorsi personali, controlla che non sia rimasto il tuo nome e raccoglie le licenze delle librerie:

```powershell
python scripts/prepara_release.py C:\Projects\RustPass
```

5. Firma tutto con un solo comando (la password la chiede lo strumento, che ripete il controllo dei dati personali):

```powershell
dist\da-firmare-1.10.1\chrust-firma.exe firma --chiave D:\chiavi\chrust.key --exe dist\da-firmare-1.10.1\Chrust.exe --rustpass dist\da-firmare-1.10.1\rustpass.exe --licenze dist\da-firmare-1.10.1\LICENZE.txt --versione 1.10.1 --uscita dist\pubblica-1.10.1
```

6. Carica nella bozza su GitHub gli otto file preparati in `dist\pubblica-1.10.1` (`Chrust.exe`, `Chrust-Setup.exe`, `rustpass.exe`, i loro `.sha256` e `.sig`, `LICENZE.txt`) e premi **Publish release**.

La firma di RustPass nomina il file e la versione di Chrust con cui esce: un file non può passare per l'altro. Se una release non contiene RustPass, Chrust funziona lo stesso e lo dice a chi prova a installarlo. Il sorgente di RustPass non è pubblico.

Un push senza cambio di versione non crea release.

### Creare la chiave di firma (una volta sola)
```powershell
cargo run --release -p release_sign -- chiave --file D:\chiavi\chrust.key
```
Scegli una password lunga e incolla la chiave pubblica mostrata in `crates/app/assets/update_key.pub`. Il file `.key` va tenuto fuori dal repository e copiato su un supporto separato: **se lo perdi, le copie già installate non potranno più aggiornarsi da sole.**

### Provare un aggiornamento senza rischi
```powershell
python scripts/prova_aggiornamento.py
```
Compila versioni buone e difettose e aggiorna davvero copie temporanee di Chrust, senza toccare la tua.

### Provare senza finestre a schermo
Le prove aprono finestre vere. Per non vederle mentre usi il PC:

```powershell
python scripts/desktop_nascosto.py python scripts/prova_finestre.py
```
`desktop_nascosto.py` esegue qualunque comando su un desktop di Windows separato e alla fine chiude tutto ciò che ha avviato. Solo i tre controlli della tastiera del gruppo `comando` hanno bisogno di una finestra visibile.

## 17. Storia del progetto

| Tappa | Cosa è arrivato |
|---|---|
| Fase 0–1 | base del progetto, browser con schede, sessione, temi |
| Fase 2 | risparmio RAM |
| Fase 3 | blocco pubblicità e workspace |
| Fase 4 | cronologia, segnalibri, password, importazione |
| Fase 5 | Google e sincronizzazione |
| Fase 6–7 | impostazioni, installazione, rifinitura |
| 1.1.0 | nuova interfaccia, Home, Impostazioni, animazioni |
| 1.2.0 | menu, accesso Google dal web, personalizzazione, RAM |
| 1.2.1 | correzioni di sicurezza dopo il controllo completo |
| 1.2.2–1.2.4 | accessibilità, contrasto, download, popup sopra la pagina |
| 1.3.0–1.3.1 | aggiornamento automatico |
| 1.4.0 | gruppi colorati, workspace separati, vista divisa libera, più finestre |
| 1.4.1 | schede salve negli aggiornamenti, download visibili |
| 1.5.0 | Solo HTTPS, tracciamento, popup veri, scorciatoie personali, colore |
| 1.6.0 | aggiornamenti firmati, identità, macchina del tempo, memoria, centro di comando, regole, estensioni, siti come app, archivio e lettura, progetti, registratore di azioni, scudo anti-truffa, siti usa e getta, centro multimediale, autodiagnosi |
| 1.7.0 | schede, gruppi e workspace uguali in tutte le finestre; gruppi salvati; Claude al posto dell'assistente, dal PC e dal telefono |
| 1.8.0 | revisione di sicurezza completa; popup non richiesti bloccati; Claude chiede prima di portare dati da un sito all'altro; pagine più veloci sui PC con molta RAM; finestra ingrandita che copre tutto lo schermo |
| 1.9.0 | Chrust si comanda dall'app Claude e da Claude Code nel terminale e in VS Code; "Torna indietro" dello scudo esce davvero dai siti falsi |
| 1.10.0 | accessi compilati da soli con RustPass, che si può installare da Chrust; importazione delle password da più fonti, con anteprima; schermata di privacy |
| 1.10.1 | chiave di RustPass nella barra; scorciatoie da tastiera più facili da cambiare, anche quelle con Ctrl |

## 18. Cosa è verificato e cosa no

### Verificato sulla 1.10.1
- `cargo clippy` senza avvisi e test passati.
- Gruppi `tasti` (nuovo), `rustpass`, `popup` e `privacy`, con tasti simulati. Gli altri non sono stati ripetuti.

### Verificato sulla 1.10.0
- `cargo clippy` senza avvisi e test passati nei due progetti.
- Gruppi `password` (installazione, rifiuto, firma sbagliata, file scambiato, rete assente, importazione da ogni fonte), `rustpass_auto` e `rustpass`, con dati finti e, dove serve, con RustPass vero.
- Revisione di sicurezza della compilazione automatica, dell'installazione e dell'importazione.

### Verificato sulla 1.9.0
- `cargo clippy` senza avvisi, 387 test passati. Selftest fase 7: 182 su 182.
- Gruppi `app_claude` (nuovo), `claude`, `finestre`, `scudo` e `popup` passati per intero sull'eseguibile finale; gli altri non sono stati ripetuti.
- Il ponte con Claude Code vero (2.1.358): si collega e riceve i 14 strumenti di Chrust.
- Revisione di sicurezza del nuovo collegamento: 4 rilievi, corretti.

### Verificato sulla 1.8.0
- `cargo clippy` senza avvisi, 383 test passati.
- Selftest fase 7: 182 su 182.
- Ventuno gruppi di prove: 20 passano per intero, compreso il nuovo `popup`. Nel gruppo `comando` 3 controlli su 10 richiedono tasti veri su una finestra visibile e non sono stati ripetuti.
- Più finestre con Chrust vero (`scripts/prova_finestre.py`), venti guasti provocati apposta (`scripts/prova_guasti.py`) ed estensioni (`scripts/prova_estensioni.py`): tutto superato.
- Aggiornamento, versione difettosa e ritorno indietro (`scripts/prova_aggiornamento.py`): 7 scenari su 7.
- Revisione di sicurezza di tutto il codice con verifica indipendente di ogni rilievo, e due riletture delle correzioni.

### Non verificato
- Cambio di una scorciatoia con la tastiera vera, nella finestra vera.
- Installazione di RustPass dalla release vera su GitHub.
- **Una conversazione vera con Claude e il comando dal telefono:** servono l'accesso dell'autore. Le prove usano un finto Claude che chiama gli strumenti veri. In particolare va controllato una volta, dal telefono, che la sessione non possa eseguire comandi né leggere file del PC.
- Siti veri con Claude: le prove usano pagine locali.
- La chat dell'app Claude che comanda Chrust, e Chrust installato che si apre da solo: vanno provati dopo l'aggiornamento.
- Non ripetuti sulla 1.9.0: aggiornamento e ritorno indietro, guasti provocati, più finestre con Chrust vero, estensioni.
- Non ripetuta sulla 1.8.0: la modalità sicura con estensioni vere, passata sulla 1.6.0.
- Le protezioni nuove con siti veri: certificato non valido, avviso di schermo intero e blocco dell'archivio con Win+L sono provati solo in parte dalle prove automatiche.
- La release firmata su GitHub, che richiede la chiave dell'autore.
- La sincronizzazione con un account Google vero: è provata su un Drive finto.
- Siti veri per registratore di azioni, scudo, centro multimediale e siti come app: le prove usano pagine locali.
- Notifiche delle app, collegamenti nel menu Start vero, chiamate vere, apertura della cartella in Obsidian.
- L'avviso "Connessione non sicura" non è mai stato visto a schermo nell'app reale, e "Apri comunque" non è provato fino in fondo.
- Lettori dello schermo reali (NVDA, Assistente vocale).
- Video protetti (Netflix, Spotify, Prime Video).

### Misure da versioni precedenti
- RAM con 20 schede: da 1492 a 637 MB (−57%, v1.2.3).
- CPU a riposo: circa 0,05%.
- Avvio: la v1.4.0 ha tolto circa 420 ms; l'obiettivo di 1,5 s non risultava raggiunto nelle prime misure.
- Eseguibile: 33,7 MB (v1.7.0), 32,9 MB (v1.6.0), 27,7 MB (v1.5.0).

## 19. Limiti noti

- Estensioni solo da cartella: niente Chrome Web Store né Chrome Sync.
- L'eseguibile non ha una firma Windows (SmartScreen può avvisare). Gli aggiornamenti hanno invece la firma dell'autore.
- I popup veri non hanno barra di Chrust, blocco pubblicità né scorciatoie.
- Una scheda mostrata in una nuova finestra viene ricaricata.
- Le finestre aggiuntive non si riaprono da sole all'avvio: si recuperano dalla Macchina del tempo. "Esci" chiude solo la finestra da cui lo scegli.
- Cambiando workspace i cookie di sessione si conservano solo finché c'è RAM a sufficienza.
- Le pagine a scorrimento infinito possono non tornare esattamente nello stesso punto dopo l'ibernazione.
- "Solo HTTPS" non conserva i dati di un modulo inviato a un sito `http`, e non tocca le porte non standard (es. `:8080`).
- Il blocco pubblicità è escluso su alcune app Google, per non romperle.
- Il menu del clic destro di Chrust c'è solo sulle immagini.
- Le password copiate possono restare nella cronologia appunti di Windows (Win+V).

L'elenco completo è in `KNOWN_LIMITATIONS.md`.
