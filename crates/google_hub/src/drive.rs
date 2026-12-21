use crate::http::{Api, GoogleError, Result};
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq)]
pub struct DriveFile {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub link: String,
    pub modified: String,
}

pub fn parse_files(v: &Value) -> Vec<DriveFile> {
    v["files"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|f| {
                    Some(DriveFile {
                        id: f["id"].as_str()?.to_string(),
                        name: f["name"].as_str().unwrap_or_default().to_string(),
                        mime: f["mimeType"].as_str().unwrap_or_default().to_string(),
                        link: f["webViewLink"].as_str().unwrap_or_default().to_string(),
                        modified: f["modifiedTime"].as_str().unwrap_or_default().to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Escape per le stringhe tra apici nella sintassi `q` di Drive.
pub fn escape_q(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "\\'")
}

const FIELDS: &str = "files(id,name,mimeType,webViewLink,modifiedTime)";

pub fn search(api: &Api, text: &str, max: usize) -> Result<Vec<DriveFile>> {
    let t = escape_q(text);
    let q = format!("(name contains '{t}' or fullText contains '{t}') and trashed = false");
    let url = format!(
        "{}/files?{}",
        api.ep.drive,
        crate::query(&[
            ("q", &q),
            ("pageSize", &max.to_string()),
            ("fields", FIELDS),
            ("orderBy", "modifiedTime desc"),
        ])
    );
    Ok(parse_files(&api.get_json(&url)?))
}

pub fn recent(api: &Api, max: usize) -> Result<Vec<DriveFile>> {
    let url = format!(
        "{}/files?{}",
        api.ep.drive,
        crate::query(&[
            ("q", "trashed = false"),
            ("pageSize", &max.to_string()),
            ("fields", FIELDS),
            ("orderBy", "modifiedTime desc"),
        ])
    );
    Ok(parse_files(&api.get_json(&url)?))
}

/// File nella cartella applicativa nascosta (`appDataFolder`).
#[derive(Debug, Clone, PartialEq)]
pub struct AppFile {
    pub id: String,
    pub name: String,
    /// Creato ma mai riempito.
    pub empty: bool,
}

/// I file della cartella applicativa, dal piu' vecchio; con `name` solo quelli con quel nome.
/// Drive ne permette piu' di uno: l'ordine fa scegliere lo stesso a tutti i PC.
pub fn appdata_files(api: &Api, name: Option<&str>) -> Result<Vec<AppFile>> {
    let q = name.map(|n| format!("name = '{}'", escape_q(n)));
    let mut out = Vec::new();
    let mut page = String::new();
    // un tetto alle pagine: un elenco che non finisce mai non blocca la sincronizzazione
    for _ in 0..50 {
        let mut params = vec![
            ("spaces", "appDataFolder"),
            ("pageSize", "200"),
            ("orderBy", "createdTime"),
            ("fields", "nextPageToken,files(id,name,size)"),
        ];
        if let Some(q) = &q {
            params.push(("q", q));
        }
        if !page.is_empty() {
            params.push(("pageToken", &page));
        }
        let v = api.get_json(&format!("{}/files?{}", api.ep.drive, crate::query(&params)))?;
        for f in v["files"].as_array().into_iter().flatten() {
            if let (Some(id), Some(name)) = (f["id"].as_str(), f["name"].as_str()) {
                out.push(AppFile {
                    id: id.into(),
                    name: name.into(),
                    empty: f["size"].as_str() == Some("0"),
                });
            }
        }
        match v["nextPageToken"].as_str() {
            Some(t) if !t.is_empty() => page = t.to_string(),
            _ => break,
        }
    }
    Ok(out)
}

pub fn appdata_find(api: &Api, name: &str) -> Result<Option<String>> {
    Ok(appdata_files(api, Some(name))?
        .into_iter()
        .next()
        .map(|f| f.id))
}

pub fn appdata_delete(api: &Api, id: &str) -> Result<()> {
    api.delete(&format!("{}/files/{}", api.ep.drive, crate::encode(id)))
}

pub fn appdata_read(api: &Api, id: &str) -> Result<Vec<u8>> {
    api.get_bytes(&format!(
        "{}/files/{}?alt=media",
        api.ep.drive,
        crate::encode(id)
    ))
}

/// Crea o aggiorna il file; restituisce l'id. Nome e contenuto di un file nuovo partono in una
/// richiesta sola: se si interrompe, non resta un file vuoto con un nome valido.
pub fn appdata_write(
    api: &Api,
    name: &str,
    existing: Option<&str>,
    data: Vec<u8>,
) -> Result<String> {
    if let Some(id) = existing {
        api.send_bytes(
            "PATCH",
            &format!(
                "{}/files/{}?uploadType=media",
                api.ep.drive_upload,
                crate::encode(id)
            ),
            data,
            "application/octet-stream",
        )?;
        return Ok(id.to_string());
    }
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|e| GoogleError::Parse(e.to_string()))?;
    let edge: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let about = json!({"name": name, "parents": ["appDataFolder"]});
    let mut body = format!(
        "--{edge}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{about}\r\n\
         --{edge}\r\nContent-Type: application/octet-stream\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(&data);
    body.extend_from_slice(format!("\r\n--{edge}--\r\n").as_bytes());
    let v = api.send_bytes(
        "POST",
        &format!("{}/files?uploadType=multipart", api.ep.drive_upload),
        body,
        &format!("multipart/related; boundary={edge}"),
    )?;
    v["id"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| GoogleError::Parse("id mancante".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_query_strings() {
        assert_eq!(escape_q("l'uovo\\"), "l\\'uovo\\\\");
    }

    #[test]
    fn parses_file_list() {
        let v = json!({"files": [
            {"id": "1", "name": "Relazione", "mimeType": "application/pdf", "webViewLink": "https://drive/1", "modifiedTime": "2024-01-01T00:00:00Z"},
            {"name": "senza id"}
        ]});
        let f = parse_files(&v);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].name, "Relazione");
    }
}
