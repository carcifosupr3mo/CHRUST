//! Dati del riquadro "RustPass" (stile "Blu celeste" dei modelli di RustPass). Mai password: arrivano solo
//! al momento di compilare e non passano dall'interfaccia.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Loading,
    Ready,
    NotRunning,
    Locked,
    /// La persona non ha ancora autorizzato Chrust in RustPass.
    Consent,
    Outdated,
    Failed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Login {
    pub id: String,
    pub title: String,
    pub user: String,
    /// Vuoto se la voce non ha un sito.
    pub host: String,
    /// Appartiene al sito della scheda: solo cosi' si puo' inserire.
    pub here: bool,
}

#[derive(Default)]
pub struct Panel {
    pub status: Status,
    /// Sito della scheda in uso, vuoto se non e' una pagina web.
    pub site: String,
    /// Connessione protetta: altrove le password non si inseriscono.
    pub safe: bool,
    pub items: Vec<Login>,
    /// Voci in tutto il vault.
    pub total: usize,
    pub query: String,
    /// Perche' l'ultima compilazione non e' riuscita.
    pub note: String,
    /// Voce evidenziata: Invio sceglie questa.
    pub(crate) sel: usize,
    pub(crate) fresh: bool,
}

/// Piccolo riquadro accanto al campo di accesso, quando non si puo' compilare da soli.
#[derive(Clone)]
pub struct Card {
    pub tab: u64,
    /// Campo a cui si riferisce, in punti della finestra.
    pub at: egui::Rect,
    pub site: String,
    pub kind: CardKind,
}

#[derive(Clone, PartialEq, Eq)]
pub enum CardKind {
    /// Piu' voci per lo stesso sito e nessuna scelta precedente.
    Choose(Vec<Login>),
    /// RustPass chiuso, bloccato o senza consenso.
    Status(Status),
}

/// Cosa succede scegliendo un'estensione dall'elenco.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtOpen {
    /// Non ha nulla da aprire: lavora da sola nelle pagine.
    Nothing,
    Page(String),
    /// RustPass: il riquadro delle password.
    Passwords,
}
