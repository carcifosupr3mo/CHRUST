//! Attese dentro WebView2.
//!
//! Creare una pagina o leggere i cookie aspetta la risposta con `GetMessage`: se la risposta arriva
//! durante una chiamata annidata, l'attesa la vede solo al messaggio di Windows successivo. A
//! finestra ferma quel messaggio puo' non arrivare mai e Chrust resterebbe bloccato. Un timer del
//! thread ne garantisce uno ogni pochi millisecondi, solo per la durata dell'attesa.

use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

const EVERY_MS: u32 = 30;

pub(crate) struct Pulse(usize);

impl Pulse {
    pub(crate) fn start() -> Self {
        // SAFETY: timer senza finestra ne' funzione: i suoi messaggi vanno alla coda del thread.
        Self(unsafe { SetTimer(None, 0, EVERY_MS, None) })
    }
}

impl Drop for Pulse {
    fn drop(&mut self) {
        if self.0 != 0 {
            // SAFETY: timer creato da `start` sullo stesso thread (`Pulse` resta in una funzione).
            let _ = unsafe { KillTimer(None, self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG};

    #[test]
    fn a_waiting_thread_always_wakes_up() {
        let _p = Pulse::start();
        let t = std::time::Instant::now();
        let mut m = MSG::default();
        // SAFETY: `m` e' valido per tutta la chiamata; senza il timer non tornerebbe mai.
        assert!(unsafe { GetMessageW(&mut m, None, 0, 0) }.as_bool());
        assert!(t.elapsed().as_secs() < 5);
    }
}
