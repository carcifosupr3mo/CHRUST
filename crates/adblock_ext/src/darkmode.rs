//! Forced dark mode for sites (§5.2): `PreferredColorScheme` first, CSS inversion as fallback.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DarkMode {
    /// Do not touch websites.
    #[default]
    Off,
    /// Ask sites for their dark theme (`prefers-color-scheme: dark`).
    Auto,
    /// Ask for the dark theme and invert pages that stay light.
    Force,
}

/// Inverts light pages; pages whose background is already dark are left alone.
pub const FORCE_DARK_SCRIPT: &str = r#"(function(){var done=false;function go(){if(done)return;done=true;
var el=document.body||document.documentElement;var c=getComputedStyle(el).backgroundColor;
var m=c.match(/[\d.]+/g);var l=1;if(m&&m.length>=3&&!(m.length>3&&parseFloat(m[3])===0)){l=(0.2126*m[0]+0.7152*m[1]+0.0722*m[2])/255}
if(l<0.35)return;
var s=document.createElement('style');s.setAttribute('data-chrust','forcedark');
s.textContent='html{filter:invert(1) hue-rotate(180deg)!important;background:#fff!important}img,video,picture,canvas,iframe,[style*="background-image"]{filter:invert(1) hue-rotate(180deg)!important}';
document.documentElement.appendChild(s)}
if(document.readyState==='loading'){document.addEventListener('DOMContentLoaded',go)}else{go()}})();"#;

/// Whether a site should be darkened, given the global mode and the per-site override list.
pub fn applies(mode: DarkMode, sites: &[String], host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    let listed = sites.iter().any(|s| {
        host == s.to_ascii_lowercase() || host.ends_with(&format!(".{}", s.to_ascii_lowercase()))
    });
    match mode {
        DarkMode::Off => listed,
        DarkMode::Auto | DarkMode::Force => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_and_per_site() {
        assert!(!applies(DarkMode::Off, &[], "a.test"));
        assert!(applies(DarkMode::Off, &["a.test".into()], "www.a.test"));
        assert!(applies(DarkMode::Force, &[], "b.test"));
    }

    #[test]
    fn script_is_nonempty() {
        assert!(FORCE_DARK_SCRIPT.contains("invert(1)"));
    }
}
