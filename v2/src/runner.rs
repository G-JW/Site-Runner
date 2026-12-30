use crate::engine::*;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

// The desktop coordinator owns a serial execution loop. Headless invocations
// and separate test threads do not inherit its observer.
type Observer = Box<dyn Fn(Value)>;
thread_local! {
    static OBSERVER:std::cell::OnceCell<Observer> = const {std::cell::OnceCell::new()};
}
pub fn observe_runs(send: impl Fn(Value) + 'static) {
    OBSERVER.with(|slot| {
        let _ = slot.set(Box::new(send));
    });
}
fn report(l: &Lease, phase: &str) {
    OBSERVER.with(|slot| {
        if let Some(send) = slot.get() {
            send(json!({"job":l.id,"generation":l.generation,"task":l.task.id,"phase":phase}));
        }
    });
}
struct Active;
impl Drop for Active {
    fn drop(&mut self) {
        OBSERVER.with(|slot| {
            if let Some(send) = slot.get() {
                send(Value::Null)
            }
        });
    }
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn run(db: &mut Connection, id: i64, login: bool) -> Result<()> {
    run_mode(db, id, login, false)
}
pub fn run_mode(db: &mut Connection, id: i64, login: bool, headed: bool) -> Result<()> {
    Batch::default().run(db, id, login, headed)
}
#[derive(Default)]
pub struct Batch {
    worker: Option<Worker>,
}
struct Worker {
    child: std::process::Child,
    rx: mpsc::Receiver<String>,
}
struct Running {
    lease: Lease,
    login: bool,
    authenticated: bool,
    session: String,
    granted: bool,
    id: String,
}
impl Running {
    fn finish(&self, db: &mut Connection, code: &str, writes: i64) -> Result<()> {
        let l = &self.lease;
        let ts = now();
        if !finish_with_writes(db, l, ts, code, (writes >= 0).then_some(writes))? {
            expire(db, l, ts)?;
        } else if self.login
            && l.task.adapter == "login"
            && l.prior != Some(true)
            && matches!(code, "CHECKED_IN" | "ALREADY_DONE" | "CONFIRMED_DONE")
        {
            db.execute(
                "INSERT OR REPLACE INTO preferences VALUES(?,'true')",
                [&self.session],
            )?;
        }
        Ok(())
    }
}
pub fn concurrency(db: &Connection) -> Result<usize> {
    let n:i64=db.query_row("SELECT coalesce((SELECT cast(value AS INTEGER) FROM preferences WHERE name='maxConcurrency'),3)",[],|r|r.get(0))?;
    Ok(n.clamp(1, 10) as usize)
}

// One browser per group. Never overtake an earlier task on the same profile,
// even if its browser or deadline class belongs to a later group.
pub(crate) fn wave<T>(items: impl IntoIterator<Item = (T, Task)>, limit: usize) -> Vec<T> {
    let mut profiles = std::collections::HashSet::new();
    let mut group = None;
    let mut selected = vec![];
    for (value, t) in items {
        if t.adapter.starts_with("web:") {
            if selected.is_empty() {
                selected.push(value);
            }
            break;
        }
        if !profiles.insert(t.profile) {
            continue;
        }
        let key = (t.browser, t.visit.is_some());
        if group.get_or_insert_with(|| key.clone()) == &key {
            selected.push(value);
            if selected.len() >= limit {
                break;
            }
        }
    }
    selected
}

impl Batch {
    pub fn scheduled(&mut self, db: &mut Connection, cutoff: i64) -> Result<Vec<i64>> {
        let rows=db.prepare("SELECT id,repaired AND code='LOGIN_REQUIRED',spec FROM jobs WHERE state='pending' AND json_extract(spec,'$.source') NOT IN ('trial','manual') AND due<=? ORDER BY due,id LIMIT 500")?
        .query_map([cutoff],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,bool>(1)?,r.get::<_,String>(2)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
        let candidates = rows
            .into_iter()
            .map(|(id, login, raw)| Ok(((id, login), serde_json::from_str::<Task>(&raw)?)))
            .collect::<Result<Vec<_>>>()?;
        let items = wave(candidates, concurrency(db)?);
        self.run_group(db, &items, false)?;
        Ok(items.into_iter().map(|(id, _)| id).collect())
    }

    pub fn run(&mut self, db: &mut Connection, id: i64, login: bool, headed: bool) -> Result<()> {
        self.run_group(db, &[(id, login)], headed)
    }
    pub(crate) fn run_group(
        &mut self,
        db: &mut Connection,
        items: &[(i64, bool)],
        headed: bool,
    ) -> Result<()> {
        if items.len() > 10 {
            return Err("invalid batch size".into());
        }
        let _active = Active;
        let mut pending = Vec::new();
        for &(id, login) in items {
            let Some(l) = claim(db, id, now())? else {
                continue;
            };
            report(&l, "prepare");
            let session = format!("sim-login:{}", json!([l.task.browser, l.task.profile]));
            let authenticated = login
                || (l.task.adapter == "login"
                    && db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM preferences WHERE name=? AND value='true')",
                        [&session],
                        |r| r.get::<_, bool>(0),
                    )?);
            let run = Running {
                id: format!("{}-{}", l.id, l.generation),
                lease: l,
                login,
                authenticated,
                session,
                granted: false,
            };
            if run.lease.prior == Some(true)
                && !(run.lease.task.adapter.starts_with("web:") && run.lease.task.source == "trial")
            {
                run.finish(db, "CONFIRMED_DONE", 0)?;
                report(&run.lease, "finished");
            } else {
                pending.push(run);
            }
        }
        if pending.is_empty() {
            return Ok(());
        }
        let web = pending
            .iter()
            .any(|r| r.lease.task.adapter.starts_with("web:"));
        if web {
            self.worker = None;
        }
        let result = self.execute(db, &mut pending, headed);
        if web {
            self.worker = None;
        }
        if !pending.is_empty() {
            self.worker = None;
            let code = if result.is_err() {
                "BROWSER_UNAVAILABLE"
            } else {
                "TIMEOUT"
            };
            for run in pending {
                run.finish(db, code, -1)?;
            }
        }
        Ok(())
    }

