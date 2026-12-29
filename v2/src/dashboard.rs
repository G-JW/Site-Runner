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
fn task(name: &str) -> Task {
    let mut t = Task::demo(name, name);
    t.zone = iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".into());
    t.site_zone = t.zone.clone();
    t
}
pub fn arrange(db: &mut Connection, ts: i64) -> Result<()> {
    let due = ts + 5;
    let day = day(due);
    if summary(db, &day)?["total"] != 0 {
        return Err("这一天已有计划，请查看日历".into());
    }
    let tx = db.transaction()?;
    for name in ["done", "ready", "login"] {
        schedule(&tx, &task(name), &day, due, due + 86400)?;
    }
    tx.commit()?;
    Ok(())
}
pub fn configure(db: &mut Connection, hour: i64, minute: i64, enabled: bool) -> Result<()> {
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) {
        return Err("时间无效".into());
    }
    let ts = now();
    for name in ["done", "ready", "login"] {
        let mut t = task(name);
        t.cron = format!("{minute} {hour} * * *");
        planner::revise(db, &t, ts, enabled)?;
    }
    planner::expand(db, ts)?;
    db.execute(
        "INSERT OR REPLACE INTO preferences VALUES('daily',?)",
        [json!({"hour":hour,"minute":minute,"enabled":enabled}).to_string()],
    )?;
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
            "SELECT id FROM jobs WHERE state='pending' AND due<=? ORDER BY due,id LIMIT 1",
            [now()],
            |r| r.get(0),
        )
        .optional()?)
}
pub fn delay(db: &Connection) -> Result<u64> {
    let at:Option<i64>=db.query_row("SELECT MIN(ts) FROM (SELECT MIN(due) ts FROM jobs WHERE state='pending' UNION ALL SELECT MIN(next_try) FROM deliveries WHERE state='pending')",[],|r|r.get(0))?;
    Ok((at.unwrap_or(now() + 900) - now()).clamp(0, 900) as u64)
}
fn rows(db: &Connection, sql: &str) -> Result<Value> {
    let s: String = db.query_row(sql, [], |r| r.get(0))?;
    Ok(serde_json::from_str(&s)?)
}
pub fn snapshot(db: &Connection) -> Result<Value> {
    let mut days = serde_json::Map::new();
    for d in db
        .prepare("SELECT DISTINCT day FROM jobs ORDER BY day DESC LIMIT 366")?
        .query_map([], |r| r.get::<_, String>(0))?
    {
        let d = d?;
        days.insert(d.clone(), summary(db, &d)?);
    }
    let drafts=rows(db,"SELECT json_group_array(json_object('row',rowid,'name',id,'revision',revision,'stage',stage,'cron',json_extract(body,'$.cron'),'target',json_extract(body,'$.name'))) FROM drafts d WHERE revision=(SELECT max(revision) FROM drafts WHERE id=d.id) OR stage='active'")?;
    let jobs=rows(db,"SELECT json_group_array(json_object('id',id,'day',day,'name',task,'state',state,'code',code,'count',generation,'due',due,'writes',(SELECT coalesce(sum(writes),0) FROM attempts WHERE job=j.id))) FROM (SELECT * FROM jobs ORDER BY due DESC,id DESC LIMIT 1000) j")?;
    let attempts=rows(db,"SELECT json_group_array(json_object('id',job,'time',started,'phase',phase,'code',code,'writes',writes)) FROM (SELECT * FROM attempts ORDER BY started DESC LIMIT 500)")?;
    let mut notices = Vec::new();
    let mut stmt=db.prepare("SELECT e.id,d.channel,e.kind,e.reason,e.snapshot,d.state,e.created FROM deliveries d JOIN events e ON e.id=d.event ORDER BY e.id DESC LIMIT 100")?;
    let mut data = stmt.query([])?;
    while let Some(r) = data.next()? {
        let m = notify::message(
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get_ref(3)?.as_str()?,
            &serde_json::from_str(r.get_ref(4)?.as_str()?)?,
            false,
            false,
        )?;
        notices.push(json!({"message":m,"state":r.get::<_,String>(5)?,"at":r.get::<_,i64>(6)?}));
    }
    Ok(
        json!({"drafts":drafts,"today":day(now()),"days":days,"jobs":jobs,"notices":notices,"attempts":attempts,"daily":daily(db)?}),
    )
}
pub fn repair(db: &mut Connection, id: i64) -> Result<()> {
    let today = day(now());
    let allowed:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE id=? AND day=? AND (code='LOGIN_REQUIRED' OR state='unknown'))",params![id,today],|r|r.get(0))?;
    if !allowed || !retry(db, id, now())? {
        return Err("当前无法复查".into());
    }
    Ok(())
}
