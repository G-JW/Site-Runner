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
impl Batch {
    pub fn scheduled(&mut self, db: &mut Connection, id: i64) -> Result<()> {
        let login = db.query_row(
            "SELECT repaired AND code='LOGIN_REQUIRED' FROM jobs WHERE id=?",
            [id],
            |r| r.get(0),
        )?;
        self.run(db, id, login, false)
    }

    pub fn run(&mut self, db: &mut Connection, id: i64, login: bool, headed: bool) -> Result<()> {
        let Some(l) = claim(db, id, now())? else {
            return Ok(());
        };
        let _active = Active;
        report(&l, "prepare");
        let session = format!("sim-login:{}", json!([l.task.browser, l.task.profile]));
        let authenticated = login
            || (l.task.adapter == "login"
                && db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM preferences WHERE name=? AND value='true')",
                    [&session],
                    |r| r.get::<_, bool>(0),
                )?);
        let (code, writes) = if l.prior == Some(true) {
            ("CONFIRMED_DONE".to_owned(), 0)
        } else {
            match self.execute(db, &l, authenticated, headed) {
                Ok(result) => result,
                Err(_) => {
                    self.worker = None;
                    ("BROWSER_UNAVAILABLE".into(), -1)
                }
            }
        };
        let ts = now();
        if !finish_with_writes(db, &l, ts, &code, (writes >= 0).then_some(writes))? {
            expire(db, &l, ts)?;
        } else if login
            && l.prior != Some(true)
            && matches!(
                code.as_str(),
                "CHECKED_IN" | "ALREADY_DONE" | "CONFIRMED_DONE"
            )
        {
            db.execute(
                "INSERT OR REPLACE INTO preferences VALUES(?,'true')",
                [session],
            )?;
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
        l: &Lease,
        login: bool,
        headed: bool,
    ) -> Result<(String, i64)> {
        if self.worker.is_none() {
            self.worker = Some(Self::spawn()?);
        }
        let worker = self.worker.as_mut().unwrap();
        let id = format!("{}-{}", l.id, l.generation);
        let input = worker.child.stdin.as_mut().ok_or("worker disconnected")?;
        writeln!(
            input,
            "{}",
            json!({"id":id,"progress":OBSERVER.with(|slot|slot.get().is_some()),"diagnostics":true,"visit":l.task.visit,"browser":l.task.browser,"headed":headed,"name":l.task.adapter,"day":l.business,"readOnly":l.prior.is_some(),"login":login})
        )?;
        let deadline =
            Instant::now() + Duration::from_secs(if l.task.visit.is_some() { 95 } else { 35 });
        let mut granted = false;
        while let Ok(line) = worker
            .rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            let v: Value = serde_json::from_str(&line)?;
            if v["progress"] == id {
                let stage = v["phase"].as_str().ok_or("missing phase")?;
                if !crate::history::known(stage) || v.as_object().map(|o| o.len()) != Some(2) {
                    return Err("invalid phase".into());
                }
                report(l, stage);
                continue;
            }
            if v["intent"] == id {
                if granted || !permit(db, l, now())? {
                    return Err("permission denied".into());
                }
                writeln!(input, "{}", json!({"grant":id}))?;
                granted = true;
                continue;
            }
            if v["id"] != id {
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
                            clicks == 1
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
            return Ok((
                if valid { code } else { "CONTRACT_INVALID" }.to_owned(),
                writes,
            ));
        }
        self.worker = None;
        Ok(("TIMEOUT".into(), -1))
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

fn node_command(file: &str) -> Result<Command> {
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
