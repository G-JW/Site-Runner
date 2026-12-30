use crate::engine::Result;
use chrono::{Datelike, NaiveDate};
use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Serialize, Debug, Clone)]
pub struct Message {
    pub id: i64,
    pub day: String,
    pub channel: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    #[serde(skip)]
    legacy: Value,
}
pub fn message(
    id: i64,
    channel: String,
    kind: String,
    code: &str,
    s: &Value,
    resolved: bool,
    delayed: bool,
) -> Result<Message> {
    let day = s["day"].as_str().ok_or("missing day")?.to_string();
    let date: NaiveDate = day.parse()?;
    let n = s["total"].as_i64().unwrap_or_default();
    let done = s["done"].as_i64().unwrap_or_default();
    let (title, mut body) = if kind == "daily" {
        let prefix = if n > 0 && done == n {
            "【已完成】"
        } else {
            "【有问题】"
        };
        let count = |key: &str| s[key].as_i64().unwrap_or_default().max(0);
        let mut parts = Vec::new();
        let mut part = |label: &str, n: i64| {
            if n > 0 {
                parts.push(format!("{label} {n} 项"));
            }
        };
        let mut remaining = done;
        for (key, label) in [
            ("checked", "新签到"),
            ("already", "原本已签到"),
            ("confirmed", "核对已完成"),
            ("visited", "访问完成"),
        ] {
            let num = count(key).min(remaining);
            part(label, num);
            remaining -= num;
        }
        part("其他完成", remaining);
        let login = count("login").min(count("failed"));
        let stopped = count("stopped").min(count("missed"));
        part("登录失效", login);
        part("其他失败", count("failed") - login);
        part("待核对", count("unknown"));
        part("用户停止", stopped);
        part("错过计划", count("missed") - stopped);
        let mut body = format!("{}。", parts.join("，"));
        if count("recovered") > 0 {
            body.push_str(&format!("其中 {} 项已恢复。", count("recovered")));
        }
        if count("unknown") > 0 {
            body.push_str("请先核对可能已提交的任务。");
        } else if login > 0 {
            body.push_str("请重新登录并复查。");
        } else if done < n {
            body.push_str("请打开日历查看未完成项。");
        }
        (
            format!(
                "{prefix}Site Runner · {done}/{n} · {} 月 {} 日",
                date.month(),
                date.day()
            ),
            body,
        )
    } else if kind == "manual" {
        let prefix = if code == "normal" {
            "【已完成】"
        } else {
            "【有问题】"
        };
        let stopped = if s["stopped"] == true {
            "，已按要求停止"
        } else {
            ""
        };
        (
            format!("{prefix}Site Runner · 手动批次 {done}/{n}"),
            format!(
                "{day} · 已尝试 {n} 项，完成 {done} 项，未完成 {} 项{stopped}。",
                n - done
            ),
        )
    } else if kind == "test" {
        (
            "【测试】Site Runner".into(),
            format!("{day} · 中文通知测试。本消息不会运行站点。"),
        )
    } else if kind == "channel" {
        (
            "【有问题】Site Runner · 通知未送达".into(),
            "请检查通知渠道和授权，在记录中单独重试消息。".into(),
        )
    } else {
        let (reason, hint) = match code {
            "LOGIN_REQUIRED" => ("登录失效", "请重新登录并复查。"),
            "SUBMISSION_UNKNOWN" => ("待核对", "可能已提交，请先核对结果。"),
            "OFFLINE" => ("错过计划", "请检查设备运行状态。"),
            "CHALLENGE_REQUIRED" => ("需要验证", "请打开应用完成人工验证。"),
            _ => ("执行异常", "请打开应用查看。"),
        };
        (
            format!("【有问题】Site Runner · {reason}"),
            if resolved {
                "延迟送达，现已恢复。".into()
            } else {
                format!("{day} · {hint}")
            },
        )
    };
    if delayed && !resolved {
        body.insert_str(0, "延迟送达 · ")
    }
    let alert = match kind.as_str() {
        "test" => false,
        "daily" => done < n || n == 0,
        "manual" => done < n,
        _ => true,
    };
    let mut legacy = json!({"level":if alert {"alert"} else {"normal"}});
    if kind == "manual" {
        legacy["batch"] = json!({"total":n,"success":done,"failed":n-done,"failedSites":[]});
        if channel == "webhook" && s["failedSites"].is_array() {
            legacy["batch"]["failedSites"] = s["failedSites"].clone();
        }
    }
    Ok(Message {
        legacy,
        id,
        day,
        channel,
        kind,
        title,
        body,
    })
}

