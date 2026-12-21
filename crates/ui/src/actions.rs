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

/// Maps a Windows virtual-key press (from the page, `AcceleratorKeyPressed`) to an action.
/// UI-only shortcuts (`Ctrl+K`, `Ctrl+F`, `Ctrl+L`) are returned as `Special`.
#[derive(Debug, Clone, PartialEq)]
pub enum KeyOutcome {
    Do(Action),
    OpenPalette,
    OpenFind,
}

pub fn action_for_vk(vk: u32, ctrl: bool, shift: bool, alt: bool) -> Option<KeyOutcome> {
    use KeyOutcome::*;
    let letter = |c: char| vk == c as u32;
    let digit = (0x31..=0x39).contains(&vk);
    Some(match (ctrl, shift, alt) {
        (true, false, false) if letter('T') => Do(Action::NewTab),
        (true, false, false) if letter('N') => Do(Action::NewWindow),
        (true, false, false) if letter('W') => Do(Action::CloseActive),
        (true, false, false) if letter('L') => Do(Action::FocusUrlBar),
        (true, false, false) if letter('K') => OpenPalette,
        (true, false, false) if letter('F') => OpenFind,
        (true, false, false) if letter('R') => Do(Action::Reload { hard: false }),
        (true, false, false) if vk == 0x74 => Do(Action::Reload { hard: true }),
        (true, false, false) if vk == 0x09 => Do(Action::NextTab),
        (true, false, true) if digit => Do(Action::WorkspaceNth((vk - 0x30) as usize)),
        (true, false, false) if digit => Do(Action::NthTab((vk - 0x30) as usize)),
        (true, false, false) if vk == 0xBB => Do(Action::Zoom(ZoomOp::In)),
        (true, false, false) if vk == 0xBD => Do(Action::Zoom(ZoomOp::Out)),
        (true, false, false) if vk == 0x30 => Do(Action::Zoom(ZoomOp::Reset)),
        (true, false, false) if letter('B') => Do(Action::GoogleToggleSidebar),
        (true, false, false) if letter('H') => Do(Action::OpenPage(NativePage::History)),
        (true, false, false) if letter('J') => Do(Action::OpenPage(NativePage::Downloads)),
        (true, false, false) if letter('D') => Do(Action::BookmarkToggle),
        (true, true, false) if letter('O') => Do(Action::OpenPage(NativePage::Bookmarks)),
        (true, true, false) if letter('B') => Do(Action::ToggleBookmarksBar),
        (true, true, false) if letter('L') => Do(Action::OpenPage(NativePage::Passwords)),
        (true, true, false) if letter('T') => Do(Action::ReopenTab),
        (true, true, false) if letter('S') => Do(Action::ToggleSplit),
        (true, true, false) if letter('V') => Do(Action::ToggleLayout),
        (true, true, false) if vk == 0x09 => Do(Action::PrevTab),
        (false, false, true) if vk == 0x25 => Do(Action::Back),
        (false, false, true) if vk == 0x27 => Do(Action::Forward),
        (false, false, true) if letter('D') => Do(Action::FocusUrlBar),
        (false, false, false) if vk == 0x74 => Do(Action::Reload { hard: false }),
        (false, false, false) if vk == 0x75 => Do(Action::FocusUrlBar),
        (false, false, false) if vk == 0x7A => Do(Action::ToggleFullscreen),
        (false, false, false) if vk == 0x7B => Do(Action::DevTools),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_core_shortcuts() {
        assert_eq!(
            action_for_vk('T' as u32, true, false, false),
            Some(KeyOutcome::Do(Action::NewTab))
        );
        assert_eq!(
            action_for_vk('T' as u32, true, true, false),
            Some(KeyOutcome::Do(Action::ReopenTab))
        );
        assert_eq!(
            action_for_vk('K' as u32, true, false, false),
            Some(KeyOutcome::OpenPalette)
        );
        assert_eq!(
            action_for_vk(0x39, true, false, false),
            Some(KeyOutcome::Do(Action::NthTab(9)))
        );
        assert_eq!(action_for_vk('C' as u32, true, false, false), None);
    }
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
