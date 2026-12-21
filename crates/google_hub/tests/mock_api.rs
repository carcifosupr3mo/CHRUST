use google_hub::http::{Backoff, Http};
use google_hub::mock::MockServer;
use google_hub::oauth::{self, ClientCreds};
use google_hub::{Api, Endpoints, GoogleError, calendar, drive, gmail, tasks};

fn setup() -> (MockServer, Http, Endpoints) {
    let m = MockServer::start().unwrap();
    let ep = Endpoints::all_on(&m.base);
    let mut http = Http::default();
    http.backoff = Backoff {
        attempts: 3,
        base_ms: 0,
        max_ms: 0,
    };
    (m, http, ep)
}

fn creds() -> ClientCreds {
    ClientCreds {
        client_id: "cid".into(),
        client_secret: "sec".into(),
    }
}

#[test]
fn appdata_files_are_created_updated_listed_and_deleted() {
    let (m, http, ep) = setup();
    let store = m.appdata();
    let api = Api::new(http, ep, "AT".into());
    let bytes: Vec<u8> = (0..=255).collect();
    assert_eq!(drive::appdata_find(&api, "uno.bin").unwrap(), None);
    let id = drive::appdata_write(&api, "uno.bin", None, bytes.clone()).unwrap();
    drive::appdata_write(&api, "due.bin", None, vec![1]).unwrap();
    assert_eq!(
        drive::appdata_find(&api, "uno.bin").unwrap(),
        Some(id.clone())
    );
    assert_eq!(drive::appdata_read(&api, &id).unwrap(), bytes);
    drive::appdata_write(&api, "uno.bin", Some(&id), vec![9]).unwrap();
    assert_eq!(store.lock().unwrap().read("uno.bin"), Some(vec![9]));
    assert_eq!(drive::appdata_files(&api, None).unwrap().len(), 2);
    drive::appdata_delete(&api, &id).unwrap();
    assert_eq!(store.lock().unwrap().names(), ["due.bin"]);
    // oltre i 10 MB predefiniti del client HTTP
    let big = vec![7u8; 11 * 1024 * 1024];
    store.lock().unwrap().write("grande.bin", big.clone());
    let id = drive::appdata_find(&api, "grande.bin").unwrap().unwrap();
    assert_eq!(drive::appdata_read(&api, &id).unwrap().len(), big.len());
}

#[test]
fn code_exchange_sends_pkce_verifier_and_parses_tokens() {
    let (m, http, ep) = setup();
    m.respond(
        "POST",
        "/token",
        200,
        r#"{"access_token":"A1","refresh_token":"R1","expires_in":3600}"#,
    );
    let t = oauth::exchange_code(
        &http,
        &ep,
        &creds(),
        "the-code",
        "the-verifier",
        "http://127.0.0.1:9",
    )
    .unwrap();
    assert_eq!(t.access, "A1");
    assert_eq!(t.refresh.as_deref(), Some("R1"));
    let req = &m.requests()[0];
    assert!(req.body.contains("grant_type=authorization_code"));
    assert!(req.body.contains("code_verifier=the-verifier"));
    assert!(req.body.contains("code=the-code"));
}

