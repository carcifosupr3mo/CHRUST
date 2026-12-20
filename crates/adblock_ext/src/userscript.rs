//! Userscripts (Greasemonkey-style headers) and per-domain custom CSS.
//!
//! Each script becomes its own WebView2 "document created" script, so a broken script
//! never affects the others. Matching happens in the page (`location.href`).

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RunAt {
    Start,
    #[default]
    End,
    Idle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserScript {
    pub file: String,
    pub name: String,
    pub matches: Vec<String>,
    pub run_at: RunAt,
    pub code: String,
}

/// Parses the `// ==UserScript==` header. Scripts without `@match`/`@include` match nothing.
pub fn parse(file: &str, text: &str) -> UserScript {
    let mut name = file.trim_end_matches(".js").to_string();
    let mut matches = Vec::new();
    let mut run_at = RunAt::End;
    let mut inside = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with("// ==UserScript==") {
            inside = true;
            continue;
        }
        if l.starts_with("// ==/UserScript==") {
            break;
        }
        if !inside {
            continue;
        }
        let Some(rest) = l.strip_prefix("//") else {
            continue;
        };
        let rest = rest.trim();
        let Some(tag) = rest.strip_prefix('@') else {
            continue;
        };
        let (key, value) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
        let value = value.trim();
        match key {
            "name" if !value.is_empty() => name = value.to_string(),
            "match" | "include" if !value.is_empty() => matches.push(value.to_string()),
            "run-at" => {
                run_at = match value {
                    "document-start" => RunAt::Start,
                    "document-idle" => RunAt::Idle,
                    _ => RunAt::End,
                }
            }
            _ => {}
        }
    }
    UserScript {
        file: file.to_string(),
        name,
        matches,
        run_at,
        code: text.to_string(),
    }
}

