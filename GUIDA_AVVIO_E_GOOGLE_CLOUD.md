# Chrust: avvio e collegamento a Google

## 1. Installazione, aggiornamento, rimozione

1. Copia `Chrust.exe` sul PC (chiavetta, Drive) e avvialo con doppio clic.
2. Al primo avvio Windows puo mostrare SmartScreen ("Windows ha protetto il PC"): l'eseguibile non e firmato. Scegli *Ulteriori informazioni*, poi *Esegui comunque*. Succede una sola volta per PC.
3. Chrust chiede se installarsi. **Si** copia l'exe in `%LOCALAPPDATA%\Programs\Chrust\`, crea i collegamenti nel Menu Start e sul Desktop, registra Chrust tra i browser selezionabili (solo utente corrente, nessun privilegio di amministratore) e apre `ms-settings:defaultapps` per scegliere il browser predefinito. **No** usa il programma senza installarlo e non ripropone la domanda.
4. Aggiornamento: avvia un `Chrust.exe` piu recente; la stessa finestra propone di aggiornare la copia installata. I dati utente non cambiano. Riavvia Chrust dopo l'aggiornamento.
5. Disinstallazione: "App installate" di Windows oppure `Chrust.exe --uninstall`. Viene chiesto se eliminare anche i dati in `%LOCALAPPDATA%\Chrust\`.

Opzioni da riga di comando: `--portable` (nessuna proposta di installazione), `--install` (installazione senza dialoghi), `--uninstall --silent` (rimozione senza dialoghi, dati conservati).

## 2. Progetto su Google Cloud

Serve un Client ID OAuth proprio. E gratuito e non richiede carta di credito.

1. Apri https://console.cloud.google.com/ e crea un progetto.
2. Abilita le API: Gmail API, Google Calendar API, Google Drive API, Google Tasks API (menu *API e servizi*, *Libreria*).
3. *Schermata consenso OAuth*: tipo **Esterno**; aggiungi la tua email come utente di test; aggiungi gli scope:
   `openid`, `email`, `profile`, `https://www.googleapis.com/auth/gmail.modify`, `https://www.googleapis.com/auth/calendar.readonly`, `https://www.googleapis.com/auth/drive.file`, `https://www.googleapis.com/auth/drive.metadata.readonly`, `https://www.googleapis.com/auth/drive.appdata`, `https://www.googleapis.com/auth/tasks`.
4. Imposta lo stato di pubblicazione su **In produzione** (senza verifica). In modalita *Test* i refresh token scadono dopo 7 giorni. Al primo accesso Google mostra "App non verificata": *Avanzate*, poi *Vai a Chrust (non sicura)*. E normale: l'app e tua.
5. *Credenziali*, *Crea credenziali*, *ID client OAuth*, tipo **App desktop**. Copia Client ID e Client Secret.
6. In Chrust apri **Account Google** (menu, oppure Ctrl+B e pulsante nel pannello), incolla i due valori, premi **Collega**. Si apre la pagina di consenso di Google in una scheda; al termine Chrust riceve il codice sul server locale (127.0.0.1, porta casuale, 5 minuti di tempo).
7. Sugli altri PC ripeti solo il collegamento con lo stesso Client ID e Client Secret. Il Client ID non viaggia nel bundle di sincronizzazione.

Il refresh token e il Client Secret sono salvati cifrati con DPAPI (legati all'utente Windows). Ogni workspace ha il proprio account.

## 3. Sincronizzazione tra PC

Account Google, *Sincronizzazione*: inserisci la password principale dell'archivio password e premi **Attiva sincronizzazione**. Sugli altri PC usa la stessa password: la chiave deriva da quella. Il bundle (segnalibri, cronologia a 90 giorni, permessi per sito, impostazioni, tema, archivio password, schede aperte) e cifrato con AES-256-GCM e salvato nella cartella applicativa nascosta di Drive. Sincronizza all'attivazione, ogni 10 minuti e con "Sincronizza ora".

## 4. Problemi comuni

- `redirect_uri_mismatch`: l'ID client non e di tipo **App desktop**. Crea un nuovo ID client di quel tipo.
- `access_denied`: la tua email non e tra gli utenti di test (stato *Test*) o hai annullato il consenso.
- "Sessione scaduta o revocata": premi *Account Google*, poi **Collega**. In stato *Test* i token durano 7 giorni.
- `invalid_client`: Client ID o Secret copiati in modo incompleto.
- Errore 403 o 429: quota API o API non abilitata; Chrust ritenta con attesa crescente. Controlla che le quattro API siano abilitate.
- La pagina di consenso viene rifiutata come "browser non sicuro" (`disallowed_useragent`): copia l'indirizzo della scheda e aprilo in un altro browser sullo stesso PC; il codice arriva comunque al server locale.
- Nessuna notifica con la finestra chiusa: gli avvisi appaiono solo nella finestra di Chrust.
