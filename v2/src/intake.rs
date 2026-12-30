// Static site descriptions only. This module never opens URLs or creates jobs.
use crate::engine::Result;
use serde_json::{json, Value};
use url::Url;

pub const FIELDS: [&str; 14] = [
    "url",
    "entry",
    "zone",
    "profile",
    "accountCheck",
    "loggedIn",
    "loginRequired",
    "challenge",
    "available",
    "doneToday",
    "button",
    "success",
    "rejected",
    "statusPath",
];

pub fn schema() -> Value {
    let mut properties = json!({});
    for field in FIELDS {
        properties[field] = match field {
            "entry" => json!({"enum":["unknown","readOnly","write"]}),
            "url" => {
                json!({"type":"string","maxLength":1024,"description":"Public HTTPS entry without credentials, query or fragment"})
            }
            _ => json!({"type":"string","maxLength":160}),
        };
    }
    json!({"type":"object","properties":properties,"required":["url"],"additionalProperties":false})
}

pub fn inspect(site: &Value) -> Result<Vec<&'static str>> {
    let obj = site.as_object().ok_or("invalid site")?;
    for (key, value) in obj {
        let text = value.as_str().ok_or("expected text")?;
        if !FIELDS.contains(&key.as_str())
            || text.trim() != text
            || text.chars().any(char::is_control)
            || text.chars().count() > if key == "url" { 1024 } else { 160 }
        {
            return Err("invalid site field".into());
        }
    }
    let get = |k: &str| site[k].as_str().unwrap_or("");
    let raw = get("url");
    let url = Url::parse(raw).map_err(|_| "invalid entry URL")?;
    if !raw.starts_with("https://")
        || raw.contains(['\\', '@'])
        || url.host_str().is_none()
        || url.password().is_some()
        || !url.username().is_empty()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("use a public HTTPS URL without credentials, query or fragment".into());
    }
    if !get("zone").is_empty() && get("zone").parse::<chrono_tz::Tz>().is_err() {
        return Err("invalid time zone".into());
    }
    let entry = get("entry");
    if !matches!(entry, "" | "unknown" | "readOnly" | "write") {
        return Err("invalid entry type".into());
    }
    let path = get("statusPath");
    if !path.is_empty() {
        let status = url.join(path).map_err(|_| "invalid status path")?;
        if !path.starts_with('/')
            || path.starts_with("//")
            || path.contains(['\\', '?', '#', '@'])
            || status.origin() != url.origin()
            || status == url
        {
            return Err("status path must be distinct and same origin".into());
        }
    }
    let mut missing = Vec::new();
    for key in FIELDS {
        if key == "button" && entry == "write" {
            continue;
        }
        if key == "statusPath" && entry == "readOnly" {
            continue;
        }
        if get(key).is_empty() || (key == "entry" && entry == "unknown") {
            missing.push(key);
        }
    }
    Ok(missing)
}
