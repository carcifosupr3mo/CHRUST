//! Sanity checks against the real bundled filter lists.

use adblock_ext::{AdBlocker, blocker};

fn blocker_with_lists() -> AdBlocker {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/filters/");
    let read = |f: &str| std::fs::read_to_string(format!("{dir}{f}")).unwrap_or_default();
    let (a, b, c) = (
        read("easylist.txt"),
        read("easyprivacy.txt"),
        read("ublock-filters.txt"),
    );
    let ab = AdBlocker::new();
    ab.set_engine(blocker::build_engine([a.as_str(), b.as_str(), c.as_str()]));
    ab
}

#[test]
fn real_lists_block_known_ad_hosts() {
    let ab = blocker_with_lists();
    let page = "http://127.0.0.1:8080/ads.html";
    for (url, kind) in [
        ("http://ads.doubleclick.net/instream/ad_status.js", "script"),
        (
            "http://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "script",
        ),
        (
            "http://pagead2.googlesyndication.com/pagead/imgad?id=1",
            "image",
        ),
    ] {
        assert!(
            ab.should_block(url, page, kind),
            "not blocked: {url} ({kind})"
        );
    }
    assert!(!ab.should_block("http://127.0.0.1:8080/page1.html", page, "document"));
    assert!(!ab.should_block(
        "https://www.google.com/search?q=a",
        "https://www.google.com/",
        "xmlhttprequest"
    ));
}

#[test]
fn generic_cosmetic_selectors_from_classes() {
    let ab = blocker_with_lists();
    let page = "https://example.org/";
    let sel = ab.generic_selectors(page, &["ad--300".to_string()], &[]);
    assert_eq!(sel, vec![".ad--300".to_string()]);
    assert!(
        ab.generic_selectors(page, &["contenuto".to_string()], &[])
            .is_empty()
    );
}
