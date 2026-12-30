use crate::engine::{insert, Result, Task};
use chrono::{DateTime, Duration, TimeZone};
use chrono_tz::Tz;
use croner::Cron;
use rusqlite::{params, Connection};

pub fn revise(db: &Connection, task: &Task, now: i64, enabled: bool) -> Result<()> {
    let _: Cron = task.cron.parse()?;
    let _: Tz = task.zone.parse()?;
    let _: Tz = task.site_zone.parse()?;
    expand(db, now)?;
    let guard = if db.is_autocommit() {
        Some(db.unchecked_transaction()?)
    } else {
        None
    };
    let tx = db;
    tx.execute(
        "UPDATE versions SET ends=? WHERE task=? AND ends IS NULL",
        params![now, task.id],
    )?;
    tx.execute("DELETE FROM jobs WHERE version IS NOT NULL AND task=? AND due>? AND generation=0 AND state='pending'",params![task.id,now])?;
    if enabled {
        tx.execute(
            "INSERT INTO versions(task,spec,starts,cursor) VALUES(?,?,?,?)",
            params![task.id, serde_json::to_string(task)?, now, now],
        )?;
    }
    if let Some(tx) = guard {
        tx.commit()?;
    }
    Ok(())
}

// Enumerate local wall-clock triggers so the repeated DST hour has one logical key.
// The caller must finish expansion for all versions before it settles any day.
pub fn expand(db: &Connection, now: i64) -> Result<()> {
    if paused(db)? {
        return Ok(());
    }
    let plans = db
        .prepare("SELECT id,spec,cursor FROM versions WHERE ends IS NULL")?
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, spec, mut cursor) in plans {
        let t: Task = serde_json::from_str(&spec)?;
        let tz: Tz = t.zone.parse()?;
        let cron: Cron = t.cron.parse()?;
        let local = |ts| DateTime::from_timestamp(ts, 0).unwrap().with_timezone(&tz);
        let end_day = local(now).date_naive() + Duration::days(2);
        let end = tz
            .from_local_datetime(&end_day.and_hms_opt(0, 0, 0).unwrap())
            .earliest()
            .ok_or("本地午夜不存在")?
            .timestamp()
            - 1;
        while cursor < end {
            let until = end.min(cursor + 3600);
            let guard = if db.is_autocommit() {
                Some(db.unchecked_transaction()?)
            } else {
                None
            };
            let tx = db;
            let mut at = local(cursor).naive_local().and_utc();
            let limit = local(until)
                .naive_local()
                .and_utc()
                .max(at + Duration::seconds(until - cursor));
            while let Ok(next) = cron.find_next_occurrence(&at, false) {
                if next > limit || next <= at {
                    break;
                }
                at = next;
                let wall = next.naive_utc();
                let Some(time) = map_wall(tz, wall) else {
                    continue;
                };
                let due = time.timestamp();
                if due <= cursor || due > until {
                    continue;
                }
                let cutoff = if !t.catch_up && time.naive_local() != wall {
                    due - 1
                } else if t.catch_up {
                    due + 86400
                } else {
                    due + 59
                };
                // Calendar and reports follow the desktop day. The check-in
                // ledger independently derives the site's business day from due.
                let day = if t.source == "real" {
                    crate::dashboard::day(due)
                } else {
                    wall.date().to_string()
                };
                insert(&tx, &t, &day, due, cutoff, Some(id), &wall.to_string())?;
            }
            tx.execute(
                "UPDATE versions SET cursor=? WHERE id=?",
                params![until, id],
            )?;
            if let Some(tx) = guard {
                tx.commit()?;
            }
            cursor = until;
        }
    }
    Ok(())
}

pub fn paused(db: &Connection) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM preferences WHERE name='paused_at')",
        [],
        |r| r.get(0),
    )?)
}

// Only future, unclaimed work is removed. Keep the version and its cadence
// so edits made while paused still apply after resume.
pub fn set_paused(db: &mut Connection, ts: i64, value: bool) -> Result<()> {
    let tx = db.transaction()?;
    if paused(&tx)? == value {
        return Ok(());
    }
    if value {
        expand(&tx, ts)?;
        tx.execute("INSERT INTO preferences VALUES('paused_at',?)", [ts])?;
        tx.execute("DELETE FROM jobs WHERE due>? AND generation=0 AND state='pending' AND json_extract(spec,'$.source') NOT IN ('manual','trial')",[ts])?;
        crate::engine::settle(&tx, &crate::dashboard::day(ts), ts)?;
    } else {
        tx.execute("DELETE FROM preferences WHERE name='paused_at'", [])?;
        tx.execute(
            "UPDATE versions SET cursor=max(starts,?) WHERE ends IS NULL",
            [ts],
        )?;
        expand(&tx, ts)?;
    }
    tx.commit()?;
    Ok(())
}

fn map_wall(tz: Tz, wall: chrono::NaiveDateTime) -> Option<DateTime<Tz>> {
    (0..=180).find_map(|offset| {
        tz.from_local_datetime(&(wall + Duration::minutes(offset)))
            .earliest()
    })
}

pub fn upcoming(t: &Task, now: i64) -> Result<Vec<String>> {
    preview_times(&t.zone, &t.cron, t.catch_up, now)
}

pub(crate) fn preview_times(
    zone: &str,
    expression: &str,
    catch_up: bool,
    now: i64,
) -> Result<Vec<String>> {
    let tz: Tz = zone.parse()?;
    let cron: Cron = expression.parse()?;
    let mut at = DateTime::from_timestamp(now, 0)
        .ok_or("时间超出范围")?
        .with_timezone(&tz)
        .naive_local()
        .and_utc();
    let mut times = Vec::new();
    // A repeated local hour can contain up to sixty past minute triggers.
    for _ in 0..256 {
        let Ok(next) = cron.find_next_occurrence(&at, false) else {
            break;
        };
        if next <= at {
            break;
        }
        at = next;
        let wall = next.naive_utc();
        if let Some(time) = map_wall(tz, wall) {
            if time.timestamp() > now && (catch_up || time.naive_local() == wall) {
                times.push(time.format("%Y-%m-%d %H:%M").to_string());
                if times.len() == 3 {
                    break;
                }
            }
        }
    }
    Ok(times)
}
