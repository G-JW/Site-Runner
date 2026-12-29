use crate::engine::*;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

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
    pub fn run(&mut self, db: &mut Connection, id: i64, login: bool, headed: bool) -> Result<()> {
        let Some(l) = claim(db, id, now())? else {
            return Ok(());
        };
        let (code, writes) = if l.prior == Some(true) {
            ("CONFIRMED_DONE".to_owned(), 0)
        } else {
            match self.execute(db, &l, login, headed) {
                Ok(result) => result,
                Err(_) => {
                    self.worker = None;
                    ("BROWSER_UNAVAILABLE".into(), -1)
                }
            }
        };
        if !finish(db, &l, now(), &code)? {
            recover(db, now())?
        }
        db.execute(
            "UPDATE attempts SET writes=? WHERE job=? AND generation=?",
            rusqlite::params![(writes >= 0).then_some(writes), id, l.generation],
        )?;
        Ok(())
    }

    fn spawn() -> Result<Worker> {
        let binary = std::env::current_exe()?;
        let bin = binary.parent().ok_or("无法定位执行器")?;
        let assets = bin.join("../Resources");
        let packaged = cfg!(target_os = "macos") && bin.ends_with("Contents/MacOS");
        let worker = if packaged {
            assets.join("worker.mjs")
        } else {
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("worker.mjs")
        };
        let mut cmd = if packaged {
            Command::new(bin.join("node"))
        } else {
            Command::new("node")
        };
        cmd.env_remove("NODE_OPTIONS").env_remove("NODE_PATH");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut child = cmd
            .arg(worker)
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
            json!({"id":id,"headed":headed,"name":l.task.adapter,"day":l.business,"readOnly":l.prior.is_some(),"login":login})
        )?;
        let deadline = Instant::now() + Duration::from_secs(35);
        let mut granted = false;
        while let Ok(line) = worker
            .rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            let v: Value = serde_json::from_str(&line)?;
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
            let valid = v["version"] == "checkin/v2"
                && v["day"] == l.business
                && v["pages"] == 0
                && writes >= 0
                && writes <= i64::from(granted)
                && match code {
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
                        v["phase"] == "reconcile" && v["evidence"] == "daily-status"
                    }
                    _ => true,
                };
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
