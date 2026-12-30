use crate::engine::Result;
use rusqlite::{params, Connection};
use serde_json::{json, Value};

pub(crate) fn known(stage: &str) -> bool {
    matches!(
        stage,
        "navigate"
            | "prepare"
            | "open"
            | "identify"
            | "inspect"
            | "commit"
            | "verify"
            | "reconcile"
            | "prepareAction"
    )
}
pub fn page(db: &Connection, day: &str, task: &str, status: &str, index: u32) -> Result<Value> {
    let mut stmt=db.prepare("SELECT j.id,j.task,a.started,a.phase,a.code,a.writes,a.generation,json_extract(j.spec,'$.source'),d.stage,d.evidence,d.opens,d.clicks,d.png IS NOT NULL,coalesce((SELECT entries FROM attempt_trace WHERE job=a.job AND generation=a.generation),'[]'),(SELECT metrics FROM attempt_metrics WHERE job=a.job AND generation=a.generation)
 FROM attempts a JOIN jobs j ON j.id=a.job LEFT JOIN attempt_details d ON d.job=a.job AND d.generation=a.generation
 WHERE (?1='' OR j.day=?1) AND (?2='' OR j.task=?2)
 AND (?3='' OR ?3=CASE WHEN a.code IN ('CHECKED_IN','ALREADY_DONE','CONFIRMED_DONE','VISITED') THEN 'success'
 WHEN a.code='SUBMISSION_UNKNOWN' THEN 'unknown' WHEN a.ended IS NULL THEN 'running' ELSE 'failed' END)
 ORDER BY a.started DESC,a.job DESC,a.generation DESC LIMIT 50 OFFSET ?4")?;
    let rows=stmt.query_map(params![day,task,status,i64::from(index)*50],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"name":r.get::<_,String>(1)?,"time":r.get::<_,i64>(2)?,"phase":r.get::<_,String>(3)?,"code":r.get::<_,Option<String>>(4)?,"writes":r.get::<_,Option<i64>>(5)?,"generation":r.get::<_,i64>(6)?,"source":r.get::<_,String>(7)?,"stage":r.get::<_,Option<String>>(8)?,"evidence":r.get::<_,Option<String>>(9)?,"opens":r.get::<_,Option<i64>>(10)?,"clicks":r.get::<_,Option<i64>>(11)?,"image":r.get::<_,bool>(12)?,"metrics":r.get::<_,Option<String>>(14)?.and_then(|s|serde_json::from_str::<Value>(&s).ok()),"trace":serde_json::from_str::<Value>(&r.get::<_,String>(13)?).unwrap_or_default()})))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Value::Array(rows))
}
#[derive(PartialEq)]
pub struct Preview {
    at: i64,
    days: i64,
    rows: Vec<(i64, i64, i64)>,
}
impl Preview {
    pub fn count(&self) -> usize {
        self.rows.len()
    }
}
pub fn preview(db: &Connection, at: i64, days: i64) -> Result<Preview> {
    if !(1..=3650).contains(&days) {
        return Err("保留天数须在 1 至 3650 之间".into());
    }
    let rows=db.prepare("SELECT job,generation,ended FROM attempts WHERE ended<? AND code!='SUBMISSION_UNKNOWN' ORDER BY job,generation")?.query_map([at-days*86400],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Preview { at, days, rows })
}
pub fn clean(db: &Connection, p: &Preview, now: i64) -> Result<usize> {
    let tx = db.unchecked_transaction()?;
    if !(0..600).contains(&(now - p.at)) || preview(&tx, p.at, p.days)? != *p {
        return Err("预览过期或内容改变，请重新预览".into());
    }
    tx.execute(
        "INSERT INTO archived_writes SELECT job,sum(writes) FROM attempts
        WHERE ended<? AND code!='SUBMISSION_UNKNOWN' AND writes>0 GROUP BY job
        ON CONFLICT(job) DO UPDATE SET total=total+excluded.total",
        [p.at - p.days * 86400],
    )?;
    let n = tx.execute(
        "DELETE FROM attempts WHERE ended<? AND code!='SUBMISSION_UNKNOWN'",
        [p.at - p.days * 86400],
    )?;
    tx.commit()?;
    Ok(n)
}

