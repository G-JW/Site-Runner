use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Visit {
    pub stay_ms: u32,
    pub detect_challenges: bool,
}
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Task {
    #[serde(default)]
    pub visit: Option<Visit>,
    pub id: String,
    pub activity: String,
    pub profile: String,
    pub zone: String,
    pub site_zone: String,
    pub cron: String,
    pub group: String,
    pub source: String,
    pub catch_up: bool,
    pub adapter: String,
    #[serde(default = "default_browser")]
    pub browser: String,
}
pub fn default_browser() -> String {
    "msedge".into()
}
impl Task {
    pub fn demo(name: &str, account: &str) -> Self {
        Self {
            visit: None,
            id: name.into(),
            activity: "local".into(),
            profile: account.into(),
            zone: "Asia/Shanghai".into(),
            site_zone: "Asia/Shanghai".into(),
            cron: "0 9 * * *".into(),
            group: String::new(),
            source: "demo".into(),
            catch_up: true,
            adapter: name.into(),
            browser: default_browser(),
        }
    }
}
pub struct Lease {
    pub id: i64,
    pub generation: i64,
    pub task: Task,
    pub day: String,
    pub business: String,
    pub key: String,
    pub prior: Option<bool>,
}
pub fn init(db: &Connection) -> Result<()> {
    db.execute_batch(include_str!("schema.sql"))?;
    Ok(())
}
fn date(ts: i64, zone: &str) -> Result<String> {
    Ok(chrono::DateTime::from_timestamp(ts, 0)
        .ok_or("时间超出范围")?
        .with_timezone(&zone.parse::<chrono_tz::Tz>()?)
        .date_naive()
        .to_string())
}
pub fn schedule(db: &Connection, t: &Task, day: &str, due: i64, cutoff: i64) -> Result<i64> {
    insert(db, t, day, due, cutoff, None, &due.to_string())
}
pub(crate) fn insert(
    db: &Connection,
    t: &Task,
    day: &str,
    due: i64,
    cutoff: i64,
    version: Option<i64>,
    logical: &str,
) -> Result<i64> {
    db.execute("INSERT OR IGNORE INTO jobs(task,spec,day,due,cutoff,version,logical) VALUES(?,?,?,?,?,?,?)",params![t.id,serde_json::to_string(t)?,day,due,cutoff,version,logical])?;
    Ok(db.query_row(
        "SELECT id FROM jobs WHERE task=? AND logical=?",
        params![t.id, logical],
        |r| r.get(0),
    )?)
}
pub fn summary(db: &Connection, day: &str) -> Result<Value> {
    let text:String=db.query_row("SELECT json_object('day',?1,'total',count(*),'done',count(*) FILTER(WHERE state='done'),'failed',count(*) FILTER(WHERE state='failed'),'unknown',count(*) FILTER(WHERE state='unknown'),'missed',count(*) FILTER(WHERE state IN ('missed','stopped')),'pending',count(*) FILTER(WHERE state IN ('pending','running')),'recovered',count(*) FILTER(WHERE state='done' AND repaired=1),'already',count(*) FILTER(WHERE state='done' AND code='ALREADY_DONE'),
 'visited',count(*) FILTER(WHERE state='done' AND code='VISITED'),
 'checked',count(*) FILTER(WHERE state='done' AND code='CHECKED_IN'),
 'confirmed',count(*) FILTER(WHERE state='done' AND code='CONFIRMED_DONE'),
 'stopped',count(*) FILTER(WHERE state='stopped'),
 'login',count(*) FILTER(WHERE state='failed' AND code='LOGIN_REQUIRED'),
 'next',min(due) FILTER(WHERE state='pending')) FROM jobs WHERE day=?1 AND json_extract(spec,'$.source') NOT IN ('trial','manual')",[day],|r|r.get(0))?;
    Ok(serde_json::from_str(&text)?)
}
fn event(
    tx: &Transaction,
    day: &str,
    kind: &str,
    scope: &str,
    code: &str,
    now: i64,
    s: &Value,
) -> Result<()> {
    if tx.execute(
        "INSERT OR IGNORE INTO events(day,kind,scope,reason,created,snapshot) VALUES(?,?,?,?,?,?)",
        params![day, kind, scope, code, now, s.to_string()],
    )? == 1
    {
        let eid = tx.last_insert_rowid();
        tx.execute("INSERT INTO deliveries(event,channel,revision) SELECT ?,id,revision FROM channels WHERE enabled AND (kind!='desktop' OR ?='alert') AND NOT EXISTS(SELECT 1 FROM preferences WHERE name='scheduled_off' OR name=CASE ?2 WHEN 'daily' THEN 'daily_off' WHEN 'alert' THEN 'alerts_off' END)",params![eid,kind])?;
    }
    Ok(())
}
pub fn settle(tx: &Transaction, day: &str, now: i64) -> Result<()> {
    let s = summary(tx, day)?;
    if s["total"] != 0 && s["pending"] == 0 {
        event(tx, day, "daily", "", "", now, &s)?;
    }
    Ok(())
}
fn terminal(tx: &Transaction, id: i64, state: &str, code: &str, now: i64) -> Result<()> {
    let (day, spec, generation): (String, String, i64) = tx.query_row(
        "SELECT day,spec,generation FROM jobs WHERE id=?",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let t: Task = serde_json::from_str(&spec)?;
    tx.execute(
        "UPDATE jobs SET state=?,code=?,deadline=NULL WHERE id=?",
        params![state, code, id],
    )?;
    tx.execute(
        "UPDATE attempts SET phase='final',ended=?,code=? WHERE job=? AND generation=?",
        params![now, code, id, generation],
    )?;
    if matches!(t.source.as_str(), "trial" | "manual") {
        return Ok(());
    }
    let scope = json!(["session", t.activity, t.profile, t.browser]).to_string();
    if state == "done" {
        let task_scope = json!([t.activity, t.profile, t.id]).to_string();
        // An old failed job remains in that day's denominator. Its presence must
        // not suppress a fresh incident after a successful recovery.
        tx.execute(
            "UPDATE events SET resolved=1 WHERE kind='alert' AND resolved=0 AND
          (scope=?1 OR (scope=?2 AND (reason!='SUBMISSION_UNKNOWN' OR day=?3))
            OR (scope='device' AND reason IN ('OFFLINE','NETWORK_ERROR')))",
            params![scope, task_scope, day],
        )?;
    } else if state != "stopped" {
        let key = match code {
            "OFFLINE" | "NETWORK_ERROR" => "device".into(),
            "LOGIN_REQUIRED" | "CHALLENGE_REQUIRED" => scope,
            _ => json!([t.activity, t.profile, t.id]).to_string(),
        };
        event(tx, &day, "alert", &key, code, now, &summary(tx, &day)?)?;
    }
    settle(tx, &day, now)
}
pub fn claim(db: &mut Connection, id: i64, now: i64) -> Result<Option<Lease>> {
    let tx = db.transaction()?;
    let Some((spec,day,due,cutoff,generation))=tx.query_row("SELECT spec,day,due,cutoff,generation+1 FROM jobs WHERE id=? AND state='pending' AND due<=?",params![id,now],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?,r.get::<_,i64>(4)?))).optional()? else{return Ok(None)};
    let task: Task = serde_json::from_str(&spec)?;
    let business = date(due, &task.site_zone)?;
    if now > cutoff
        || date(now, &task.site_zone)? != business
        || date(now, &task.zone)? != date(due, &task.zone)?
    {
        terminal(&tx, id, "missed", "OFFLINE", now)?;
        tx.commit()?;
        return Ok(None);
    }
    if tx.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE state='running' AND json_extract(spec,'$.profile')=?)",[&task.profile],|r|r.get::<_,bool>(0))?{return Ok(None)}
    let key = json!([task.activity, task.profile, business, "check"]).to_string();
    let prior = if task.visit.is_some() {
        None
    } else {
        tx.query_row("SELECT confirmed FROM actions WHERE key=?", [&key], |r| {
            r.get::<_, bool>(0)
        })
        .optional()?
    };
    tx.execute(
        "UPDATE jobs SET state='running',generation=?,deadline=? WHERE id=?",
        params![
            generation,
            now + if task.visit.is_some() { 120 } else { 60 },
            id
        ],
    )?;
    tx.execute(
        "INSERT INTO attempts(job,generation,started,phase) VALUES(?,?,?,'prepare')",
        params![id, generation, now],
    )?;
    tx.commit()?;
    Ok(Some(Lease {
        id,
        generation,
        task,
        day,
        business,
        key,
        prior,
    }))
}
pub fn permit(db: &mut Connection, l: &Lease, now: i64) -> Result<bool> {
    if l.task.visit.is_some() || date(now, &l.task.site_zone)? != l.business {
        return Ok(false);
    }
    let tx = db.transaction()?;
    if tx.execute("INSERT OR IGNORE INTO actions(key,job,generation,stamp) SELECT ?,id,generation,? FROM jobs WHERE id=? AND generation=? AND state='running' AND deadline>? AND cutoff>=?",params![l.key,now,l.id,l.generation,now+5,now])?!=1{return Ok(false)}
    tx.execute(
        "UPDATE attempts SET phase='intent' WHERE job=? AND generation=?",
        params![l.id, l.generation],
    )?;
    tx.commit()?;
    Ok(true)
}
pub fn finish(db: &mut Connection, l: &Lease, now: i64, code: &str) -> Result<bool> {
    finish_with_writes(db, l, now, code, None)
}
pub fn finish_with_writes(
    db: &mut Connection,
    l: &Lease,
    now: i64,
    code: &str,
    writes: Option<i64>,
) -> Result<bool> {
    let tx = db.transaction()?;
    if !tx.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE id=? AND generation=? AND state='running' AND deadline>?)",params![l.id,l.generation,now],|r|r.get::<_,bool>(0))?{return Ok(false)}
    let intent = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM actions WHERE key=? AND job=? AND generation=?)",
        params![l.key, l.id, l.generation],
        |r| r.get::<_, bool>(0),
    )?;
    let (state, reason) = match code {
        "VISITED" if l.task.visit.is_some() && !intent => ("done", code),
        "CHECKED_IN" | "ALREADY_DONE" | "CONFIRMED_DONE" if l.task.visit.is_some() => {
            ("failed", "CONTRACT_INVALID")
        }
        "CHECKED_IN" if intent => ("done", code),
        "ALREADY_DONE" if !intent => ("done", code),
        "CONFIRMED_DONE" if intent || l.prior.is_some() => ("done", code),
        "SITE_REJECTED" if intent && writes == Some(1) => ("failed", code),
        _ if intent || l.prior == Some(false) => ("unknown", "SUBMISSION_UNKNOWN"),
        "LOGIN_REQUIRED"
        | "CHALLENGE_REQUIRED"
        | "ACCOUNT_MISMATCH"
        | "STATE_CONFLICT"
        | "TARGET_MISSING"
        | "TARGET_AMBIGUOUS"
        | "AUTH_UNKNOWN"
        | "STATE_UNKNOWN"
        | "NETWORK_ERROR"
        | "RATE_LIMITED"
        | "UNEXPECTED_ORIGIN"
        | "BROWSER_UNAVAILABLE"
        | "SCRIPT_ERROR"
        | "TIMEOUT"
        | "PROFILE_BUSY"
        | "SITE_UNAVAILABLE" => ("failed", code),
        _ => ("failed", "CONTRACT_INVALID"),
    };
    if state == "done" && l.task.visit.is_none() {
        tx.execute("INSERT INTO actions(key,job,generation,stamp,confirmed) VALUES(?,?,?,?,1) ON CONFLICT(key) DO UPDATE SET confirmed=1",params![l.key,l.id,l.generation,now])?;
    }
    tx.execute(
        "UPDATE attempts SET writes=? WHERE job=? AND generation=?",
        params![writes, l.id, l.generation],
    )?;
    terminal(&tx, l.id, state, reason, now)?;
    tx.commit()?;
    Ok(true)
}
pub fn retry(db: &mut Connection, id: i64, now: i64) -> Result<bool> {
    Ok(db.execute("UPDATE jobs SET state='pending',repaired=1 WHERE id=? AND state IN ('failed','unknown') AND cutoff>=?",params![id,now])?==1)
}
pub fn recover(db: &mut Connection, now: i64) -> Result<()> {
    let tx = db.transaction()?;
    crate::manual::cancel(&tx)?;
    let jobs=tx.prepare("SELECT id,EXISTS(SELECT 1 FROM actions WHERE job=jobs.id AND confirmed=0) FROM jobs WHERE state='running'")?.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,bool>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, intent) in jobs {
        if intent {
            terminal(&tx, id, "unknown", "SUBMISSION_UNKNOWN", now)?
        } else {
            tx.execute(
                "UPDATE attempts SET phase='interrupted',ended=? WHERE job=? AND ended IS NULL",
                params![now, id],
            )?;
            tx.execute("UPDATE jobs SET state='pending' WHERE id=?", [id])?;
        }
    }
    tx.execute("UPDATE jobs SET state='stopped',code='CANCELLED' WHERE state='pending' AND json_extract(spec,'$.source') IN ('trial','manual')",[])?;
    tx.execute(
        "UPDATE deliveries SET state='pending',uncertain=1 WHERE state='sending'",
        [],
    )?;
    tx.commit()?;
    Ok(())
}
pub fn stop(db: &mut Connection, id: i64, now: i64) -> Result<bool> {
    let tx = db.transaction()?;
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM jobs WHERE id=? AND state='pending')",
        [id],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(false);
    }
    terminal(&tx, id, "stopped", "CANCELLED", now)?;
    tx.commit()?;
    Ok(true)
}

// Expiration is local to this lease. Startup recovery also requeues outstanding
// notification sends and must never run while those sends can still complete.
pub fn expire(db: &mut Connection, l: &Lease, now: i64) -> Result<()> {
    let tx = db.transaction()?;
    let active:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE id=? AND generation=? AND state='running' AND deadline<=?)",params![l.id,l.generation,now],|r|r.get(0))?;
    if active {
        let intent: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM actions WHERE key=? AND confirmed=0)",
            [&l.key],
            |r| r.get(0),
        )?;
        if intent {
            terminal(&tx, l.id, "unknown", "SUBMISSION_UNKNOWN", now)?
        } else {
            terminal(&tx, l.id, "failed", "TIMEOUT", now)?
        }
    }
    tx.commit()?;
    Ok(())
}
