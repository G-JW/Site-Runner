// Only desktop commands can authorize a particular immutable draft and script.
use crate::{
    dashboard,
    engine::{self, Result, Task},
    intake, planner, runner,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{io::Write, path::Path, process::Stdio};
use url::Url;

fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    Ok(v[k]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("请填写 {k}"))?)
}
fn site(db: &Connection, row: i64) -> Result<Value> {
    let body: String =
        db.query_row("SELECT body FROM drafts WHERE rowid=?", [row], |r| r.get(0))?;
    let mut body: Value = serde_json::from_str(&body)?;
    let s = &body["site"];
    intake::inspect(s)?;
    if s["entry"] != "readOnly" {
        return Err("仅支持打开时不会提交的只读入口".into());
    }
    let origin = Url::parse(field(s, "url")?)?.origin().ascii_serialization();
    let hash = Sha256::digest(format!("{}\n{}", origin, field(s, "profile")?).as_bytes());
    let key = hash.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let base = Path::new(db.path().ok_or("缺少本地数据库")?)
        .parent()
        .ok_or("缺少目录")?
        .join("web-profiles");
    // Existing Edge directories retain their path. The action ledger uses
    // the unsuffixed key, so changing a browser cannot grant a second write.
    let dir = match s["browser"].as_str() {
        Some(browser @ ("chrome" | "chromium")) => base.join(format!("{key}-{browser}")),
        _ => base.join(&key),
    };
    for path in [&base, &dir] {
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        if let Err(e) = builder.create(path) {
            if e.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(e.into());
            }
        }
        if !path.symlink_metadata()?.is_dir() {
            return Err("无效档案目录".into());
        }
    }
    body["dir"] = json!(dir);
    body["key"] = json!(key);
    Ok(body)
}
pub fn profile_info(db: &Connection, row: i64, url: &str, check: bool) -> Result<Value> {
    let script = intake::script(db, row)?;
    if script["url"] != url {
        return Err("入口已变更".into());
    }
    let mut cfg = site(db, row)?;
    let mut files = 0;
    fn size(dir: &Path, depth: u8, n: &mut usize) -> Result<u64> {
        if depth > 32 {
            return Err("档案层级过深".into());
        }
        let mut total = 0;
        for entry in std::fs::read_dir(dir)? {
            *n += 1;
            if *n > 100000 {
                return Err("档案文件过多".into());
            }
            let entry = entry?;
            let ty = entry.file_type()?;
            if ty.is_dir() {
                total += size(&entry.path(), depth + 1, n)?;
            } else if ty.is_file() {
                total += entry.metadata()?.len();
            }
        }
        Ok(total)
    }
    if !check {
        let bytes = size(Path::new(field(&cfg, "dir")?), 0, &mut files)?;
        return Ok(json!({"bytes":bytes}));
    }
    let s = &cfg["site"];
    for key in [
        "zone",
        "accountCheck",
        "loggedIn",
        "loginRequired",
        "challenge",
    ] {
        field(s, key)?;
    }
    let zone = field(s, "zone")?.parse::<chrono_tz::Tz>()?;
    cfg["day"] = json!(chrono::Utc::now()
        .with_timezone(&zone)
        .date_naive()
        .to_string());
    let mut child = runner::node_command("worker.mjs")?
        .arg("--identity")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    writeln!(child.stdin.take().ok_or("缺少输入")?, "{}", cfg)?;
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err("检查失败，请确认档案未被占用".into());
    }
    let code: String = serde_json::from_slice(&output.stdout)?;
    Ok(json!({"code":code}))
}
pub fn login(db: &Connection, row: i64, url: &str) -> Result<()> {
    let script = intake::script(db, row)?;
    if script["url"] != url {
        return Err("入口已变更".into());
    }
    let cfg = site(db, row)?;
    let mut child = runner::node_command("worker.mjs")?
        .arg("--login")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    writeln!(child.stdin.take().ok_or("缺少输入")?, "{}", cfg)?;
    if !child.wait()?.success() {
        return Err("无法登录，请检查所选浏览器、网址和档案占用情况".into());
    }
    Ok(())
}
pub fn invalidate(db: &Connection, id: &str) -> Result<()> {
    if db.execute("DELETE FROM live_plans WHERE id=?", [id])? > 0 {
        let name = format!("web/{id}");
        db.execute(
            "UPDATE versions SET ends=? WHERE task=? AND ends IS NULL",
            params![runner::now(), name],
        )?;
        db.execute(
            "UPDATE jobs SET state='stopped',code='CANCELLED' WHERE task=? AND state='pending'",
            [name],
        )?;
    }
    Ok(())
}
pub fn status(db: &Connection, row: i64) -> Result<Value> {
    let s: Option<String> = db
        .query_row(
            "SELECT details FROM live_overview WHERE draft=?",
            [row],
            |r| r.get(0),
        )
        .optional()?;
    Ok(match s {
        Some(s) => serde_json::from_str(&s)?,
        None => Value::Null,
    })
}
fn prepare(db: &Connection, v: &Value) -> Result<(Task, Value)> {
    let row = v["row"].as_i64().ok_or("缺少版本")?;
    let script = intake::script(db, row)?;
    if script["version"] != v["expected"] {
        return Err("脚本已变更".into());
    }
    let mut cfg = site(db, row)?;
    let s = &cfg["site"];
    for k in [
        "zone",
        "accountCheck",
        "loggedIn",
        "loginRequired",
        "challenge",
        "available",
        "doneToday",
    ] {
        field(s, k)?;
    }
    let api = v["mode"] == "api" || v["mode"] == "get";
    if !api {
        field(s, "button")?;
    }
    if api {
        field(s, "statusPath")?;
    }
    let url = Url::parse(field(s, "url")?)?;
    let path = field(v, "path")?;
    validate_path(&url, path)?;
    if v["mode"] == "get"
        && (path == url.path() || url.join(field(s, "statusPath")?)?.path() == path)
    {
        return Err("签到路径必须与只读入口和核对路径不同".into());
    }
    let source = match field(v, "mode")? {
        "click" | "api" | "get" => "",
        "typescript" if script["bound"] == script["revision"] => field(&script, "source")?,
        _ => return Err("请审核脚本并保存至当前站点版本".into()),
    };
    let mut t = Task::demo(
        &format!("web/{}", field(&script, "name")?),
        field(&cfg, "key")?,
    );
    t.activity = format!("checkin:{path}");
    if let Some("chrome" | "chromium") = s["browser"].as_str() {
        t.browser = field(s, "browser")?.to_owned();
    }
    t.source = "real".into();
    t.adapter = format!("web:{row}:{}", v["expected"]);
    t.zone = field(s, "zone")?.into();
    t.site_zone = t.zone.clone();
    t.cron = cfg["cron"].as_str().unwrap_or("").into();
    cfg["mode"] = v["mode"].clone();
    cfg["path"] = json!(path);
    cfg["source"] = json!(source);
    Ok((t, cfg))
}
pub fn payload(db: &Connection, t: &Task, job: i64) -> Result<Value> {
    let row = t.adapter.split(':').nth(1).ok_or("缺少站点")?.parse()?;
    let v = status(db, row)?;
    let (approved, cfg) = prepare(db, &v)?;
    if approved.adapter != t.adapter
        || approved.id != t.id
        || approved.profile != t.profile
        || approved.activity != t.activity
        || approved.browser != t.browser
        || !match t.source.as_str() {
            "trial" => v["trial"] == job && v["code"] == "PENDING",
            "real" => v["enabled"] == 1 && v["passed"] == 1,
            _ => false,
        }
    {
        return Err("未授权".into());
    }
    Ok(cfg)
}
pub fn edit(db: &mut Connection, op: &str, v: &Value) -> Result<()> {
    if std::env::args().any(|a| a == "--smoke") {
        return Err("验证模式已禁用真实执行".into());
    }
    let row = v["row"].as_i64().ok_or("缺少版本")?;
    let tx = db.transaction()?;
    let script = intake::script(&tx, row)?;
    let id = field(&script, "name")?;
    let old = status(&tx, row)?;
    if matches!(op, "live_stop" | "live_pause" | "live_resume")
        && (old.is_null() || old["trial"] != v["trial"])
    {
        return Err("计划已变更，请重新打开".into());
    }
    if op == "live_stop" {
        invalidate(&tx, id)?;
        tx.commit()?;
        return Ok(());
    }
    let (mut task, _) = prepare(&tx, v)?;
    let now = runner::now();
    // enabled: 0 = trial only, 1 = scheduled, 2 = paused with pinned approval.
    if op == "live_pause" {
        if old["enabled"] != 1 {
            return Err("当前计划未运行".into());
        }
        planner::revise(&tx, &task, now, false)?;
        tx.execute("UPDATE jobs SET state='stopped',code='CANCELLED' WHERE task=? AND state='pending' AND version IS NOT NULL",[&task.id])?;
        tx.execute("UPDATE live_plans SET enabled=2 WHERE draft=?", [row])?;
        engine::settle(&tx, &dashboard::day(now), now)?;
        tx.commit()?;
        return Ok(());
    }
    if (op == "live_resume") != (old["paused"] == 1) {
        return Err("计划状态已变更，请重新打开".into());
    }
    if matches!(op, "live_enable" | "live_resume") {
        if old["passed"] != 1
            || ["mode", "path", "expected", "trial"]
                .iter()
                .any(|k| old[*k] != v[*k])
        {
            return Err("请先通过本版本试运行".into());
        }
        if old["enabled"] != 1 {
            planner::revise(&tx, &task, now, true)?;
            tx.execute("UPDATE live_plans SET enabled=1 WHERE draft=?", [row])?;
        }
        tx.commit()?;
        return Ok(());
    }
    if op != "live_trial" || old["enabled"] == 1 {
        return Err("请先停用计划".into());
    }
    task.source = "trial".into();
    let logical: String = tx.query_row("SELECT hex(randomblob(16))", [], |r| r.get(0))?;
    let job = engine::insert(
        &tx,
        &task,
        &dashboard::day(now),
        now,
        now + 90,
        None,
        &logical,
    )?;
    tx.execute(
        "INSERT OR REPLACE INTO live_plans(draft,id,script,mode,path,trial) VALUES(?,?,?,?,?,?)",
        params![
            row,
            id,
            v["expected"].as_i64(),
            field(v, "mode")?,
            field(v, "path")?,
            job
        ],
    )?;
    tx.commit()?;
    runner::run(db, job, false)?;
    db.execute("UPDATE live_plans SET (passed,code)=(SELECT state='done',coalesce(code,'FAILED') FROM jobs WHERE id=?1) WHERE trial=?1",[job])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::BufRead,
        net::TcpListener,
        sync::{
            atomic::{AtomicUsize, Ordering::SeqCst},
            Arc,
        },
    };
    #[test]
    #[ignore = "requires local Edge and loopback"]
    fn desktop_real_schedule() -> Result<()> {
        let server = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/", server.local_addr()?);
        let count = Arc::new(AtomicUsize::new(0));
        let writes = count.clone();
        std::thread::spawn(move || {
            for mut socket in server.incoming().flatten() {
                let writes = writes.clone();
                std::thread::spawn(move || {
                    let mut lines = std::io::BufReader::new(&socket).lines();
                    let Some(Ok(request)) = lines.next() else {
                        return;
                    };
                    for line in lines.map_while(|l| l.ok()) {
                        if line.is_empty() {
                            break;
                        }
                    }
                    if request.starts_with("POST /claim ") {
                        writes.fetch_add(1, SeqCst);
                    }
                    let html = if writes.load(SeqCst) > 0 {
                        "<p id='done'>done</p>"
                    } else {
                        r#"<button onclick="fetch('/claim',{method:'POST'}).then(()=>location.reload())">go</button>"#
                    };
                    let _=write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n<main><b>account</b>{html}</main>");
                });
            }
        });
        let root = std::env::temp_dir().join(format!(
            "live-test-{}-{}",
            std::process::id(),
            runner::now()
        ));
        std::fs::create_dir(&root)?;
        let mut db = Connection::open(root.join("lab.sqlite"))?;
        engine::init(&db)?;
        let body = json!({"name":"site","cron":"* * * * *","site":{"entry":"readOnly","url":url,"zone":"UTC","profile":"fixture","accountCheck":"b","loggedIn":"main","loginRequired":"#login","challenge":"#captcha","available":"button","button":"button","doneToday":"#done"}});
        let proposal = json!({"name":"propose_checkin","arguments":{"name":"site","id":"fixture","request":"test","version":"checkin/v2","expected":0,"cron":body["cron"],"site":body["site"],"postPath":"/claim","demoDay":chrono::Utc::now().date_naive().to_string()}});
        crate::agent::call(&mut db, &proposal)?;
        let row: i64 = db.query_row("SELECT rowid FROM drafts WHERE id='fixture'", [], |r| {
            r.get(0)
        })?;
        assert_eq!(profile_info(&db, row, &url, false)?["bytes"], 0);
        assert_eq!(profile_info(&db, row, &url, true)?["code"], "SIGNED_IN");
        assert_eq!(count.load(SeqCst), 0);
        let mut v = json!({"row":row,"expected":1,"mode":"typescript","path":"/claim"});
        assert!(edit(&mut db, "live_enable", &v).is_err());
        for path in ["//x", "/a/../claim", "/a?q=token"] {
            let mut bad = v.clone();
            bad["path"] = json!(path);
            assert!(prepare(&db, &bad).is_err());
        }
        edit(&mut db, "live_trial", &v)?;
        assert_eq!(status(&db, row)?["code"], "STATE_UNKNOWN");
        assert_eq!(count.load(SeqCst), 0);
        count.store(1, SeqCst); // the human demonstration is now visible
        edit(&mut db, "live_trial", &v)?;
        let report = crate::agent::call(
            &mut db,
            &json!({"name":"trial_report","arguments":{"id":"fixture","request":"test"}}),
        )?;
        assert_eq!(report["result"], "ALREADY_DONE");
        let result = status(&db, row)?;
        assert_eq!(result["passed"], 1, "{result}");
        assert_eq!(count.load(SeqCst), 1);
        v["trial"] = result["trial"].clone();
        edit(&mut db, "live_enable", &v)?;
        let now = runner::now();
        db.execute("UPDATE versions SET cursor=?", [now - 61])?;
        planner::expand(&db, now)?;
        let mut batch = runner::Batch::default();
        assert!(!batch.scheduled(&mut db, now)?.is_empty());
        assert_eq!(count.load(SeqCst), 1);
        // Simulate a fresh business day in this disposable DB and reset fixture state.
        db.execute("UPDATE actions SET key='yesterday'", [])?;
        db.execute(
            "UPDATE drafts SET body=json_set(body,'$.demoDay','2000-01-01')",
            [],
        )?;
        count.store(0, SeqCst);
        db.execute("UPDATE jobs SET due=? WHERE id=(SELECT id FROM jobs WHERE state='pending' ORDER BY due LIMIT 1)",[now])?;
        assert!(!batch.scheduled(&mut db, now)?.is_empty());
        assert_eq!(count.load(SeqCst), 1);
        edit(&mut db, "live_pause", &v)?;
        assert_eq!(status(&db, row)?["paused"], 1);
        assert_eq!(
            db.query_row("SELECT count(*) FROM jobs WHERE state='pending'", [], |r| r
                .get::<_, i64>(0))?,
            0
        );
        assert!(edit(&mut db, "live_trial", &v).is_err());
        let mut changed = v.clone();
        changed["path"] = json!("/other");
        assert!(edit(&mut db, "live_resume", &changed).is_err());
        edit(&mut db, "live_resume", &v)?;
        planner::expand(&db, runner::now())?;
        assert!(status(&db, row)?["next"].as_i64().unwrap() > now);
        assert_eq!(count.load(SeqCst), 1);
        intake::save_script(&mut db, &json!({"row":row,"expected":1,"source":"changed"}))?;
        assert_eq!(status(&db, row)?, Value::Null);
        assert!(edit(&mut db, "live_enable", &v).is_err());
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM versions WHERE ends IS NULL",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            0
        );
        drop(db);
        std::fs::remove_dir_all(root)?;
        Ok(())
    }
}

pub(crate) fn validate_path(url: &Url, path: &str) -> Result<()> {
    let endpoint = url.join(path)?;
    if !path.starts_with('/')
        || path.starts_with("//")
        || path.contains(['\\', '?', '#', '@'])
        || path.len() > 512
        || endpoint.origin() != url.origin()
        || endpoint.path() != path
    {
        return Err("请填写同源 POST 路径，例如 /api/checkin".into());
    }
    Ok(())
}
