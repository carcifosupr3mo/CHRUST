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
pub fn appdata_find(api: &Api, name: &str) -> Result<Option<String>> {
    let q = format!("name = '{}'", escape_q(name));
    let url = format!(
        "{}/files?{}",
        api.ep.drive,
        crate::query(&[
            ("spaces", "appDataFolder"),
            ("q", &q),
            ("fields", "files(id,name)")
        ])
    );
    Ok(parse_files(&api.get_json(&url)?)
        .into_iter()
        .next()
        .map(|f| f.id))
}

/// Tutti i file della cartella applicativa: (id, nome).
pub fn appdata_list(api: &Api) -> Result<Vec<(String, String)>> {
    let url = format!(
        "{}/files?{}",
        api.ep.drive,
        crate::query(&[
            ("spaces", "appDataFolder"),
            ("pageSize", "200"),
            ("fields", "files(id,name)")
        ])
    );
    Ok(parse_files(&api.get_json(&url)?)
        .into_iter()
        .map(|f| (f.id, f.name))
        .collect())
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

/// Crea o aggiorna il file; restituisce l'id.
pub fn appdata_write(
    api: &Api,
    name: &str,
    existing: Option<&str>,
    data: Vec<u8>,
) -> Result<String> {
    let id = match existing {
        Some(id) => id.to_string(),
        None => {
            let v = api.send_json(
                "POST",
                &format!("{}/files", api.ep.drive),
                json!({"name": name, "parents": ["appDataFolder"]}),
            )?;
            v["id"]
                .as_str()
                .ok_or_else(|| GoogleError::Parse("id mancante".into()))?
                .to_string()
        }
    };
    api.send_bytes(
        "PATCH",
        &format!(
            "{}/files/{}?uploadType=media",
            api.ep.drive_upload,
            crate::encode(&id)
        ),
        data,
        "application/octet-stream",
    )?;
    Ok(id)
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
