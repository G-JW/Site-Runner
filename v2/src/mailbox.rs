//! A short-lived, same-user handoff. Only the random request ID is sent to
//! the single-instance plugin, never the body or a client-provided path.
use crate::{agent, engine::Result};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{fs, io::Write, path::Path, process::Command, time::Duration};

fn write(path: &Path, data: &Value) -> Result<()> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    f.write_all(data.to_string().as_bytes())?;
    f.sync_all()?;
    Ok(())
}
fn read(path: &Path) -> Result<Value> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || meta.len() > 32768 {
        return Err("invalid message".into());
    }
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
pub fn process(db: &mut Connection, root: &Path, id: &str) -> Result<()> {
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid request ID".into());
    }
    let file = root.join(format!("in-{id}"));
    let envelope = read(&file)?;
    fs::remove_file(file)?;
    let reply = agent::serve_session(
        db,
        &envelope["request"],
        envelope["mcp"] == true,
        envelope["session"].as_str(),
    )
    .unwrap_or(Value::Null);
    let tmp = root.join(format!("tmp-{id}"));
    write(&tmp, &reply)?;
    fs::rename(tmp, root.join(format!("out-{id}")))?;
    Ok(())
}
pub fn forward(root: &Path, req: &Value, session: Option<&str>) -> Result<Option<Value>> {
    let default = dirs::data_dir()
        .ok_or("no data directory")?
        .join("com.siterunner.lab");
    if default.canonicalize()? != root.canonicalize()? {
        return Err("another instance owns the directory".into());
    }
    let id = Connection::open_in_memory()?
        .query_row("SELECT hex(randomblob(16))", [], |r| r.get::<_, String>(0))?;
    let input = root.join(format!("in-{id}"));
    let output = root.join(format!("out-{id}"));
    write(
        &input,
        &json!({"request":req,"mcp":session.is_some(),"session":session}),
    )?;
    let binary = std::env::current_exe()?
        .with_file_name(format!("site-runner-lab{}", std::env::consts::EXE_SUFFIX));
    let sent = Command::new(binary)
        .arg(format!("--agent-request={id}"))
        .status();
    if matches!(sent,Ok(s) if s.success()) {
        for _ in 0..900 {
            if output.exists() {
                let reply = read(&output);
                fs::remove_file(output)?;
                return Ok(Some(reply?).filter(|v| !v.is_null()));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let _ = fs::remove_file(input);
    Err("core unavailable or timed out".into())
}
