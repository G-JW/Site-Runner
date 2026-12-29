use crate::engine::Result;
use rusqlite::{params, Connection};
use serde_json::{json, Value};

pub fn page(db: &Connection, day: &str, task: &str, status: &str, index: u32) -> Result<Value> {
    let mut stmt=db.prepare("SELECT j.id,j.task,a.started,a.phase,a.code,a.writes,a.generation,json_extract(j.spec,'$.source')
 FROM attempts a JOIN jobs j ON j.id=a.job
 WHERE (?1='' OR j.day=?1) AND (?2='' OR j.task=?2)
 AND (?3='' OR ?3=CASE WHEN a.code IN ('CHECKED_IN','ALREADY_DONE','CONFIRMED_DONE') THEN 'success'
 WHEN a.code='SUBMISSION_UNKNOWN' THEN 'unknown' WHEN a.ended IS NULL THEN 'running' ELSE 'failed' END)
 ORDER BY a.started DESC,a.job DESC,a.generation DESC LIMIT 50 OFFSET ?4")?;
    let rows=stmt.query_map(params![day,task,status,i64::from(index)*50],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"name":r.get::<_,String>(1)?,"time":r.get::<_,i64>(2)?,"phase":r.get::<_,String>(3)?,"code":r.get::<_,Option<String>>(4)?,"writes":r.get::<_,Option<i64>>(5)?,"generation":r.get::<_,i64>(6)?,"source":r.get::<_,String>(7)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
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
