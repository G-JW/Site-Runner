// One foreground selection. No site is claimed until the prior item returns.
// Pending selections are discarded on process recovery, never auto-resumed.
use crate::{
    catalog, dashboard,
    engine::{self, Result},
    runner,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;
pub fn busy(db: &Connection) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM manual_queue WHERE job IS NULL AND cancelled=0)",
        [],
        |r| r.get(0),
    )?)
}
pub fn cancel(db: &Connection) -> Result<()> {
    let changed = db.execute(
        "UPDATE manual_queue SET cancelled=1 WHERE job IS NULL AND cancelled=0",
        [],
    )?;
    // Crash recovery only cancels outstanding selections, never emits a new batch.
    if changed > 0 && db.is_autocommit() {
        report(db, true)?;
    }
    Ok(())
}
pub fn start(db: &mut Connection, input: &Value) -> Result<()> {
    let ids: Vec<String> = serde_json::from_value(input["ids"].clone())?;
    if ids.is_empty() || ids.len() > 500 {
        return Err("请选择 1 至 500 项".into());
    }
    let tx = db.transaction()?;
    if busy(&tx)? {
        return Err("手动批次进行中".into());
    }
    tx.execute("DELETE FROM manual_queue", [])?;
    for (pos, id) in ids.iter().enumerate() {
        if tx.execute(
            "INSERT OR IGNORE INTO manual_queue(position,task) SELECT ?,id FROM catalog WHERE id=?",
            params![pos, id],
        )? != 1
        {
            return Err("任务重复或不存在".into());
        }
    }
    tx.commit()?;
    Ok(())
}
pub fn next(db: &mut Connection, ts: i64) -> Result<Option<i64>> {
    let tx = db.transaction()?;
    let Some(task)=tx.query_row("SELECT task FROM manual_queue WHERE job IS NULL AND NOT cancelled ORDER BY position LIMIT 1",[],|r|r.get::<_,String>(0)).optional()? else{return Ok(None)};
    let mut t = catalog::list(&tx)?
        .into_iter()
        .find(|s| s.id == task)
        .ok_or("任务已移除")?
        .task();
    t.source = "manual".into();
    let key: String = tx.query_row("SELECT hex(randomblob(16))", [], |r| r.get(0))?;
    let id = engine::insert(&tx, &t, &dashboard::day(ts), ts, ts + 60, None, &key)?;
    tx.execute(
        "UPDATE manual_queue SET job=? WHERE task=?",
        params![id, task],
    )?;
    tx.commit()?;
    Ok(Some(id))
}
pub fn progress(db: &Connection) -> Result<Value> {
    let raw: String = db.query_row(
        "SELECT json_object('size',count(*),'cancelled',coalesce(sum(q.cancelled),0),
 'pending',count(*) FILTER(WHERE q.job IS NULL AND NOT q.cancelled),
 'done',count(*) FILTER(WHERE j.state='done'),
 'failed',json_group_array(q.task) FILTER(WHERE j.state IN ('failed','missed')),
 'unknown',count(*) FILTER(WHERE j.state='unknown'),
 'attempted',count(*) FILTER(WHERE j.generation>0))
 FROM manual_queue q LEFT JOIN jobs j ON j.id=q.job",
        [],
        |r| r.get(0),
    )?;
    Ok(serde_json::from_str(&raw)?)
}
pub fn run_next(db: &mut Connection, batch: &mut runner::Batch) -> Result<()> {
    if let Some(id) = next(db, runner::now())? {
        batch.run(db, id, false, false)?;
        if !busy(db)? {
            report(db, false)?;
        }
    }
    Ok(())
}

fn report(db: &Connection, stopped: bool) -> Result<()> {
    let p = progress(db)?;
    let attempted = p["attempted"].as_u64().unwrap_or_default() as usize;
    let done = p["done"].as_u64().unwrap_or_default() as usize;
    let names = db.prepare("SELECT c.name FROM manual_queue q JOIN jobs j ON j.id=q.job JOIN catalog c ON c.id=q.task WHERE j.generation>0 AND j.state!='done' ORDER BY q.position")?
        .query_map([],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    crate::notify::manual_report(
        db,
        attempted,
        attempted.saturating_sub(done),
        stopped,
        runner::now(),
        &names,
    )?;
    Ok(())
}
