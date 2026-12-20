use crate::http::{Api, Result};
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq)]
pub struct TaskList {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub done: bool,
}

pub fn parse_lists(v: &Value) -> Vec<TaskList> {
    v["items"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|l| {
                    Some(TaskList {
                        id: l["id"].as_str()?.to_string(),
                        title: l["title"].as_str().unwrap_or_default().to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_tasks(v: &Value) -> Vec<Task> {
    v["items"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|t| {
                    Some(Task {
                        id: t["id"].as_str()?.to_string(),
                        title: t["title"].as_str().unwrap_or_default().to_string(),
                        done: t["status"] == "completed",
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn lists(api: &Api) -> Result<Vec<TaskList>> {
    Ok(parse_lists(
        &api.get_json(&format!("{}/users/@me/lists", api.ep.tasks))?,
    ))
}

pub fn tasks(api: &Api, list: &str) -> Result<Vec<Task>> {
    let url = format!(
        "{}/lists/{}/tasks?{}",
        api.ep.tasks,
        crate::encode(list),
        crate::query(&[("showCompleted", "false"), ("maxResults", "100")])
    );
    Ok(parse_tasks(&api.get_json(&url)?))
}

pub fn add(api: &Api, list: &str, title: &str) -> Result<Task> {
    let v = api.send_json(
        "POST",
        &format!("{}/lists/{}/tasks", api.ep.tasks, crate::encode(list)),
        json!({ "title": title }),
    )?;
    Ok(parse_tasks(&json!({ "items": [v] }))
        .into_iter()
        .next()
        .unwrap_or(Task {
            id: String::new(),
            title: title.to_string(),
            done: false,
        }))
}

pub fn complete(api: &Api, list: &str, task: &str) -> Result<()> {
    api.send_json(
        "PATCH",
        &format!(
            "{}/lists/{}/tasks/{}",
            api.ep.tasks,
            crate::encode(list),
            crate::encode(task)
        ),
        json!({ "status": "completed" }),
    )
    .map(|_| ())
}

pub fn delete(api: &Api, list: &str, task: &str) -> Result<()> {
    api.delete(&format!(
        "{}/lists/{}/tasks/{}",
        api.ep.tasks,
        crate::encode(list),
        crate::encode(task)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lists_and_tasks() {
        let l = parse_lists(&json!({"items": [{"id": "L1", "title": "Mie attivita"}]}));
        assert_eq!(l[0].title, "Mie attivita");
        let t = parse_tasks(&json!({"items": [
            {"id": "a", "title": "Uno", "status": "needsAction"},
            {"id": "b", "title": "Due", "status": "completed"}]}));
        assert!(!t[0].done && t[1].done);
    }
}