pub struct Outgoing {
    pub message: Message,
    pub created: i64,
    pub tries: usize,
}
pub fn take(db: &mut Connection, now: i64) -> Result<Vec<Outgoing>> {
    claim_batch(db, now, false, None)
}
pub fn take_ready(db: &mut Connection, now: i64) -> Result<Vec<Outgoing>> {
    claim_batch(db, now, true, None)
}
pub(crate) fn claim_batch(
    db: &mut Connection,
    now: i64,
    one_per_channel: bool,
    only: Option<i64>,
) -> Result<Vec<Outgoing>> {
    let tx = db.transaction()?;
    let db = &tx;
    let mut work = vec![];
    db.execute_batch("UPDATE deliveries SET state='cancelled' WHERE state='pending' AND NOT EXISTS(SELECT 1 FROM channels c WHERE c.id=deliveries.channel AND c.enabled AND c.revision=deliveries.revision)")?;
    db.execute_batch("UPDATE deliveries SET state='cancelled' WHERE state='pending' AND EXISTS(
      SELECT 1 FROM events e WHERE e.id=deliveries.event AND (
       (e.kind IN ('alert','daily') AND EXISTS(SELECT 1 FROM preferences WHERE name='scheduled_off' OR name=CASE e.kind WHEN 'daily' THEN 'daily_off' WHEN 'alert' THEN 'alerts_off' END)) OR
       (e.kind='manual' AND NOT EXISTS(SELECT 1 FROM manual_policy p WHERE p.channel=deliveries.channel AND p.policy IN ('all',e.reason)))))")?;
    let queue=db.prepare("WITH ready AS (
      SELECT e.id,d.channel,e.kind,e.reason,e.snapshot,e.resolved,e.created,d.tries,
             row_number() OVER(PARTITION BY d.channel ORDER BY e.kind='daily',e.id) position
      FROM deliveries d JOIN events e ON e.id=d.event
      WHERE d.state='pending' AND d.next_try<=?1 AND (?3 IS NULL OR e.id=?3)
      AND NOT EXISTS(SELECT 1 FROM deliveries busy WHERE busy.channel=d.channel AND busy.state='sending')
    ) SELECT * FROM ready WHERE NOT ?2 OR position=1 ORDER BY kind='daily',id,channel LIMIT 100")?.query_map(params![now,one_per_channel,only],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?,r.get::<_,bool>(5)?,r.get::<_,i64>(6)?,r.get::<_,usize>(7)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, channel, kind, code, snapshot, resolved, created, tries) in queue {
        let mut m = message(
            id,
            channel,
            kind,
            &code,
            &serde_json::from_str(&snapshot)?,
            resolved,
            now - created > 60,
        )?;
        m.legacy["timestamp"] = Value::String(
            chrono::DateTime::from_timestamp(created, 0)
                .ok_or("invalid notification timestamp")?
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        );
        if tries > 0 && now - created >= 86400 {
            db.execute(
                "UPDATE deliveries SET state='failed' WHERE event=? AND channel=?",
                params![id, m.channel],
            )?;
            channel_incident(db, &m, now)?;
            continue;
        }
        if db.execute("UPDATE deliveries SET state='sending',tries=tries+1 WHERE event=? AND channel=? AND state='pending'",params![id,m.channel])?==0{continue}
        db.execute(
            "INSERT OR REPLACE INTO delivery_payload VALUES(?,?,?,?)",
            params![id, m.channel, now, serde_json::to_string(&m)?],
        )?;
        work.push(Outgoing {
            message: m,
            created,
            tries,
        });
    }
    tx.commit()?;
    Ok(work)
}
fn channel_incident(tx: &Connection, m: &Message, now: i64) -> Result<()> {
    if m.channel == "desktop" || m.kind == "channel" {
        return Ok(());
    }
    if tx.execute("INSERT INTO events(day,kind,scope,reason,created,snapshot)
              SELECT ?1,'channel',?2,'DELIVERY_FAILED',?3,?4 WHERE NOT EXISTS(SELECT 1 FROM events WHERE kind='channel' AND scope=?2 AND resolved=0)",
              params![m.day,m.channel,now,json!({"day":m.day}).to_string()])?==1{
                tx.execute("INSERT INTO deliveries(event,channel,revision) SELECT ?,id,revision FROM channels WHERE id='desktop' AND enabled",[tx.last_insert_rowid()])?;
            }
    Ok(())
}
pub fn record(
    db: &Connection,
    job: Outgoing,
    now: i64,
    status: u16,
    retry: Option<i64>,
) -> Result<()> {
    let Outgoing {
        message: m,
        created,
        tries,
    } = job;
    let id = m.id;
    let delay = retry
        .unwrap_or([30, 120, 600, 3600, 21600][tries.min(4)])
        .clamp(1, 86400);
    let state = match status {
        200..=299 => "accepted",
        0 | 408 | 429 | 500..=599 if now + delay < created + 86400 => "pending",
        _ => "failed",
    };
    let tx = db.unchecked_transaction()?;
    let changed=tx.execute("UPDATE deliveries SET state=?,response=?,next_try=?,uncertain=max(uncertain,?) WHERE event=? AND channel=? AND state='sending' AND tries=?",params![state,status,now+delay,status==0,id,m.channel,tries+1])?;
    if changed == 1
        && m.channel != "desktop"
        && matches!(m.kind.as_str(), "alert" | "daily" | "test" | "manual")
    {
        if state == "failed" {
            channel_incident(&tx, &m, now)?;
        } else if state == "accepted" {
            tx.execute(
                "UPDATE events SET resolved=1 WHERE kind='channel' AND scope=? AND resolved=0",
                [m.channel],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}
pub fn drain(
    db: &mut Connection,
    now: i64,
    mut send: impl FnMut(&Message) -> (u16, Option<i64>),
) -> Result<()> {
    for job in take(db, now)? {
        let (status, retry) = send(&job.message);
        record(db, job, now, status, retry)?;
    }
    Ok(())
}

pub enum Endpoint<'a> {
    Ntfy { root: &'a str, topic: &'a str },
    Webhook(&'a str),
    LegacyWebhook(&'a str, bool),
}
pub fn post(m: &Message, destination: Endpoint, token: Option<&str>) -> (u16, Option<i64>) {
    let (url, body) = match destination {
        Endpoint::Ntfy { root, topic } => (
            format!("{}/", root.trim_end_matches('/')),
            json!({"topic":topic,"title":m.title,"message":m.body,"priority":if m.kind=="alert"{4}else{3}}),
        ),
        Endpoint::LegacyWebhook(url, include_names) => {
            let mut payload = m.legacy.clone();
            if payload["timestamp"].is_null() {
                return (400, None);
            }
            if !include_names && payload["batch"].is_object() {
                payload["batch"]["failedSites"] = json!([]);
            }
            payload["title"] = Value::String(m.title.clone());
            payload["body"] = Value::String(m.body.clone());
            (url.into(), payload)
        }
        Endpoint::Webhook(url) => (url.into(), json!({"version":2,"event":m})),
    };
    if !(url.starts_with("https://") || url.starts_with("http://127.0.0.1:")) {
        return (400, None);
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    let mut req = agent
        .post(&url)
        .header("Idempotency-Key", format!("{}-{}", m.id, m.channel));
    if let Some(token) = token {
        req = req.header("Authorization", format!("Bearer {token}"))
    }
    match req.send_json(body) {
        Ok(r) => (
            r.status().as_u16(),
            r.headers()
                .get("retry-after")
                .and_then(|h| h.to_str().ok()?.parse().ok()),
        ),
        Err(_) => (0, None),
    }
}

pub fn enqueue_test(db: &Connection, channel: &str, now: i64) -> Result<()> {
    let tx = db.unchecked_transaction()?;
    let day = crate::dashboard::day(now);
    tx.execute(
        "INSERT INTO events(day,kind,scope,reason,created,snapshot) VALUES(?,'test',?,'TEST',?,?)",
        params![day, channel, now, json!({"day":day}).to_string()],
    )?;
    if tx.execute("INSERT INTO deliveries(event,channel,revision) SELECT ?,id,revision FROM channels WHERE enabled AND id=?",params![tx.last_insert_rowid(),channel])?!=1{
        return Err("此渠道已停用".into());
    }
    tx.commit()?;
    Ok(())
}

pub fn manual_summary(
    db: &Connection,
    total: usize,
    failed: usize,
    stopped: bool,
    now: i64,
) -> Result<Option<i64>> {
    manual_report(db, total, failed, stopped, now, &[])
}

pub fn manual_report(
    db: &Connection,
    total: usize,
    failed: usize,
    stopped: bool,
    now: i64,
    names: &[String],
) -> Result<Option<i64>> {
    if total == 0 {
        return Ok(None);
    }
    if failed > total || names.len() > failed {
        return Err("invalid batch counts".into());
    }
    let reason = if failed > 0 || stopped {
        "alert"
    } else {
        "normal"
    };
    let day = crate::dashboard::day(now);
    let tx = db.unchecked_transaction()?;
    let mut snapshot = json!({"day":day,"total":total,"done":total-failed,"stopped":stopped});
    if !names.is_empty()
        && tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM preferences WHERE name='legacy_site_names')",
            [],
            |r| r.get::<_, bool>(0),
        )?
    {
        snapshot["failedSites"] = json!(names);
    }
    tx.execute(
        "INSERT INTO events(day,kind,scope,reason,created,snapshot) VALUES(?,'manual','',?,?,?)",
        params![day, reason, now, snapshot.to_string()],
    )?;
    let id = tx.last_insert_rowid();
    let count=tx.execute("INSERT INTO deliveries(event,channel,revision) SELECT ?,c.id,c.revision FROM channels c JOIN manual_policy p ON p.channel=c.id WHERE c.enabled AND c.id IN ('ntfy','webhook') AND p.policy IN ('all',?)",params![id,reason])?;
    if count == 0 {
        return Ok(None);
    }
    tx.commit()?;
    Ok(Some(id))
}

pub fn send_manual(
    db: &mut Connection,
    config: &crate::channels::Settings,
    id: i64,
) -> Result<Vec<Value>> {
    let mut receipts = vec![];
    for job in claim_batch(db, crate::runner::now(), false, Some(id))? {
        let (status, delay) = config.mobile(&job.message);
        receipts.push(json!({"channel":job.message.channel,"status":status}));
        record(db, job, crate::runner::now(), status, delay)?;
    }
    Ok(receipts)
}
