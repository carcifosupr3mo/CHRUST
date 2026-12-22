//! Attese dentro WebView2.
//!
//! Creare una pagina o leggere i cookie aspetta la risposta con `GetMessage`. Due rischi: la
//! risposta arriva durante una chiamata annidata e l'attesa la vede solo al messaggio di Windows
//! successivo, che a finestra ferma puo' non arrivare; oppure la risposta non arriva mai. Un timer
//! del thread sveglia l'attesa ogni pochi millisecondi e, dopo un tempo massimo, la annulla: chi
//! aspettava riceve un errore e puo' riprovare, invece di restare bloccato per sempre.

use std::cell::Cell;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, PostQuitMessage, SetTimer};

const EVERY_MS: u32 = 30;
const SLOW: Duration = Duration::from_secs(3);
/// Oltre questo tempo WebView2 non risponde piu': l'attesa si annulla.
const LIMIT: Duration = Duration::from_secs(10);

thread_local! {
    /// Inizio dell'attesa in corso su questo thread, e se e' gia' stata segnalata.
    static WAIT: Cell<Option<(Instant, bool)>> = const { Cell::new(None) };
}

pub(crate) struct Pulse {
    timer: usize,
    outer: Option<(Instant, bool)>,
}

impl Pulse {
    pub(crate) fn start() -> Self {
        let outer = WAIT.replace(Some((Instant::now(), false)));
        // SAFETY: timer senza finestra: i suoi messaggi vanno alla coda di questo thread, dove
        // `tick` viene chiamata da `DispatchMessage`.
        let timer = unsafe { SetTimer(None, 0, EVERY_MS, Some(tick)) };
        Self { timer, outer }
    }
}

impl Drop for Pulse {
    fn drop(&mut self) {
        WAIT.set(self.outer);
        if self.timer != 0 {
            // SAFETY: timer creato da `start` sullo stesso thread (`Pulse` resta in una funzione).
            let _ = unsafe { KillTimer(None, self.timer) };
        }
    }
}

unsafe extern "system" fn tick(_: HWND, _: u32, _: usize, _: u32) {
    let Some((since, told)) = WAIT.get() else {
        return;
    };
    let waited = since.elapsed();
    if waited > LIMIT {
        WAIT.set(None);
        tracing::warn!(
            "WebView2 non risponde da {} s: attesa annullata",
            LIMIT.as_secs()
        );
        // SAFETY: nessun puntatore. `GetMessage` dell'attesa riceve WM_QUIT, lo consuma e
        // restituisce un errore; il ciclo dei messaggi della finestra non lo vede.
        unsafe { PostQuitMessage(0) };
    } else if waited > SLOW && !told {
        WAIT.set(Some((since, true)));
        tracing::warn!("WebView2 lento a rispondere: {} s", SLOW.as_secs());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG};

    #[test]
    fn a_waiting_thread_always_wakes_up() {
        let _p = Pulse::start();
        let t = Instant::now();
        let mut m = MSG::default();
        // SAFETY: `m` e' valido per tutta la chiamata; senza il timer non tornerebbe mai.
        assert!(unsafe { GetMessageW(&mut m, None, 0, 0) }.as_bool());
        assert!(t.elapsed().as_secs() < 5);
    }

    #[test]
    fn an_endless_wait_is_cancelled() {
        let _p = Pulse::start();
        let long_ago = Instant::now() - LIMIT - Duration::from_secs(1);
        WAIT.set(Some((long_ago, true)));
        let mut m = MSG::default();
        let t = Instant::now();
        // stesso ciclo della libreria: finisce con WM_QUIT invece di girare per sempre
        // SAFETY: `m` e' valido per tutte le chiamate.
        while unsafe { GetMessageW(&mut m, None, 0, 0) }.as_bool() {
            assert!(t.elapsed().as_secs() < 5);
            // SAFETY: messaggio appena ricevuto.
            unsafe { DispatchMessageW(&m) };
        }
        assert!(WAIT.get().is_none());
    }
}
