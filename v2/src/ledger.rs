//! Each scenario is an isolated mock dataset with one scheduled group.
//! Only the Rust coordinator writes here. Timestamps are Unix seconds.
use rusqlite::{params, Connection, Result, Transaction};

pub struct Lease {
    dataset: String,
    generation: i64,
}

pub fn init(db: &Connection) -> Result<()> {
    db.execute_batch(
        "
 PRAGMA synchronous=FULL;
 PRAGMA foreign_keys=ON;
 CREATE TABLE IF NOT EXISTS items(
 dataset TEXT, task TEXT, day TEXT, state TEXT DEFAULT 'pending',
 generation INTEGER DEFAULT 0, deadline INTEGER, PRIMARY KEY(dataset,task,day));
 CREATE TABLE IF NOT EXISTS attempts(
 dataset TEXT,task TEXT,generation INTEGER,started INTEGER,phase TEXT,
 PRIMARY KEY(dataset,task,generation));
 CREATE TABLE IF NOT EXISTS actions(
 dataset TEXT,activity TEXT,account TEXT,business_day TEXT,action TEXT,
 generation INTEGER,state TEXT,
 PRIMARY KEY(dataset,activity,account,business_day,action));
 CREATE TABLE IF NOT EXISTS events(
 id INTEGER PRIMARY KEY,dataset TEXT,day TEXT,kind TEXT,reason TEXT,
 completed INTEGER,total INTEGER,UNIQUE(dataset,day,kind,reason));
 CREATE TABLE IF NOT EXISTS deliveries(
 event INTEGER REFERENCES events(id),channel TEXT,state TEXT DEFAULT 'pending',
 attempts INTEGER DEFAULT 0,next_try INTEGER,last_response INTEGER,
 PRIMARY KEY(event,channel));",
    )
}

pub fn plan(db: &mut Connection, dataset: &str) -> Result<()> {
    let tx = db.transaction()?;
    for task in ["done", "ready", "login"] {
        tx.execute(
            "INSERT INTO items(dataset,task,day) VALUES(?,?,'2026-12-29') ON CONFLICT DO NOTHING",
            [dataset, task],
        )?;
    }
    tx.commit()
}

pub fn claim(db: &mut Connection, dataset: &str, now: i64) -> Result<Option<Lease>> {
    let tx = db.transaction()?;
    let n=tx.execute("UPDATE items SET state='running',generation=generation+1,deadline=? WHERE dataset=? AND state='pending'",params![now+60,dataset])?;
    if n != 3 {
        return Ok(None);
    }
    let generation = tx.query_row(
        "SELECT generation FROM items WHERE dataset=?",
        [dataset],
        |r| r.get(0),
    )?;
    tx.execute("INSERT INTO attempts SELECT dataset,task,generation,?,'prepare' FROM items WHERE dataset=?",params![now,dataset])?;
    tx.commit()?;
    Ok(Some(Lease {
        dataset: dataset.into(),
        generation,
    }))
}

pub fn permit(db: &mut Connection, l: &Lease, now: i64) -> Result<bool> {
    let tx = db.transaction()?;
    let n = tx.execute(
        "INSERT INTO actions SELECT dataset,'demo','profile-ready',day,'check',generation,'intent'
 FROM items WHERE dataset=? AND task='ready' AND generation=? AND deadline>? AND state='running'
 ON CONFLICT DO NOTHING",
        params![l.dataset, l.generation, now],
    )?;
    if n == 0 {
        return Ok(false);
    }
    tx.execute(
        "UPDATE attempts SET phase='intent' WHERE dataset=? AND generation=? AND task='ready'",
        params![l.dataset, l.generation],
    )?;
    tx.commit()?;
    Ok(true)
}

fn enqueue(tx: &Transaction, dataset: &str, reason: &str) -> Result<()> {
    for (kind, cause) in [("alert", reason), ("daily", "")] {
        tx.execute(
            "INSERT INTO events(dataset,day,kind,reason,completed,total)
 SELECT dataset,day,?2,?3,sum(state IN ('already','checked')),count(*) FROM items
 WHERE dataset=?1 GROUP BY dataset,day HAVING sum(state IN ('pending','running'))=0
 ON CONFLICT DO NOTHING",
            params![dataset, kind, cause],
        )?;
        tx.execute("INSERT INTO deliveries(event,channel) SELECT id,'mobile' FROM events WHERE dataset=? AND kind=? ON CONFLICT DO NOTHING",[dataset,kind])?;
    }
    tx.execute("INSERT INTO deliveries(event,channel) SELECT id,'desktop' FROM events WHERE dataset=? AND kind='alert' ON CONFLICT DO NOTHING",[dataset])?;
    Ok(())
}

