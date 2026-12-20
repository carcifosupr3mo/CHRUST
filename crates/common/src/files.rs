//! Classificazione dei file scaricati (condivisa da motore e interfaccia).

/// Estensioni che Windows puo' eseguire (o montare/aprire con macro): il download richiede
/// una conferma esplicita e l'elenco download non offre "Apri", come in Chrome/Edge.
const RISKY_EXTENSIONS: &[&str] = &[
    "exe",
    "msi",
    "msix",
    "msixbundle",
    "appx",
    "appxbundle",
    "appinstaller",
    "application",
    "bat",
    "cmd",
    "com",
    "scr",
    "pif",
    "cpl",
    "dll",
    "sys",
    "drv",
    "ocx",
    "ps1",
    "psm1",
    "psd1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "wsc",
    "hta",
    "jar",
    "lnk",
    "url",
    "scf",
    "reg",
    "msp",
    "mst",
    "inf",
    "iso",
    "img",
    "vhd",
    "vhdx",
    "gadget",
    "chm",
    "xll",
    "docm",
    "xlsm",
    "pptm",
    "dotm",
    "xlam",
    "ppam",
    "settingcontent-ms",
    "library-ms",
    "search-ms",
    "msc",
    "diagcab",
    "appref-ms",
    "psc1",
    "msh",
    "msh1",
    "msh2",
    "mshxml",
    "msh1xml",
    "msh2xml",
    "vb",
    "ws",
    "cab",
    "py",
    "pyw",
    "pyc",
    "wll",
    "sct",
    "iqy",
    "slk",
    "mdb",
    "mde",
    "accde",
    "ade",
    "adp",
    "mda",
    "mam",
    "crx",
    "xbap",
    "ins",
    "isp",
    "its",
    "job",
    "mau",
    "pcd",
    "plg",
    "shb",
    "shs",
    "xnk",
    "website",
];

/// True se il nome file ha un'estensione eseguibile (Windows ignora punti e spazi finali).
pub fn is_risky_file(name: &str) -> bool {
    let n = name.trim_end_matches(['.', ' ']).to_ascii_lowercase();
    n.rsplit_once('.')
        .is_some_and(|(_, ext)| RISKY_EXTENSIONS.contains(&ext))
}

#[cfg(test)]
mod tests {
    use super::is_risky_file;

    #[test]
    fn executables_are_risky() {
        for n in [
            "setup.exe",
            "SETUP.EXE",
            "a.msi",
            "x.ps1",
            "run.bat",
            "evil.exe.",
            "evil.exe  ",
            "doc.pdf.js",
            "img.iso",
            "m.docm",
            "console.msc",
            "fix.diagcab",
            "app.appref-ms",
            "tool.py",
            "web.iqy",
        ] {
            assert!(is_risky_file(n), "{n}");
        }
        for n in [
            "report.pdf",
            "photo.jpg",
            "data.zip",
            "exe",
            "song.mp3",
            "notes.txt",
            "",
        ] {
            assert!(!is_risky_file(n), "{n}");
        }
    }
}
