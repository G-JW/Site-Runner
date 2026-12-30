use crate::{engine::*, notify, planner, runner::now};
use chrono::{DateTime, Local};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

pub fn day(ts: i64) -> String {
    DateTime::from_timestamp(ts, 0)
        .unwrap()
        .with_timezone(&Local)
        .date_naive()
        .to_string()
}
pub(crate) fn task(name: &str) -> Task {
    let mut t = Task::demo(name, name);
    t.zone = iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".into());
    t.site_zone = t.zone.clone();
    t
}
pub fn arrange(db: &mut Connection, ts: i64) -> Result<()> {
    if planner::paused(db)? {
        return Err("请先恢复自动计划".into());
    }
    let due = ts + 5;
    let day = day(due);
    if summary(db, &day)?["total"] != 0 {
        return Err("这一天已有计划，请查看日历".into());
    }
    let tx = db.transaction()?;
    for s in crate::catalog::list(&tx)?.into_iter().filter(|s| s.enabled) {
        schedule(&tx, &s.task(), &day, due, due + 86400)?;
    }
    tx.commit()?;
    Ok(())
}
pub fn configure(
    db: &mut Connection,
    hour: i64,
    minute: i64,
    enabled: bool,
    catch_up: bool,
) -> Result<()> {
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) {
        return Err("时间无效".into());
    }
    let ts = now();
    let tx = db.transaction()?;
    let config = json!({"hour":hour,"minute":minute,"enabled":enabled,"catchUp":catch_up});
    for s in crate::catalog::list(&tx)? {
        crate::catalog::refresh(&tx, &s, ts, &config)?
    }
    planner::expand(&tx, ts)?;
    settle(&tx, &day(ts), ts)?;
    tx.execute(
        "INSERT OR REPLACE INTO preferences VALUES('daily',?)",
        [config.to_string()],
    )?;
    tx.commit()?;
    Ok(())
}
pub fn daily(db: &Connection) -> Result<Value> {
    Ok(serde_json::from_str(
        &db.query_row(
            "SELECT value FROM preferences WHERE name='daily'",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .unwrap_or_else(|| json!({"enabled":false,"hour":9,"minute":0}).to_string()),
    )?)
}
pub fn due(db: &Connection) -> Result<Option<i64>> {
    Ok(db
        .query_row(
            "SELECT id FROM jobs WHERE state='pending' AND json_extract(spec,'$.source') NOT IN ('trial','manual') AND due<=? ORDER BY due,id LIMIT 1",
            [now()],
            |r| r.get(0),
        )
        .optional()?)
}
pub fn delay(db: &Connection) -> Result<u64> {
    delay_with_channels(db, true)
}
pub fn delay_with_channels(db: &Connection, enabled: bool) -> Result<u64> {
    let at:Option<i64>=db.query_row("SELECT MIN(ts) FROM (SELECT MIN(due) ts FROM jobs WHERE state='pending' AND json_extract(spec,'$.source') NOT IN ('trial','manual') UNION ALL SELECT MIN(next_try) FROM deliveries d WHERE d.state='pending' AND ? AND NOT EXISTS(SELECT 1 FROM deliveries busy WHERE busy.channel=d.channel AND busy.state='sending'))",[enabled],|r|r.get(0))?;
    Ok((at.unwrap_or(now() + 900) - now()).clamp(0, 900) as u64)
}
fn rows(db: &Connection, sql: &str) -> Result<Value> {
    let s: String = db.query_row(sql, [], |r| r.get(0))?;
    Ok(serde_json::from_str(&s)?)
}
pub fn calendar(db: &Connection, selected: &str) -> Result<Value> {
    use chrono::{Datelike, NaiveDate};
    let date = NaiveDate::parse_from_str(selected, "%Y-%m-%d")?;
    if selected != date.to_string() || !(1..=9999).contains(&date.year()) {
        return Err("日期无效".into());
    }
    let month = date.format("%Y-%m").to_string();
    let start = format!("{month}-01");
    let end = format!("{month}-31");
    let tx = db.unchecked_transaction()?;
    let mut days = serde_json::Map::new();
    for row in tx.prepare("SELECT DISTINCT day FROM jobs WHERE day BETWEEN ? AND ? AND json_extract(spec,'$.source') NOT IN ('trial','manual')")?.query_map(params![start,end],|r|r.get::<_,String>(0))? {
        let key=row?;
        days.insert(key.clone(),summary(&tx,&key)?);
    }
    let incomplete = if tx.table_exists(None, "run_records")? {
        let raw:String=tx.query_row("SELECT json_group_array(DISTINCT date(started_at,'localtime')) FROM run_records WHERE date(started_at,'localtime') BETWEEN ? AND ?",params![start,end],|r|r.get(0))?;
        serde_json::from_str(&raw)?
    } else {
        json!([])
    };
    let jobs = details(&tx, selected)?;
    tx.commit()?;
    Ok(json!({"days":days,"jobs":jobs,"incomplete":incomplete}))
}

pub fn snapshot(db: &Connection) -> Result<Value> {
    snapshot_for(db, false)
}
pub fn desktop_snapshot(db: &Connection) -> Result<Value> {
    snapshot_for(db, true)
}
fn snapshot_for(db: &Connection, desktop: bool) -> Result<Value> {
    let today = day(now());
    let mut days = serde_json::Map::new();
    if desktop {
        let today_summary = summary(db, &today)?;
        if today_summary["total"] != 0 {
            days.insert(today.clone(), today_summary);
        }
    } else {
        for d in db
        .prepare("SELECT DISTINCT day FROM jobs WHERE json_extract(spec,'$.source') NOT IN ('trial','manual') ORDER BY day DESC LIMIT 366")?
        .query_map([], |r| r.get::<_, String>(0))?
    {
        let d = d?;
        days.insert(d.clone(), summary(db, &d)?);
    }
    }
    let incomplete = if !desktop && db.table_exists(None, "run_records")? {
        rows(db,"SELECT json_group_array(d) FROM (SELECT DISTINCT date(started_at,'localtime') d FROM run_records WHERE date(started_at,'localtime') IS NOT NULL ORDER BY d DESC LIMIT 366)")?
    } else {
        json!([])
    };
    let mut drafts=rows(db,"SELECT json_group_array(json_object('row',rowid,'name',id,'revision',revision,'stage',stage,'cron',json_extract(body,'$.cron'),'target',json_extract(body,'$.name'),'postPath',json_extract(body,'$.postPath'),'demoDay',json_extract(body,'$.demoDay'),'site',json_extract(body,'$.site'))) FROM drafts d WHERE revision=(SELECT max(revision) FROM drafts WHERE id=d.id) OR stage='active'")?;

    // Load optional desktop metadata in one pass, not two queries per site.
    let mut meta = std::collections::HashMap::new();
    if desktop {
        let mut stmt = db.prepare(
            "SELECT d.rowid,i.label,i.folder,i.original_policy,l.details
            FROM drafts d LEFT JOIN imported_sites i ON i.id=d.id
            LEFT JOIN live_overview l ON l.draft=d.rowid
            WHERE d.revision=(SELECT max(revision) FROM drafts WHERE id=d.id)",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let label = r
                .get::<_, Option<String>>(1)?
                .map(|name| (name, r.get::<_, Option<String>>(2), r.get::<_, String>(3)));
            let legacy = if let Some((name, folder, policy)) = label {
                json!({"label":name,"folder":folder?,"policy":policy?})
            } else {
                Value::Null
            };
            let live = r
                .get::<_, Option<String>>(4)?
                .map(|s| serde_json::from_str::<Value>(&s))
                .transpose()?
                .unwrap_or_default();
            meta.insert(r.get::<_, i64>(0)?, (legacy, live));
        }
    }
    if let Some(items) = drafts.as_array_mut() {
        for item in items.iter_mut().filter(|d| d["target"] == "site") {
            if let Some((legacy, live)) = meta.remove(&item["row"].as_i64().ok_or("missing row")?) {
                item["legacy"] = legacy;
                item["live"] = live;
            }
            item["missing"] = match crate::intake::inspect(&item["site"]) {
                Ok(fields) => json!(fields),
                Err(_) => json!(["url"]),
            };
        }
    }
    let audit=rows(db,"SELECT json_group_array(json_object('at',at,'client',client,'op',operation,'allowed',allowed)) FROM (SELECT * FROM access_log ORDER BY rowid DESC LIMIT 20)")?;
    let permissions = rows(
        db,
        "SELECT json_group_object(substr(client,1,16),expires) FROM permissions WHERE client='cli' OR (client LIKE 'mcp-%' AND length(client)=36 AND abs(expires)>unixepoch())",
    )?;
    let routes = rows(
        db,
        "SELECT json_group_array(id) FROM channels WHERE enabled",
    )?;
    let mut notices = Vec::new();
    let mut stmt=db.prepare("SELECT e.id,d.channel,e.kind,e.reason,e.snapshot,d.state,e.created,d.response,d.tries,d.next_try,d.uncertain,d.revision=1,e.resolved,p.message,p.attempted FROM deliveries d JOIN events e ON e.id=d.event LEFT JOIN delivery_payload p ON p.event=d.event AND p.channel=d.channel ORDER BY e.id DESC,d.channel LIMIT 100")?;
    let mut data = stmt.query([])?;
    while let Some(r) = data.next()? {
        let m: Value = if let Some(payload) = r.get::<_, Option<String>>(13)? {
            serde_json::from_str(&payload)?
        } else {
            serde_json::to_value(notify::message(
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get_ref(3)?.as_str()?,
                &serde_json::from_str(r.get_ref(4)?.as_str()?)?,
                r.get(12)?,
                false,
            )?)?
        };
        notices.push(json!({"attempted":r.get::<_,Option<i64>>(14)?,"mock":r.get::<_,bool>(11)?,"message":m,"state":r.get::<_,String>(5)?,"at":r.get::<_,i64>(6)?,"response":r.get::<_,Option<i64>>(7)?,"tries":r.get::<_,i64>(8)?,"next":r.get::<_,i64>(9)?,"uncertain":r.get::<_,bool>(10)?}));
    }
    Ok(
        json!({"concurrency":crate::runner::concurrency(db)?,"retention":crate::history::retention(db)?,"manual":crate::manual::progress(db)?,"paused":planner::paused(db)?,"audit":audit,"permissions":permissions,"incomplete":incomplete,"routes":routes,"sites":crate::catalog::list(db)?,"drafts":drafts,"today":today,"days":days,"notices":notices,"daily":daily(db)?}),
    )
}
pub fn repair(db: &mut Connection, id: i64) -> Result<()> {
    let today = day(now());
    let allowed:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE id=? AND day=? AND (code='LOGIN_REQUIRED' OR state='unknown'))",params![id,today],|r|r.get(0))?;
    if !allowed {
        return Err("只能复查当天的异常".into());
    }
    let changed=db.execute("UPDATE jobs SET state='pending',repaired=1 WHERE day=?1 AND cutoff>=?2 AND json_extract(spec,'$.source') NOT IN ('trial','manual') AND ((id=?3 AND state='unknown') OR (code='LOGIN_REQUIRED' AND state='failed' AND EXISTS(
    SELECT 1 FROM jobs src WHERE src.id=?3 AND src.code='LOGIN_REQUIRED' AND coalesce(json_extract(src.spec,'$.browser'),'msedge')=coalesce(json_extract(jobs.spec,'$.browser'),'msedge') AND json_extract(src.spec,'$.profile')=json_extract(jobs.spec,'$.profile') AND json_extract(src.spec,'$.activity')=json_extract(jobs.spec,'$.activity'))))",params![today,now(),id])?;
    if changed == 0 {
        return Err("当前无法复查".into());
    }
    Ok(())
}

pub fn details(db: &Connection, date: &str) -> Result<Value> {
    let json:String=db.query_row("SELECT json_group_array(json_object('id',id,'day',day,'name',task,'scope',json_array(json_extract(spec,'$.profile'),json_extract(spec,'$.activity'),coalesce(json_extract(spec,'$.browser'),'msedge')),'source',json_extract(spec,'$.source'),'state',state,'code',code,'count',generation,'due',due,'writes',(SELECT coalesce(sum(writes),0) FROM attempts WHERE job=j.id)+coalesce((SELECT total FROM archived_writes WHERE job=j.id),0))) FROM (SELECT * FROM jobs WHERE day=? AND json_extract(spec,'$.source') NOT IN ('trial','manual') ORDER BY due DESC,id DESC) j",[date],|r|r.get(0))?;
    Ok(serde_json::from_str(&json)?)
}