/// Called only after the fixture's entire evidence envelope passed validation.
pub fn finish(db: &mut Connection, l: &Lease, now: i64) -> Result<bool> {
    let tx = db.transaction()?;
    if tx.execute(
        "UPDATE actions SET state='confirmed' WHERE dataset=? AND generation=? AND state='intent'",
        params![l.dataset, l.generation],
    )? != 1
    {
        return Ok(false);
    }
    if tx.execute("UPDATE items SET state=CASE task WHEN 'done' THEN 'already' WHEN 'ready' THEN 'checked' ELSE 'login_required' END
 WHERE dataset=? AND generation=? AND deadline>? AND state='running'",params![l.dataset,l.generation,now])?!=3{return Ok(false)}
    tx.execute(
        "UPDATE attempts SET phase='final' WHERE dataset=? AND generation=?",
        params![l.dataset, l.generation],
    )?;
    enqueue(&tx, &l.dataset, "LOGIN_REQUIRED")?;
    tx.commit()?;
    Ok(true)
}

/// On startup or after reaping a failed worker. The caller owns the single-instance lock. A pre-intent
/// worker cannot click without a live reply pipe. Intent is never cleared.
pub fn recover(db: &mut Connection, now: i64) -> Result<()> {
    let tx = db.transaction()?;
    let datasets = tx
        .prepare(
            "SELECT DISTINCT dataset FROM items WHERE state='running'
          AND (deadline<=? OR EXISTS (SELECT 1 FROM actions WHERE actions.dataset=items.dataset))",
        )?
        .query_map([now], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>>>()?;
    for id in datasets {
        let intent: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM actions WHERE dataset=?)",
            [&id],
            |r| r.get(0),
        )?;
        tx.execute("UPDATE attempts SET phase='interrupted' WHERE dataset=? AND phase IN ('prepare','intent')",[&id])?;
        if intent {
            tx.execute("UPDATE items SET state=CASE task WHEN 'ready' THEN 'unknown' ELSE 'interrupted' END WHERE dataset=? AND state='running'",[&id])?;
            enqueue(&tx, &id, "SUBMISSION_UNKNOWN")?;
        } else {
            tx.execute(
                "UPDATE items SET state='pending' WHERE dataset=? AND state='running'",
                [&id],
            )?;
        }
    }
    tx.commit()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    #[test]
    fn stale_generation_and_unknown_cannot_write() {
        let mut db = Connection::open_in_memory().unwrap();
        init(&db).unwrap();
        plan(&mut db, "case").unwrap();
        plan(&mut db, "case").unwrap();
        let a = claim(&mut db, "case", 100).unwrap().unwrap();
        assert!(claim(&mut db, "case", 101).unwrap().is_none());
        recover(&mut db, 200).unwrap();
        let b = claim(&mut db, "case", 201).unwrap().unwrap();
        assert!(!permit(&mut db, &a, 202).unwrap());
        assert!(permit(&mut db, &b, 202).unwrap());
        assert!(!permit(&mut db, &b, 203).unwrap());
        recover(&mut db, 300).unwrap();
        assert!(claim(&mut db, "case", 301).unwrap().is_none());
        assert!(!finish(&mut db, &b, 302).unwrap());
        assert_eq!(count(&db, "select count(*) from items"), 3);
        assert_eq!(
            count(&db, "select count(*) from items where state='unknown'"),
            1
        );
    }
    fn count(db: &Connection, q: &str) -> i64 {
        db.query_row(q, [], |r| r.get(0)).unwrap()
    }
    #[test]
    fn outbox_atomic_and_daily_snapshot_unique() {
        let mut db = Connection::open_in_memory().unwrap();
        init(&db).unwrap();
        plan(&mut db, "case").unwrap();
        let a = claim(&mut db, "case", 100).unwrap().unwrap();
        assert!(permit(&mut db, &a, 101).unwrap());
        db.execute_batch("CREATE TRIGGER fail BEFORE INSERT ON deliveries BEGIN SELECT RAISE(ABORT,'full'); END;").unwrap();
        assert!(finish(&mut db, &a, 102).is_err());
        assert_eq!(count(&db, "select count(*) from events"), 0);
        db.execute_batch("DROP TRIGGER fail").unwrap();
        assert!(finish(&mut db, &a, 103).unwrap());
        assert!(!finish(&mut db, &a, 104).unwrap());
        assert_eq!(count(&db, "select count(*) from deliveries"), 3);
        assert_eq!(
            count(
                &db,
                "select count(*) from events where kind='daily' and completed=2 and total=3"
            ),
            1
        );
    }
}

#[test]
fn restart_with_live_deadline_fences_intent_on_disk() {
    use rusqlite::Connection;
    let path = std::env::temp_dir().join(format!(
        "lab-{}-{}.sqlite",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut db = Connection::open(&path).unwrap();
    init(&db).unwrap();
    plan(&mut db, "interrupted").unwrap();
    let lease = claim(&mut db, "interrupted", 100).unwrap().unwrap();
    assert!(permit(&mut db, &lease, 101).unwrap());
    drop(db);
    let mut db = Connection::open(&path).unwrap();
    init(&db).unwrap();
    recover(&mut db, 102).unwrap();
    assert!(!finish(&mut db, &lease, 103).unwrap());
    assert!(claim(&mut db, "interrupted", 104).unwrap().is_none());
    assert_eq!(
        db.query_row("SELECT reason FROM events WHERE kind='alert'", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap(),
        "SUBMISSION_UNKNOWN"
    );
    drop(db);
    std::fs::remove_file(path).unwrap();
}
