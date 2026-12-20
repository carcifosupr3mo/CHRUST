use crate::http::{Api, Result};
use crate::timefmt::parse_rfc3339;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub id: String,
    pub summary: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub all_day: bool,
    pub meet_url: Option<String>,
    pub link: String,
}

fn when(v: &Value) -> Option<(i64, bool)> {
    if let Some(dt) = v["dateTime"].as_str() {
        return parse_rfc3339(dt).map(|t| (t, false));
    }
    v["date"]
        .as_str()
        .and_then(parse_rfc3339)
        .map(|t| (t, true))
}

pub fn parse_events(v: &Value) -> Vec<Event> {
    v["items"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter(|e| e["status"] != "cancelled")
                .filter_map(|e| {
                    let (start_ms, all_day) = when(&e["start"])?;
                    let (end_ms, _) = when(&e["end"])?;
                    let meet = e["hangoutLink"].as_str().map(str::to_string).or_else(|| {
                        e["conferenceData"]["entryPoints"].as_array().and_then(|p| {
                            p.iter()
                                .find(|x| x["entryPointType"] == "video")
                                .and_then(|x| x["uri"].as_str().map(str::to_string))
                        })
                    });
                    Some(Event {
                        id: e["id"].as_str()?.to_string(),
                        summary: e["summary"]
                            .as_str()
                            .unwrap_or("(senza titolo)")
                            .to_string(),
                        start_ms,
                        end_ms,
                        all_day,
                        meet_url: meet,
                        link: e["htmlLink"].as_str().unwrap_or_default().to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn rfc3339_utc(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Eventi del calendario principale nell'intervallo `[from_ms, to_ms)`.
pub fn events_between(api: &Api, from_ms: i64, to_ms: i64) -> Result<Vec<Event>> {
    let (min, max) = (rfc3339_utc(from_ms), rfc3339_utc(to_ms));
    let url = format!(
        "{}/calendars/primary/events?{}",
        api.ep.calendar,
        crate::query(&[
            ("timeMin", &min),
            ("timeMax", &max),
            ("singleEvents", "true"),
            ("orderBy", "startTime"),
            ("maxResults", "50"),
        ])
    );
    Ok(parse_events(&api.get_json(&url)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_events_with_meet_and_all_day() {
        let v = json!({"items": [
            {"id": "a", "summary": "Riunione", "htmlLink": "https://x",
             "start": {"dateTime": "2024-02-29T10:00:00+01:00"}, "end": {"dateTime": "2024-02-29T11:00:00+01:00"},
             "hangoutLink": "https://meet.google.com/abc-defg-hij"},
            {"id": "b", "start": {"date": "2024-03-01"}, "end": {"date": "2024-03-02"}},
            {"id": "c", "status": "cancelled", "start": {"date": "2024-03-01"}, "end": {"date": "2024-03-02"}},
            {"id": "d", "start": {"dateTime": "bad"}, "end": {"dateTime": "bad"}}
        ]});
        let ev = parse_events(&v);
        assert_eq!(ev.len(), 2);
        assert_eq!(
            ev[0].meet_url.as_deref(),
            Some("https://meet.google.com/abc-defg-hij")
        );
        assert_eq!(ev[0].start_ms, 1_709_197_200_000);
        assert!(ev[1].all_day);
        assert_eq!(ev[1].summary, "(senza titolo)");
    }

    #[test]
    fn formats_utc_timestamps() {
        assert_eq!(rfc3339_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339_utc(1_709_211_900_000), "2024-02-29T13:05:00Z");
        assert_eq!(
            parse_rfc3339(&rfc3339_utc(1_709_211_900_000)),
            Some(1_709_211_900_000)
        );
    }
}
