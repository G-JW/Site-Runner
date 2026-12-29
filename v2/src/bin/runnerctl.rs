use serde_json::json;
use site_runner_lab::{agent, engine};
use std::{
    io::{self, BufRead},
    path::PathBuf,
};
fn main() -> engine::Result<()> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_default();
    if !matches!(mode.as_str(), "cli" | "mcp") {
        eprintln!("runnerctl cli|mcp <lab-directory>");
        std::process::exit(2)
    }
    let dir = PathBuf::from(args.next().ok_or("missing lab directory")?);
    for line in io::stdin().lock().lines() {
        let line = line?;
        if line.len() > 16384 {
            std::process::exit(2)
        }
        let Ok(request) = serde_json::from_str(&line) else {
            println!(
                "{}",
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}})
            );
            continue;
        };
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("runner.lock"))?;
        if fs2::FileExt::try_lock_exclusive(&lock).is_err() {
            std::process::exit(3)
        }
        let mut db = rusqlite::Connection::open(dir.join("runner.sqlite"))?;
        engine::init(&db)?;
        if let Some(reply) = agent::dispatch(&mut db, &request, mode == "mcp") {
            println!("{reply}")
        }
    }
    Ok(())
}
