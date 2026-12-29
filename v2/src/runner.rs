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
    let Some(l) = claim(db, id, now())? else {
        return Ok(());
    };
    let (code, writes) = if l.prior == Some(true) {
        ("CONFIRMED_DONE".to_owned(), 0)
    } else {
        execute(db, &l, login, headed).unwrap_or_else(|_| ("BROWSER_UNAVAILABLE".to_owned(), 0))
    };
    if !finish(db, &l, now(), &code)? {
        recover(db, now())?
    }
    db.execute(
        "UPDATE attempts SET writes=? WHERE job=? AND generation=?",
        rusqlite::params![writes, id, l.generation],
    )?;
    Ok(())
}

fn execute(db: &mut Connection, l: &Lease, login: bool, headed: bool) -> Result<(String, i64)> {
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
    let mut child=cmd.arg(worker)
 .arg(json!({"headed":headed,"name":l.task.adapter,"day":l.business,"readOnly":l.prior.is_some(),"login":login}).to_string())
 .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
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
    let deadline = Instant::now() + Duration::from_secs(35);
    let result = (|| -> Result<(String, i64)> {
        let mut granted = false;
        while let Ok(line) = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            if line == "intent" {
                if granted || !permit(db, l, now())? {
                    return Ok(("SCRIPT_ERROR".into(), 0));
                }
                child
                    .stdin
                    .take()
                    .ok_or("pipe closed")?
                    .write_all(b"grant\n")?;
                granted = true;
                continue;
            }
            let v: Value = serde_json::from_str(&line)?;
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
        Ok(("TIMEOUT".into(), 0))
    })();
    drop(child.stdin.take());
    for _ in 0..40 {
        if child.try_wait()?.is_some() {
            return result;
        }
        std::thread::sleep(Duration::from_millis(50))
    }
    let _ = child.kill();
    child.wait()?;
    result
}