    fn spawn() -> Result<Worker> {
        let mut cmd = node_command("worker.mjs")?;
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let (tx, rx) = mpsc::channel();
        let output = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(output)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Worker { child, rx })
    }
    fn execute(
        &mut self,
        db: &mut Connection,
        pending: &mut Vec<Running>,
        headed: bool,
    ) -> Result<()> {
        if self.worker.is_none() {
            self.worker = Some(Self::spawn()?);
        }
        let worker = self.worker.as_mut().unwrap();
        let input = worker.child.stdin.as_mut().ok_or("worker disconnected")?;
        let progress = OBSERVER.with(|slot| slot.get().is_some());
        let commands: Vec<_> = pending.iter().map(|run| -> Result<Value> {
            let l = &run.lease;
            let mut v=json!({"id":run.id,"progress":progress,"diagnostics":true,"visit":l.task.visit,"browser":l.task.browser,"headed":headed,"name":l.task.adapter,"day":l.business,"readOnly":l.prior.is_some(),"login":run.authenticated});
            if l.task.adapter.starts_with("web:") {
                v["live"] = crate::live::payload(db, &l.task, l.id)?;
                v["diagnostics"] = json!(false);
            }
            Ok(v)
        }).collect::<Result<_>>()?;
        writeln!(input, "{}", json!({"batch":commands}))?;
        let deadline = Instant::now()
            + Duration::from_secs(if pending.iter().all(|r| r.lease.task.visit.is_some()) {
                95
            } else {
                35
            });
        while let Ok(line) = worker
            .rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            let v: Value = serde_json::from_str(&line)?;
            let key = v
                .get("progress")
                .or_else(|| v.get("intent"))
                .or_else(|| v.get("id"))
                .and_then(Value::as_str)
                .ok_or("missing worker id")?;
            let index = pending
                .iter()
                .position(|r| r.id == key)
                .ok_or("stale worker")?;
            let run = &mut pending[index];
            let id = &run.id;
            let l = &run.lease;
            let granted = run.granted;
            if v["progress"] == *id {
                let stage = v["phase"].as_str().ok_or("missing phase")?;
                if !crate::history::known(stage) || v.as_object().map(|o| o.len()) != Some(2) {
                    return Err("invalid phase".into());
                }
                report(l, stage);
                continue;
            }
            if v["intent"] == *id {
                if granted {
                    return Err("duplicate intent".into());
                }
                run.granted = permit(db, l, now())?;
                writeln!(input, "{}", json!({"grant":run.granted.then_some(id)}))?;
                continue;
            }
            if v["id"] != *id {
                return Err("stale worker".into());
            }
            let code = v["code"].as_str().unwrap_or("");
            let writes = v["writes"].as_i64().unwrap_or(-1);
            let clicks = v["clicks"].as_i64().unwrap_or(-1);
            let valid = v["version"]
                == (if l.task.visit.is_some() {
                    "visit"
                } else {
                    "checkin/v2"
                })
                && v["day"] == l.business
                && v["pages"] == 0
                && writes >= 0
                && writes <= clicks
                && clicks <= i64::from(granted)
                && match code {
                    "VISITED" => {
                        l.task.visit.is_some()
                            && !granted
                            && v["phase"] == "open"
                            && v["evidence"] == "page-state"
                            && v["opens"] == 1
                    }
                    "SITE_REJECTED" => {
                        granted
                            && clicks == 1
                            && writes == 1
                            && v["phase"] == "reconcile"
                            && v["evidence"] == "daily-status"
                    }
                    "CHECKED_IN" => {
                        granted
                            && writes == 1
                            && v["phase"] == "verify"
                            && v["evidence"] == "daily-status"
                    }
                    "ALREADY_DONE" => {
                        !granted && v["phase"] == "inspect" && v["evidence"] == "daily-status"
                    }
                    "CONFIRMED_DONE" => {
                        (if granted {
                            clicks == 1 && writes == 1
                        } else {
                            l.prior.is_some()
                        }) && v["phase"] == "reconcile"
                            && v["evidence"] == "daily-status"
                    }
                    _ => true,
                };
            if valid {
                // A diagnostic is optional. The terminal transaction has priority.
                let _ = crate::history::capture(db, l.id, l.generation, &v);
            }
            let code = if valid {
                code
            } else if v["error"] == true {
                "BROWSER_UNAVAILABLE"
            } else {
                "CONTRACT_INVALID"
            };
            run.finish(db, code, writes)?;
            report(l, "finished");
            pending.swap_remove(index);
            if pending.is_empty() {
                break;
            }
        }
        Ok(())
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        for _ in 0..40 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50))
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(crate) fn node_command(file: &str) -> Result<Command> {
    let binary = std::env::current_exe()?;
    let bin = binary.parent().ok_or("无法定位执行器")?;
    let assets = bin.join("../Resources");
    let packaged = if cfg!(target_os = "macos") {
        bin.ends_with("Contents/MacOS")
    } else {
        bin.ends_with("bin") && assets.join("worker.mjs").is_file()
    };
    if cfg!(feature = "custom-protocol") && !packaged {
        return Err("缺少验证版运行组件".into());
    }
    let worker = if packaged {
        assets.join(file)
    } else {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(file)
    };
    let mut cmd = if packaged {
        Command::new(bin.join(format!("node{}", std::env::consts::EXE_SUFFIX)))
    } else {
        Command::new("node")
    };
    cmd.env_remove("NODE_OPTIONS").env_remove("NODE_PATH");
    if let Some(cache) = dirs::cache_dir() {
        cmd.env(
            "PLAYWRIGHT_BROWSERS_PATH",
            cache.join("com.siterunner.lab").join("browsers"),
        );
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }

    cmd.arg(worker);
    Ok(cmd)
}
#[derive(Default)]
struct Capture {
    stdin: Option<std::process::ChildStdin>,
    draft: Option<Value>,
    script: Option<String>,
    running: bool,
    closing: bool,
}
#[derive(Default)]
pub struct Recorder {
    state: std::sync::Mutex<Capture>,
    finished: std::sync::Condvar,
}
impl Recorder {
    pub fn reserve(&self, draft: Value) -> Result<()> {
        let mut s = self.state.lock().unwrap();
        if s.closing || s.running || s.draft.is_some() {
            return Err("已有录制，请先恢复或放弃".into());
        }
        if !draft.is_object() || draft.to_string().len() > 2_000_000 {
            return Err("录制草稿无效".into());
        }
        s.draft = Some(draft);
        s.running = true;
        Ok(())
    }
    pub fn snapshot(&self) -> Value {
        let s = self.state.lock().unwrap();
        match &s.draft {
            Some(draft) => json!({"draft":draft,"running":s.running,"script":s.script}),
            None => Value::Null,
        }
    }
    fn clear(s: &mut Capture) {
        s.draft = None;
        s.script = None;
        if let Some(mut stdin) = s.stdin.take() {
            let _ = stdin.write_all(b"cancel\n");
        }
    }
    pub fn cancel(&self) {
        Self::clear(&mut self.state.lock().unwrap())
    }
    pub fn shutdown(&self) {
        let mut s = self.state.lock().unwrap();
        s.closing = true;
        Self::clear(&mut s);
        let _wait = self
            .finished
            .wait_timeout_while(s, Duration::from_secs(5), |s| s.running)
            .unwrap();
    }
    pub(crate) fn complete(&self, result: Result<String>) {
        let mut s = self.state.lock().unwrap();
        s.running = false;
        s.stdin = None;
        if s.draft.is_some() {
            s.script = result.ok();
        }
        self.finished.notify_all();
    }
    pub fn run(&self) {
        self.complete(self.capture());
    }
    fn capture(&self) -> Result<String> {
        let mut slot = self.state.lock().unwrap();
        if !slot.running || slot.draft.is_none() {
            return Err("录制已取消".into());
        }
        let mut child = node_command("record.mjs")?
            .arg("--ipc")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        slot.stdin = child.stdin.take();
        drop(slot);
        // Read the pipe before waiting. Holding ChildStdin separately lets the UI
        // signal cancellation without waiting on the blocking process handle.
        let output = child.wait_with_output();

        let output = output?;
        if !output.status.success() {
            return Err("录制已取消，或没有可用的页面内操作".into());
        }
        let value: Value = serde_json::from_slice(&output.stdout)?;
        Ok(value["script"].as_str().ok_or("录制无效")?.to_owned())
    }
}

