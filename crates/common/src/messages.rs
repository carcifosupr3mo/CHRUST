//! Messages between the UI thread and workers (crossbeam channels).

use crossbeam_channel::{Receiver, Sender, unbounded};

/// Worker -> UI.
#[derive(Debug, Clone)]
pub enum UiEvent {
    /// Informational toast shown in the UI.
    Notice(String),
    /// A worker finished something that needs a repaint.
    Wake,
}

/// UI -> worker.
#[derive(Debug, Clone)]
pub enum Command {
    Shutdown,
}

pub struct Channels {
    pub ui_tx: Sender<UiEvent>,
    pub ui_rx: Receiver<UiEvent>,
    pub cmd_tx: Sender<Command>,
    pub cmd_rx: Receiver<Command>,
}

impl Channels {
    pub fn new() -> Self {
        let (ui_tx, ui_rx) = unbounded();
        let (cmd_tx, cmd_rx) = unbounded();
        Self {
            ui_tx,
            ui_rx,
            cmd_tx,
            cmd_rx,
        }
    }
}

impl Default for Channels {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let c = Channels::new();
        c.cmd_tx.send(Command::Shutdown).unwrap();
        assert!(matches!(c.cmd_rx.recv().unwrap(), Command::Shutdown));
        c.ui_tx.send(UiEvent::Wake).unwrap();
        assert!(matches!(c.ui_rx.try_recv().unwrap(), UiEvent::Wake));
    }
}
