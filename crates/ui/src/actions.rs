//! Actions emitted by the UI and applied by the application (UI -> engine/model).

use crate::model::{NativePage, TabId};

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    NewTab,
    CloseTab(TabId),
    /// Apre una nuova finestra di Chrust (Ctrl+N, menu, nuovo avvio con Chrust gia' aperto).
    NewWindow,
    /// Scelta nel menu immagine (clic destro su una foto nella pagina).
    ImageMenu {
        cmd: ImageCmd,
        src: String,
    },
    /// "Solo HTTPS": apri comunque il sito in http (dopo l'avviso).
    HttpsAllow {
        tab: TabId,
        url: String,
        host: String,
    },
    /// Sposta la scheda in una nuova finestra (trascinata fuori o dal menu).
    DetachTab(TabId),
    CloseActive,
    ReopenTab,
    Activate(TabId),
    NextTab,
    PrevTab,
    NthTab(usize),
    Navigate {
        input: String,
        new_tab: bool,
        split: bool,
    },
    Back,
    Forward,
    Reload {
        hard: bool,
    },
    Stop,
    Home,
    ToggleTheme,
    ToggleLayout,
    ToggleSplit,
    SwapSplit,
    /// Aggiunge un riquadro alla vista divisa (con una nuova scheda).
    AddSplitPane,
    /// Chiude il riquadro con questo indice (la scheda resta aperta).
    ClosePane(usize),
    /// Mostra la scheda nel secondo riquadro della vista divisa.
    OpenInSplit(TabId),
    DuplicateTab(TabId),
    /// Piano del centro di comando, gia' mostrato in anteprima.
    RunPlan(Vec<crate::command::Step>),
    /// Riapre la pagina con un'altra identita' ("" = quella del workspace, "new" = temporanea);
    /// `beside`: in una nuova scheda affiancata, lasciando questa com'e'.
    ReopenAs {
        tab: TabId,
        identity: String,
        beside: bool,
    },
    TogglePin(TabId),
    ToggleMute(TabId),
    CloseOthers(TabId),
    CloseRight(TabId),
    MoveTab {
        from: usize,
        to: usize,
    },
    DevTools,
    Print,
    ViewSource,
    Zoom(ZoomOp),
    FindNext {
        text: String,
        forward: bool,
    },
    FindClose,
    ToggleFullscreen,
    FocusUrlBar,
    /// Reload a crashed tab (recreates its WebView).
    Recover(TabId),
    /// Soft-suspend a tab (resource monitor).
    FreezeTab(TabId),
    /// Destroy the WebView of a tab, keeping the tab (resource monitor).
    HibernateTab(TabId),
    /// Hibernate every eligible background tab now.
    HibernateInactive,
    OpenMonitor,
    SwitchWorkspace(String),
    /// Ctrl+Alt+1..9 (1-based).
    WorkspaceNth(usize),
    NewWorkspace,
    /// Ad blocker on/off for the site of the active tab.
    ToggleShield,
    /// Dark mode for the site of the active tab (Off -> Auto -> Force).
    CycleDarkMode,
    OpenThemeEditor,
    OpenUserScriptsFolder,
    ReloadUserScripts,
    /// Persist UI customization preferences (`model.ui_cfg`) to `settings.toml`.
    SaveUiPrefs,
    /// Salva subito la sessione (es. colore di un gruppo cambiato).
    SaveSession,
    /// Sposta una scheda in un gruppo (vuoto = nessuno).
    SetGroup(TabId, String),
    /// Rinomina un gruppo; `to` vuoto = lo scioglie.
    RenameGroup {
        from: String,
        to: String,
    },
    /// Riapre le schede di un gruppo salvato.
    OpenGroup(String),
    /// Dimentica un gruppo salvato (le schede aperte restano).
    ForgetGroup(String),
    /// Uscita vera dall'app (la X della finestra invece nasconde nell'area di notifica).
    Quit,
    /// Popup aggiornamento: scarica e installa la nuova versione.
    UpdateInstall,
    /// Popup aggiornamento: "Piu' tardi" (nasconde fino al prossimo avvio).
    UpdateLater,
    /// Popup aggiornamento: interrompe il download in corso.
    UpdateCancel,
    /// Cerca subito una nuova versione (Impostazioni).
    UpdateCheckNow,
    /// Risposta alla barra "il sito vuole inviarti notifiche".
    AnswerNotifications {
        tab: TabId,
        allow: bool,
    },
    /// Risposta alla barra "file eseguibile: scaricarlo comunque?".
    AnswerDownload {
        id: u64,
        allow: bool,
    },
    OpenPage(NativePage),
    BookmarkToggle,
    ToggleBookmarksBar,
    BookmarkRemove(String),
    BookmarkRename {
        id: String,
        title: String,
    },
    BookmarkAddFolder(String),
    HistoryQuery(String),
    HistoryDelete(i64),
    HistoryClear,
    DownloadsClear,
    DownloadReveal(String),
    /// Apre un file scaricato con il programma predefinito (mai per gli eseguibili).
    DownloadOpen(String),
    /// Ripete un download non riuscito (solo URL http/https).
    DownloadRetry(String),
    /// Annulla un download in corso (percorso finale).
    DownloadCancel(String),
    ImportBrowser {
        browser: String,
        profile_dir: String,
        bookmarks: bool,
        history: bool,
    },
    VaultCreate(String),
    VaultUnlock(String),
    VaultHello,
    VaultLock,
    VaultSetHello(bool),
    VaultAdd {
        name: String,
        url: String,
        username: String,
        password: String,
        note: String,
    },
    VaultDelete(String),
    VaultCopy {
        id: String,
        password: bool,
    },
    VaultGenerate {
        length: u8,
        symbols: bool,
    },
    VaultImportCsv(String),
    VaultFillWith(String),
    VaultSavePending,
    VaultDismissPending,
    CopyText(String),
    /// Come `CopyText`, per una password: fuori dalla cronologia degli appunti e a tempo.
    CopySecret(String),
    ClipboardPaste {
        home: bool,
        go: bool,
    },
    GoogleToggleSidebar,
    SettingsSet {
        key: String,
        value: String,
    },
    OpenAppearance,
    OpenFolder(String),
    GoogleConnect {
        client_id: String,
        client_secret: String,
    },
    GoogleDisconnect,
    GoogleRefresh,
    GmailMarkRead(String),
    GmailArchive(String),
    DriveSearch(String),
    TaskAdd {
        list: String,
        title: String,
    },
    TaskComplete {
        list: String,
        task: String,
    },
    TaskDelete {
        list: String,
        task: String,
    },
    NoteSave(String),
    SyncEnable(String),
    SyncNow,
    SyncDisable,
    /// Comando generico dalle pagine native (selettori file, workspace, liste filtri...).
    Cmd {
        name: String,
        arg: String,
    },
    /// Richiesta in background dei suggerimenti live per la query.
    SuggestFetch(String),
}

impl Action {
    pub fn cmd(name: &str, arg: impl Into<String>) -> Self {
        Action::Cmd {
            name: name.into(),
            arg: arg.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoomOp {
    In,
    Out,
    Reset,
}

/// Effetto di una scorciatoia (`crate::shortcuts`): un'azione per l'app o un pannello della finestra.
#[derive(Debug, Clone, PartialEq)]
pub enum KeyOutcome {
    Do(Action),
    OpenPalette,
    OpenFind,
}

/// Voci del menu immagine (`menu-contestuale-immagine.png`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageCmd {
    Open,
    Save,
    Copy,
    CopyAddress,
    Search,
}
