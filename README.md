# Chrust

Browser per Windows scritto in Rust: interfaccia `eframe`/`egui`, rendering con WebView2 (`wry`), blocco annunci, gestione delle risorse per scheda.

## Struttura

- `crates/app`: eseguibile, ciclo applicativo, selftest.
- `crates/ui`: barre, schede, palette comandi, pagine native.
- `crates/engine`: WebView2, schede, filtro richieste.
- `crates/adblock_ext`: motore di filtri (liste EasyList, EasyPrivacy, uBlock).
- `crates/resource_mgr`: monitor RAM/CPU, congelamento e ibernazione.
- `crates/storage`: SQLite (cronologia, segnalibri, download).
- `crates/importer`: import da Chrome/Edge.
- `crates/vault`: archivio password cifrato (Argon2id, AES-256-GCM, DPAPI, Windows Hello).
- `crates/google_hub`: OAuth PKCE, client Gmail, Calendar, Drive, Tasks, server di prova locale.
- `crates/cloud_sync`: bundle di sincronizzazione cifrato e merge per record.
- `crates/common`: percorsi, impostazioni, messaggi.

## Build e verifica

```powershell
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p app -- --selftest --phase 6
cargo build --release -p app
powershell -File scripts\measure.ps1
```

## Download e aggiornamenti

Scarica `Chrust-Setup.exe` dall'ultima [release](https://github.com/carcifosupr3mo/CHRUST/releases/latest) e avvialo.

Chrust controlla da solo se esce una nuova versione (all'avvio e ogni 6 ore; si spegne in Impostazioni > Generale > Aggiornamenti). Annuncia solo versioni firmate dall'autore: "Aggiorna ora" scarica il file, ne verifica firma e SHA-256, sostituisce l'eseguibile e riavvia Chrust riaprendo le schede dove erano.

### Pubblicare una nuova versione

1. Alza `version` in `crates/app/Cargo.toml` (es. `1.3.0` -> `1.3.1`).
2. Fai commit e push su `main`: il messaggio del commit diventa la descrizione dell'aggiornamento.
3. La GitHub Action `Release` esegue i test e prepara una bozza senza file: l'eseguibile si compila, si firma e si carica dal PC dell'autore (vedi `CHRUST_GUIDA_COMPLETA.md`, "Pubblicare una versione").

Un push senza cambio di versione non crea release e non fa comparire aggiornamenti.

## Configurazione

`settings.toml` (impostazioni) e `theme.toml` (colori) nella cartella dati dell'applicazione. Sono rilette a caldo.

Installazione e collegamento a Google: `GUIDA_AVVIO_E_GOOGLE_CLOUD.md`.

Stato: `PROGRESS.md`. Scelte: `DECISIONS.md`. Limiti: `KNOWN_LIMITATIONS.md`.
