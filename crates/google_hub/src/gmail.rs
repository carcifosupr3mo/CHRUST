use crate::http::{Api, GoogleError, Result};
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq)]
pub struct ThreadSummary {
    pub id: String,
    pub from: String,
    pub subject: String,
    pub snippet: String,
    pub date_ms: i64,
    pub unread: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct HistoryDelta {
    pub new_messages: usize,
    pub latest_history_id: String,
}

pub fn parse_unread(v: &Value) -> u32 {
    v["threadsUnread"].as_u64().unwrap_or(0) as u32
}

pub fn parse_thread(v: &Value) -> Option<ThreadSummary> {
    let id = v["id"].as_str()?.to_string();
    let messages = v["messages"].as_array()?;
    let last = messages.last()?;
    let header = |name: &str| -> String {
        last["payload"]["headers"]
            .as_array()
            .and_then(|hs| {
                hs.iter().find(|h| {
                    h["name"]
                        .as_str()
                        .is_some_and(|n| n.eq_ignore_ascii_case(name))
                })
            })
            .and_then(|h| h["value"].as_str())
            .unwrap_or_default()
            .to_string()
    };
    let unread = messages.iter().any(|m| {
        m["labelIds"]
            .as_array()
            .is_some_and(|l| l.iter().any(|x| x == "UNREAD"))
    });
    Some(ThreadSummary {
        id,
        from: header("From"),
        subject: header("Subject"),
        snippet: v["snippet"]
            .as_str()
            .or_else(|| last["snippet"].as_str())
            .unwrap_or_default()
            .to_string(),
        date_ms: last["internalDate"]
            .as_str()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        unread,
    })
}

pub fn parse_history(v: &Value) -> HistoryDelta {
    let added = v["history"]
        .as_array()
        .map(|hs| {
            hs.iter()
                .map(|h| {
                    h["messagesAdded"]
                        .as_array()
                        .map(|m| {
                            m.iter()
                                .filter(|x| {
                                    x["message"]["labelIds"]
                                        .as_array()
                                        .is_some_and(|l| l.iter().any(|y| y == "INBOX"))
                                })
                                .count()
                        })
                        .unwrap_or(0)
                })
                .sum()
        })
        .unwrap_or(0);
    HistoryDelta {
        new_messages: added,
        latest_history_id: v["historyId"].as_str().unwrap_or_default().to_string(),
    }
}

pub fn unread_count(api: &Api) -> Result<u32> {
    let v = api.get_json(&format!("{}/users/me/labels/INBOX", api.ep.gmail))?;
    Ok(parse_unread(&v))
}

pub fn profile_history_id(api: &Api) -> Result<String> {
    let v = api.get_json(&format!("{}/users/me/profile", api.ep.gmail))?;
    v["historyId"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| GoogleError::Parse("historyId mancante".into()))
}

pub fn inbox_threads(api: &Api, max: usize) -> Result<Vec<ThreadSummary>> {
    let list = api.get_json(&format!(
        "{}/users/me/threads?{}",
        api.ep.gmail,
        crate::query(&[("labelIds", "INBOX"), ("maxResults", &max.to_string())])
    ))?;
    let ids: Vec<String> = list["threads"]
        .as_array()
        .map(|t| {
            t.iter()
                .filter_map(|x| x["id"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let url = format!(
            "{}/users/me/threads/{}?format=metadata&metadataHeaders=From&metadataHeaders=Subject",
            api.ep.gmail,
            crate::encode(&id)
        );
        if let Some(t) = parse_thread(&api.get_json(&url)?) {
            out.push(t);
        }
    }
    Ok(out)
}

fn modify(api: &Api, thread: &str, remove: &str) -> Result<()> {
    api.send_json(
        "POST",
        &format!(
            "{}/users/me/threads/{}/modify",
            api.ep.gmail,
            crate::encode(thread)
        ),
        json!({ "removeLabelIds": [remove] }),
    )
    .map(|_| ())
}

pub fn mark_read(api: &Api, thread: &str) -> Result<()> {
    modify(api, thread, "UNREAD")
}

pub fn archive(api: &Api, thread: &str) -> Result<()> {
    modify(api, thread, "INBOX")
}

/// Cambiamenti dopo `start`; `None` se l'id e troppo vecchio (serve una sincronizzazione completa).
pub fn history_since(api: &Api, start: &str) -> Result<Option<HistoryDelta>> {
    let url = format!(
        "{}/users/me/history?{}",
        api.ep.gmail,
        crate::query(&[
            ("startHistoryId", start),
            ("historyTypes", "messageAdded"),
            ("labelId", "INBOX"),
        ])
    );
    match api.get_json(&url) {
        Ok(v) => Ok(Some(parse_history(&v))),
        Err(GoogleError::Http { status: 404, .. }) => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn thread_url(email: &str, id: &str) -> String {
    format!(
        "https://mail.google.com/mail/u/{}/#inbox/{}",
        crate::encode(email),
        id
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_thread_metadata() {
        let v = json!({
            "id": "t1", "snippet": "Ciao mondo",
            "messages": [
                {"labelIds": ["INBOX"], "internalDate": "1000", "payload": {"headers": []}},
                {"labelIds": ["INBOX", "UNREAD"], "internalDate": "2000", "payload": {"headers": [
                    {"name": "From", "value": "Mario <m@example.org>"},
                    {"name": "subject", "value": "Oggetto"}]}}
            ]
        });
        let t = parse_thread(&v).unwrap();
        assert_eq!(t.from, "Mario <m@example.org>");
        assert_eq!(t.subject, "Oggetto");
        assert_eq!(t.date_ms, 2000);
        assert!(t.unread);
        assert!(parse_thread(&json!({"id": "x"})).is_none());
    }

    #[test]
    fn parses_history_and_unread() {
        let v = json!({"historyId": "99", "history": [
            {"messagesAdded": [{"message": {"labelIds": ["INBOX"]}}, {"message": {"labelIds": ["SENT"]}}]},
            {"messagesAdded": [{"message": {"labelIds": ["INBOX", "UNREAD"]}}]}
        ]});
        assert_eq!(
            parse_history(&v),
            HistoryDelta {
                new_messages: 2,
                latest_history_id: "99".into()
            }
        );
        assert_eq!(parse_unread(&json!({"threadsUnread": 7})), 7);
        assert_eq!(parse_history(&json!({"historyId": "5"})).new_messages, 0);
    }
}