pub fn capture(db: &Connection, id: i64, generation: i64, v: &Value) -> Result<()> {
    let stage = v["phase"].as_str().unwrap_or("");
    let evidence = v["evidence"].as_str().unwrap_or("");
    if !known(stage) || !matches!(evidence, "page-state" | "daily-status") {
        return Err("未知诊断字段".into());
    }
    let image = v["png"].as_str().filter(|p| {
        p.len() <= 262144
            && p.starts_with("iVBORw0KGgo")
            && p.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(&c))
    });
    db.execute(
        "INSERT INTO attempt_details VALUES(?,?,?,?,?,?,?)",
        params![
            id,
            generation,
            stage,
            evidence,
            v["opens"].as_i64().unwrap_or(0),
            v["clicks"].as_i64().unwrap_or(0),
            image
        ],
    )?;
    // Never store free-form script output, URLs, request headers or bodies.
    let mut metrics = serde_json::Map::new();
    for key in [
        "step",
        "elapsed",
        "entryStatus",
        "postStatus",
        "checkStatus",
        "postFailed",
        "actionError",
        "syntaxLine",
        "blocked",
        "info",
        "warn",
        "error",
    ] {
        let bounds = match key {
            "elapsed" => 0..=120000,
            "entryStatus" | "postStatus" | "checkStatus" => 100..=599,
            "postFailed" | "actionError" => 1..=1,
            _ => 1..=1000000,
        };
        if let Some(n) = v["metrics"][key].as_u64().filter(|n| bounds.contains(n)) {
            metrics.insert(key.into(), json!(n));
        }
    }
    if !metrics.is_empty() {
        db.execute(
            "INSERT INTO attempt_metrics VALUES(?,?,?)",
            params![id, generation, serde_json::to_string(&metrics)?],
        )?;
    }
    if let Some(entries) = v["trace"].as_array() {
        let mut trace = Vec::new();
        let mut last = 0;
        for e in entries.iter().rev().take(1000).rev() {
            if let (Some(label), Some(ms)) = (e[0].as_str(), e[1].as_u64()) {
                if known(label) && (last..=120000).contains(&ms) {
                    trace.push((label, ms));
                    last = ms;
                }
            }
        }
        if !trace.is_empty() {
            db.execute(
                "INSERT INTO attempt_trace VALUES(?,?,?)",
                params![id, generation, serde_json::to_string(&trace)?],
            )?;
        }
    }
    Ok(())
}

pub fn retention(db: &Connection) -> Result<Value> {
    let value: String = db.query_row(
        "SELECT coalesce((SELECT value FROM preferences WHERE name='retention'),'null')",
        [],
        |r| r.get(0),
    )?;
    Ok(serde_json::from_str(&value)?)
}
pub fn set_retention(db: &Connection, days: Option<i64>, ts: i64) -> Result<()> {
    if let Some(days) = days {
        if !(1..=3650).contains(&days) {
            return Err("保留天数须在 1 至 3650 之间".into());
        }
        db.execute(
            "INSERT OR REPLACE INTO preferences VALUES('retention',?)",
            [json!({"days":days,"next":ts+86400}).to_string()],
        )?;
    } else {
        db.execute("DELETE FROM preferences WHERE name='retention'", [])?;
    }
    Ok(())
}
pub fn maintain(db: &Connection, ts: i64) -> Result<usize> {
    let policy = retention(db)?;
    if policy.is_null() || policy["next"].as_i64().ok_or("清理时间无效")? > ts {
        return Ok(0);
    }
    let days = policy["days"].as_i64().ok_or("保留天数无效")?;
    let plan = preview(db, ts, days)?;
    let count = clean(db, &plan, ts)?;
    db.execute(
        "INSERT OR REPLACE INTO preferences VALUES('retention',?)",
        [json!({"days":days,"next":ts+86400,"last":ts,"removed":count}).to_string()],
    )?;
    Ok(count)
}
