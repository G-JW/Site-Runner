// Static site descriptions only. This module never opens URLs or creates jobs.
use crate::engine::Result;
use serde_json::{json, Value};
use url::Url;

pub const FIELDS: [&str; 16] = [
    "url",
    "entry",
    "zone",
    "profile",
    "browser",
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
    "steps",
];

pub fn schema() -> Value {
    let mut properties = json!({});
    for field in FIELDS {
        properties[field] = match field {
            "steps" => json!({"type":"string","maxLength":4096}),
            "browser" => json!({"enum":["msedge","chrome","chromium"]}),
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
            || text.chars().count()
                > match key.as_str() {
                    "url" => 1024,
                    "steps" => 4096,
                    _ => 160,
                }
        {
            return Err("invalid site field".into());
        }
    }
    let get = |k: &str| site[k].as_str().unwrap_or("");
    if !get("steps").is_empty() {
        let steps: Vec<(String, String)> =
            serde_json::from_str(get("steps")).map_err(|_| "无效的前置步骤")?;
        if steps.is_empty()
            || steps.len() > 8
            || steps.iter().any(|(op, selector)| {
                !matches!(op.as_str(), "click" | "wait" | "popup" | "frame")
                    || selector.trim().is_empty()
                    || selector.chars().count() > 160
                    || selector.chars().any(char::is_control)
            })
        {
            return Err("最多 8 个前置步骤，每步需填写有效选择器".into());
        }
        if get("entry") != "readOnly" || get("statusPath").is_empty() {
            return Err("多步骤需要只读入口和独立核对路径".into());
        }
    }
    let raw = get("url");
    let url = Url::parse(raw).map_err(|_| "invalid entry URL")?;
    let https = raw.starts_with("https://");
    #[cfg(test)]
    let https = https
        || (raw.starts_with("http://127.0.0.1:")
            && url.host_str() == Some("127.0.0.1")
            && url.port().is_some());
    if !https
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
    if !matches!(get("browser"), "" | "msedge" | "chrome" | "chromium") {
        return Err("invalid browser source".into());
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
        if matches!(key, "steps" | "browser") || (key == "button" && entry == "write") {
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

/// Resolve from the current disabled revision. A write-on-open or unclassified
/// entry can only be reviewed via its separate, same-origin status page.
pub fn review_url(db: &rusqlite::Connection, row: i64) -> Result<String> {
    let raw: String = db
        .query_row(
            "SELECT json_extract(body,'$.site') FROM drafts d
        WHERE rowid=? AND stage='disabled' AND json_extract(body,'$.name')='site'
        AND revision=(SELECT max(revision) FROM drafts WHERE id=d.id)",
            [row],
            |r| r.get(0),
        )
        .map_err(|_| "草稿已变更，请重新查看")?;
    let site: Value = serde_json::from_str(&raw)?;
    inspect(&site)?;
    let entry = Url::parse(site["url"].as_str().ok_or("缺少入口")?)?;
    let target = if let Some(path) = site["statusPath"].as_str().filter(|s| !s.is_empty()) {
        entry.join(path)?
    } else if site["entry"] == "readOnly" {
        entry
    } else {
        return Err("请填写独立的只读状态路径".into());
    };
    Ok(target.to_string())
}

// Script text is kept out of dashboard snapshots, Agent responses and the
// template library. A new site revision never inherits approval to execute.
pub fn script(db: &rusqlite::Connection, row: i64) -> Result<Value> {
    let state:String=db.query_row("SELECT json_object('row',d.rowid,'name',d.id,'revision',d.revision,
        'url',json_extract(d.body,'$.site.url'),'bound',s.bound,'version',coalesce(s.version,0),'source',coalesce(s.source,''))
        FROM drafts d LEFT JOIN site_scripts s ON s.id=d.id
        WHERE d.rowid=? AND d.stage='disabled' AND json_extract(d.body,'$.name')='site'
        AND d.revision=(SELECT max(revision) FROM drafts WHERE id=d.id)",[row],|r|r.get(0))
        .map_err(|_|"草稿已变更，请重新查看")?;
    Ok(serde_json::from_str(&state)?)
}

pub fn save_script(db: &mut rusqlite::Connection, input: &Value) -> Result<()> {
    let source = input["source"]
        .as_str()
        .filter(|s| s.len() <= 1_000_000)
        .ok_or("脚本不能超过 1 MB")?;
    let tx = db.transaction()?;
    let state = script(&tx, input["row"].as_i64().ok_or("缺少草稿编号")?)?;
    if state["version"] != input["expected"] {
        return Err("脚本已变更，请先复制修改内容再重新打开".into());
    }
    crate::live::invalidate(&tx, state["name"].as_str().ok_or("缺少站点")?)?;
    tx.execute("INSERT INTO site_scripts(id,bound,version,source) VALUES(?,?,1,?)
        ON CONFLICT(id) DO UPDATE SET bound=excluded.bound, version=site_scripts.version+1,source=excluded.source",
        rusqlite::params![state["name"].as_str(),state["revision"].as_i64(),source])?;
    tx.commit()?;
    Ok(())
}