pub fn portable(args: impl Iterator<Item = String>) -> Result<i32> {
    let status = node_command("portable.mjs")?.args(args).status()?;
    Ok(status.code().unwrap_or(1))
}

pub fn open_in_edge(target: &str) -> Result<()> {
    let url = url::Url::parse(target)?;
    if url.scheme() != "https"
        || url.as_str() != target
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("无效的只读地址".into());
    }
    let out = node_command("browsers.mjs")?.arg("edge-path").output()?;
    let path: Option<std::path::PathBuf> = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let edge = path
        .filter(|p| p.is_absolute() && p.is_file())
        .ok_or("未找到 Microsoft Edge")?;
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut c = Command::new("/usr/bin/open");
        c.arg("-a")
            .arg(edge.ancestors().nth(3).ok_or("未找到 Microsoft Edge")?);
        c
    };
    #[cfg(not(target_os = "macos"))]
    let mut command = Command::new(edge);
    let mut child = command
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    #[cfg(target_os = "macos")]
    if !child.wait()?.success() {
        return Err("无法打开 Microsoft Edge".into());
    }
    #[cfg(not(target_os = "macos"))]
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn browser_status() -> Result<Value> {
    let output = node_command("browsers.mjs")?.output()?;
    if !output.status.success() {
        return Err("浏览器检查失败".into());
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}
pub fn install_managed() -> Result<()> {
    if dirs::cache_dir().is_none() {
        return Err("无法确定本机缓存目录".into());
    }
    let status = node_command("browsers.mjs")?.arg("install").status()?;
    if !status.success() || browser_status()?["chromium"] != true {
        return Err("下载未完成，请检查网络或磁盘空间".into());
    }
    Ok(())
}

pub fn legacy_trial() -> Result<i32> {
    let status = node_command("legacy.mjs")?
        .env_remove("ESBUILD_BINARY_PATH")
        .arg("--trusted-stdin")
        .status()?;
    Ok(status.code().unwrap_or(1))
}
