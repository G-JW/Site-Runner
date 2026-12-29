//! Bounded, opt-in wall-clock soak. Uses no user database, external site or push channel.
use crate::{
    dashboard,
    engine::{self, Result},
    notify, planner,
    runner::{self, now},
};
use rusqlite::Connection;
use serde_json::json;
use std::{
    fs,
    io::Write,
    path::Path,
    time::{Duration, Instant},
};

pub fn start(dir: &Path) -> Result<()> {
    fs::create_dir(dir)?;
    let mut log = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(dir.join("progress.jsonl"))?;
    let start = now();
    let timer = Instant::now();
    let mut db = Connection::open(dir.join("soak.sqlite"))?;
    engine::init(&db)?;
    let mut t = engine::Task::demo("ready", "wall-clock");
    t.cron = "0 * * * *".into();
    t.zone = "UTC".into();
    t.site_zone = t.zone.clone();
    planner::revise(&db, &t, start, true)?;
    engine::schedule(
        &db,
        &t,
        &chrono::Utc::now().date_naive().to_string(),
        start,
        start + 60,
    )?;
    let pid = std::process::id();
    writeln!(
        log,
        "{}",
        json!({"started":start,"pid":pid,"durationHours":72})
    )?;
    log.sync_data()?;
    loop {
        let ts = now();
        planner::expand(&db, ts)?;
        while let Some(id) = dashboard::due(&db)? {
            runner::run(&mut db, id, false)?;
        }
        notify::drain(&mut db, now(), |_| (200, None))?;
        let (attempts,failed,writes,days):(i64,i64,i64,i64)=db.query_row("SELECT count(*),count(*) FILTER(WHERE state!='done'),(SELECT coalesce(sum(writes),0) FROM attempts),count(DISTINCT day) FROM jobs WHERE due<=?",[ts],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
        let elapsed = timer.elapsed().as_secs();
        let complete = elapsed >= 72 * 3600;
        let ok = failed == 0 && writes == days;
        writeln!(
            log,
            "{}",
            json!({"at":ts,"elapsed":elapsed,"jobs":attempts,"failed":failed,"writes":writes,"days":days,"complete":complete,"healthy":ok})
        )?;
        log.sync_data()?;
        if dir.join("STOP").exists() {
            return Err("验证已取消".into());
        }
        if complete {
            return if ok {
                Ok(())
            } else {
                Err("长稳检查未通过".into())
            };
        }
        std::thread::sleep(Duration::from_secs(
            dashboard::delay(&db)?
                .clamp(1, 300)
                .min(72 * 3600 - elapsed),
        ));
    }
}