#[test]
fn refresh_keeps_refresh_token_and_revoked_maps_to_unauthorized() {
    let (m, http, ep) = setup();
    m.respond(
        "POST",
        "/token",
        200,
        r#"{"access_token":"A2","expires_in":3600}"#,
    );
    let t = oauth::refresh(&http, &ep, &creds(), "R1").unwrap();
    assert_eq!(t.access, "A2");
    assert_eq!(t.refresh.as_deref(), Some("R1"));

    let (m, http, ep) = setup();
    m.respond("POST", "/token", 400, r#"{"error":"invalid_grant"}"#);
    assert!(matches!(
        oauth::refresh(&http, &ep, &creds(), "R1"),
        Err(GoogleError::Unauthorized)
    ));
}

#[test]
fn gmail_unread_and_authorization_header() {
    let (m, http, ep) = setup();
    m.respond(
        "GET",
        "/gmail/users/me/labels/INBOX",
        200,
        r#"{"threadsUnread":4}"#,
    );
    let api = Api::new(http, ep, "tok".into());
    assert_eq!(gmail::unread_count(&api).unwrap(), 4);
    assert_eq!(m.requests()[0].authorization.as_deref(), Some("Bearer tok"));
}

#[test]
fn status_401_403_and_429_are_mapped() {
    let (m, http, ep) = setup();
    m.respond("GET", "/gmail/users/me/labels/INBOX", 401, "{}");
    let api = Api::new(http, ep, "t".into());
    assert!(matches!(
        gmail::unread_count(&api),
        Err(GoogleError::Unauthorized)
    ));

    let (m, http, ep) = setup();
    m.respond(
        "GET",
        "/gmail/users/me/labels/INBOX",
        403,
        r#"{"error":"insufficientPermissions"}"#,
    );
    let api = Api::new(http, ep, "t".into());
    assert!(matches!(
        gmail::unread_count(&api),
        Err(GoogleError::Forbidden(_))
    ));

    let (m, http, ep) = setup();
    m.respond("GET", "/gmail/users/me/labels/INBOX", 429, "{}");
    let api = Api::new(http, ep, "t".into());
    assert!(matches!(
        gmail::unread_count(&api),
        Err(GoogleError::RateLimited { .. })
    ));
    assert_eq!(m.requests().len(), 3, "429 va ripetuto fino al limite");
}

#[test]
fn transient_500_is_retried_then_succeeds() {
    let (m, http, ep) = setup();
    m.respond("GET", "/gmail/users/me/labels/INBOX", 503, "{}");
    m.respond(
        "GET",
        "/gmail/users/me/labels/INBOX",
        200,
        r#"{"threadsUnread":1}"#,
    );
    let api = Api::new(http, ep, "t".into());
    assert_eq!(gmail::unread_count(&api).unwrap(), 1);
    assert_eq!(m.requests().len(), 2);
}

#[test]
fn offline_is_reported() {
    let ep = Endpoints::all_on("http://127.0.0.1:1");
    let mut http = Http::default();
    http.backoff.attempts = 1;
    let api = Api::new(http, ep, "t".into());
    assert!(matches!(
        gmail::unread_count(&api),
        Err(GoogleError::Offline(_))
    ));
}

#[test]
fn gmail_threads_archive_and_incremental_history() {
    let (m, http, ep) = setup();
    m.respond(
        "GET",
        "/gmail/users/me/threads",
        200,
        r#"{"threads":[{"id":"t1"}]}"#,
    );
    m.respond(
        "GET",
        "/gmail/users/me/threads/t1",
        200,
        r#"{"id":"t1","snippet":"s","messages":[{"labelIds":["INBOX","UNREAD"],"internalDate":"5","payload":{"headers":[{"name":"From","value":"a@b.c"},{"name":"Subject","value":"Hi"}]}}]}"#,
    );
    m.respond("POST", "/gmail/users/me/threads/t1/modify", 200, "{}");
    m.respond("GET", "/gmail/users/me/history", 404, "{}");
    let api = Api::new(http, ep, "t".into());
    let th = gmail::inbox_threads(&api, 20).unwrap();
    assert_eq!(th.len(), 1);
    assert!(th[0].unread);
    gmail::archive(&api, "t1").unwrap();
    let post = m
        .requests()
        .into_iter()
        .find(|r| r.method == "POST")
        .unwrap();
    assert!(post.body.contains("INBOX"));
    assert_eq!(gmail::history_since(&api, "1").unwrap(), None);
}

#[test]
fn calendar_drive_tasks_roundtrip() {
    let (m, http, ep) = setup();
    m.respond(
        "GET",
        "/calendar/calendars/primary/events",
        200,
        r#"{"items":[{"id":"e","summary":"S","start":{"dateTime":"2024-02-29T10:00:00Z"},"end":{"dateTime":"2024-02-29T11:00:00Z"},"hangoutLink":"https://meet.google.com/x"}]}"#,
    );
    m.respond(
        "GET",
        "/drive/files",
        200,
        r#"{"files":[{"id":"f","name":"Doc","webViewLink":"https://d/f"}]}"#,
    );
    m.respond(
        "GET",
        "/tasks/users/@me/lists",
        200,
        r#"{"items":[{"id":"L","title":"T"}]}"#,
    );
    m.respond(
        "POST",
        "/tasks/lists/L/tasks",
        200,
        r#"{"id":"n","title":"Nuova","status":"needsAction"}"#,
    );
    m.respond("DELETE", "/tasks/lists/L/tasks/n", 204, "");
    let api = Api::new(http, ep, "t".into());
    let ev = calendar::events_between(&api, 0, 86_400_000).unwrap();
    assert_eq!(ev[0].meet_url.as_deref(), Some("https://meet.google.com/x"));
    assert_eq!(drive::search(&api, "o'x", 10).unwrap()[0].name, "Doc");
    let reqs = m.requests();
    let q = &reqs
        .iter()
        .find(|r| r.path == "/drive/files")
        .unwrap()
        .query;
    assert!(q.contains("%5C%27"), "apice escapato: {q}");
    let lists = tasks::lists(&api).unwrap();
    let t = tasks::add(&api, &lists[0].id, "Nuova").unwrap();
    assert_eq!(t.id, "n");
    tasks::delete(&api, "L", "n").unwrap();
}

#[test]
fn a_new_file_is_created_with_its_content_in_one_request() {
    let (m, http, ep) = setup();
    m.respond("POST", "/upload/files", 200, r#"{"id":"F1"}"#);
    let api = Api::new(http, ep, "t".into());
    let id = drive::appdata_write(&api, "sync.bin", None, b"payload".to_vec()).unwrap();
    assert_eq!(id, "F1");
    let reqs = m.requests();
    assert_eq!(reqs.len(), 1);
    assert!(reqs[0].query.contains("uploadType=multipart"));
    assert!(reqs[0].body.contains("appDataFolder") && reqs[0].body.contains("payload"));
}

#[test]
fn listings_follow_the_pages_and_keep_same_names_in_order() {
    let (m, http, ep) = setup();
    let store = m.appdata();
    let api = Api::new(http, ep, "t".into());
    {
        let mut s = store.lock().unwrap();
        s.page = 2;
        for i in 0..5u8 {
            s.add("doppio.bin", vec![i; usize::from(i)]);
        }
    }
    let all = drive::appdata_files(&api, Some("doppio.bin")).unwrap();
    assert_eq!(all.len(), 5);
    assert!(all[0].empty && !all[1].empty);
    assert_eq!(
        drive::appdata_find(&api, "doppio.bin").unwrap(),
        Some(all[0].id.clone())
    );
}