/// `*` wildcard matching (`*` = any run of characters).
fn glob(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Chrome-style match pattern: `scheme://host/path`, `*` wildcards, `<all_urls>`.
pub fn match_pattern(pattern: &str, url: &str) -> bool {
    let Some((us, rest_u)) = url.split_once("://") else {
        return false;
    };
    if pattern == "<all_urls>" || pattern == "*" {
        return us == "http" || us == "https";
    }
    let Some((ps, rest_p)) = pattern.split_once("://") else {
        return false;
    };
    let scheme_ok = if ps == "*" {
        us == "http" || us == "https"
    } else {
        ps == us
    };
    if !scheme_ok {
        return false;
    }
    let (host_p, path_p) = match rest_p.find('/') {
        Some(i) => (&rest_p[..i], &rest_p[i..]),
        None => (rest_p, "/"),
    };
    let (host_u, path_u) = match rest_u.find(['/', '?', '#']) {
        Some(i) => (&rest_u[..i], &rest_u[i..]),
        None => (rest_u, "/"),
    };
    let host_u = host_u.rsplit('@').next().unwrap_or(host_u);
    let host_u = host_u
        .split(':')
        .next()
        .unwrap_or(host_u)
        .to_ascii_lowercase();
    let host_p = host_p.to_ascii_lowercase();
    let host_ok = if host_p == "*" {
        true
    } else if let Some(d) = host_p.strip_prefix("*.") {
        host_u == d || host_u.ends_with(&format!(".{d}"))
    } else {
        host_u == host_p
    };
    if !host_ok {
        return false;
    }
    let path_u = path_u.split('#').next().unwrap_or(path_u);
    let path_u = if path_u.starts_with('/') {
        path_u.to_string()
    } else {
        format!("/{path_u}")
    };
    glob(path_p, &path_u)
}

impl UserScript {
    pub fn applies_to(&self, url: &str) -> bool {
        self.matches.iter().any(|m| match_pattern(m, url))
    }

    /// JS source registered as a "document created" script.
    pub fn to_init_script(&self) -> String {
        let pats = json_array(&self.matches);
        let wrap = match self.run_at {
            RunAt::Start => "run();".to_string(),
            RunAt::End => "if(document.readyState==='loading'){document.addEventListener('DOMContentLoaded',run)}else{run()}".to_string(),
            RunAt::Idle => "if(document.readyState==='complete'){setTimeout(run,0)}else{addEventListener('load',function(){setTimeout(run,0)})}".to_string(),
        };
        format!(
            "(function(){{{MATCHER_JS}var P={pats};var ok=false;for(var i=0;i<P.length;i++){{if(__cm(P[i],location.href)){{ok=true;break}}}}if(!ok)return;var run=function(){{try{{\n{code}\n}}catch(e){{console.error('[Chrust userscript {name}]',e)}}}};{wrap}}})();",
            code = self.code,
            name = self.name.replace(['\'', '\\', '\n'], "_"),
        )
    }
}

const MATCHER_JS: &str = r#"function __g(p,t){var pi=0,ti=0,s=-1,m=0;while(ti<t.length){if(pi<p.length&&p[pi]==='*'){s=pi;m=ti;pi++}else if(pi<p.length&&p[pi]===t[ti]){pi++;ti++}else if(s>=0){pi=s+1;m++;ti=m}else return false}while(pi<p.length&&p[pi]==='*')pi++;return pi===p.length}
function __cm(pat,url){var u=/^([a-z]+):\/\/([^\/?#]*)([^#]*)/i.exec(url);if(!u)return false;if(pat==='<all_urls>'||pat==='*')return u[1]==='http'||u[1]==='https';var q=/^([^:]+):\/\/([^\/]*)(\/.*)?$/.exec(pat);if(!q)return false;var sc=q[1]==='*'?(u[1]==='http'||u[1]==='https'):q[1]===u[1];if(!sc)return false;var h=u[2].split('@').pop().split(':')[0].toLowerCase(),hp=q[2].toLowerCase();var ho=hp==='*'||(hp.indexOf('*.')===0?(h===hp.slice(2)||h.slice(-(hp.length-1))===hp.slice(1)):h===hp);if(!ho)return false;var path=u[3]||'/';if(path[0]!=='/')path='/'+path;return __g(q[3]||'/',path)}"#;

fn json_array(items: &[String]) -> String {
    let parts: Vec<String> = items.iter().map(|s| json_string(s)).collect();
    format!("[{}]", parts.join(","))
}

/// Minimal JSON string escaping (enough for URLs, CSS and script names).
pub fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' => out.push_str("\\u003c"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Custom CSS for a domain (`usercss/example.com.css`): applies to the domain and subdomains.
pub fn css_init_script(domain: &str, css: &str) -> String {
    let d = json_string(&domain.to_ascii_lowercase());
    let c = json_string(css);
    format!(
        "(function(){{var d={d},h=location.hostname.toLowerCase();if(!(h===d||h.slice(-(d.length+1))==='.'+d))return;var done=false;var go=function(){{if(done)return;done=true;var s=document.createElement('style');s.setAttribute('data-chrust','usercss');s.textContent={c};(document.head||document.documentElement).appendChild(s)}};if(document.readyState==='loading'){{document.addEventListener('DOMContentLoaded',go)}}else{{go()}}}})();"
    )
}

/// Reads every `*.js` file of `dir`, skipping names in `disabled`.
pub fn load_scripts(dir: &Path, disabled: &[String]) -> Vec<UserScript> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.ends_with(".js") || disabled.contains(&name) {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(e.path()) {
            out.push(parse(&name, &text));
        }
    }
    out.sort_by(|a, b| a.file.cmp(&b.file));
    out
}

/// Reads `*.css` files of `dir`; the file stem is the domain.
pub fn load_css(dir: &Path, disabled: &[String]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if let Some(domain) = name.strip_suffix(".css")
            && !disabled.contains(&name)
            && let Ok(css) = std::fs::read_to_string(e.path())
        {
            out.push((domain.to_string(), css));
        }
    }
    out.sort();
    out
}

/// All init scripts for the given directories (userscripts first, then CSS).
pub fn init_scripts(scripts: &[UserScript], css: &[(String, String)]) -> Vec<String> {
    let mut v: Vec<String> = scripts.iter().map(UserScript::to_init_script).collect();
    v.extend(css.iter().map(|(d, c)| css_init_script(d, c)));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_header() {
        let s = parse(
            "t.js",
            "// ==UserScript==\n// @name  My Script\n// @match https://*.example.com/a/*\n// @match *://other.test/*\n// @run-at document-start\n// ==/UserScript==\nconsole.log(1)",
        );
        assert_eq!(s.name, "My Script");
        assert_eq!(s.matches.len(), 2);
        assert_eq!(s.run_at, RunAt::Start);
    }

    #[test]
    fn match_patterns() {
        assert!(match_pattern(
            "https://*.example.com/a/*",
            "https://x.example.com/a/b?c=1"
        ));
        assert!(match_pattern(
            "https://*.example.com/*",
            "https://example.com/"
        ));
        assert!(!match_pattern(
            "https://*.example.com/*",
            "https://evilexample.com/"
        ));
        assert!(!match_pattern(
            "https://*.example.com/*",
            "http://x.example.com/"
        ));
        assert!(match_pattern(
            "*://other.test/*",
            "http://other.test:8080/p"
        ));
        assert!(match_pattern("<all_urls>", "https://any.test/x"));
        assert!(!match_pattern("<all_urls>", "file:///c:/x.html"));
        assert!(match_pattern(
            "http://127.0.0.1/*",
            "http://127.0.0.1:5000/page1.html"
        ));
        assert!(!match_pattern(
            "https://a.test/exact",
            "https://a.test/exact/more"
        ));
        assert!(match_pattern(
            "https://a.test/p*",
            "https://a.test/page#frag"
        ));
    }

    #[test]
    fn script_without_match_applies_nowhere() {
        let s = parse("n.js", "console.log(1)");
        assert!(!s.applies_to("https://a.test/"));
    }

    #[test]
    fn init_script_escapes_and_is_self_contained() {
        let s = parse(
            "q.js",
            "// ==UserScript==\n// @match https://a.test/*\n// ==/UserScript==\nwindow.__x = 1;",
        );
        let js = s.to_init_script();
        assert!(js.contains("https://a.test/*"));
        assert!(js.contains("window.__x = 1;"));
        let css = css_init_script("a.test", "body{color:red}</style>");
        assert!(css.contains("u003c/style>"));
    }

    #[test]
    fn loads_directory_and_honors_disabled() {
        let dir = std::env::temp_dir().join(format!("chrust-us-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("a.js"),
            "// ==UserScript==\n// @match *://*/*\n// ==/UserScript==\n1",
        )
        .unwrap();
        std::fs::write(dir.join("b.js"), "2").unwrap();
        std::fs::write(dir.join("a.test.css"), "p{}").unwrap();
        assert_eq!(load_scripts(&dir, &[]).len(), 2);
        assert_eq!(load_scripts(&dir, &["b.js".into()]).len(), 1);
        assert_eq!(
            load_css(&dir, &[]),
            vec![("a.test".to_string(), "p{}".to_string())]
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod dump {
    #[test]
    fn dump_script() {
        let u = super::parse(
            "a.user.js",
            "// ==UserScript==\n// @name selftest\n// @match *://*/*\n// @run-at document-start\n// ==/UserScript==\ndocument.documentElement.setAttribute('data-us','1');\n",
        );
        std::fs::write(std::env::temp_dir().join("us_dump.js"), u.to_init_script()).unwrap();
    }
}
