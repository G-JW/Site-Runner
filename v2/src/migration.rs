//! Offline rehearsals only. No live file is replaced or profile opened.
use crate::engine::{init, Result};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

fn checksum(file: &Path) -> Result<String> {
    if !file.symlink_metadata()?.is_file() {
        return Err("regular snapshot required".into());
    }
    let mut data = fs::File::open(file)?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let n = data.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn seal(file: &Path) -> Result<()> {
    let digest = checksum(file)?;
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(file.with_added_extension("sha256"))?;
    out.write_all(digest.as_bytes())?;
    out.sync_all()?;
    Ok(())
}

fn verify(file: &Path) -> Result<()> {
    let side = file.with_added_extension("sha256");
    match side.symlink_metadata() {
        Ok(meta) if meta.is_file() && meta.len() == 64 => {
            if fs::read_to_string(&side)? != checksum(file)? {
                return Err("snapshot checksum mismatch".into());
            }
            for suffix in ["-wal", "-journal"] {
                let mut path = file.as_os_str().to_owned();
                path.push(suffix);
                match fs::symlink_metadata(path) {
                    Ok(m) if m.is_file() && m.len() == 0 => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    _ => return Err("snapshot has pending changes".into()),
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("legacy snapshot: no checksum")
        }
        _ => return Err("invalid snapshot checksum file".into()),
    }
    Ok(())
}

fn check(db: &Connection) -> Result<()> {
    if db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))? != "ok"
        || db.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
            r.get::<_, i64>(0)
        })? != 0
    {
        return Err("数据库校验失败".into());
    }
    Ok(())
}
fn copy(db: &Connection, target: &Path) -> Result<Connection> {
    if target.try_exists()? {
        return Err("拒绝覆盖已有文件".into());
    }
    db.execute("VACUUM INTO ?", [target.to_str().ok_or("路径无效")?])?;
    let file = Connection::open(target)?;
    check(&file)?;
    Ok(file)
}
fn read(file: &Path) -> Result<Connection> {
    if !file.symlink_metadata()?.is_file() {
        return Err("只支持普通文件".into());
    }
    Ok(Connection::open_with_flags(
        file,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}
pub fn shadow(source: &Path, dir: &Path) -> Result<Value> {
    let original = read(source)?;
    if original.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? != 6 {
        return Err("仅支持 0.4.4 的 v6 结构".into());
    }
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)?;
    let size = original.query_row(
        "SELECT page_count * page_size FROM pragma_page_count,pragma_page_size",
        [],
        |r| r.get::<_, u64>(0),
    )?;
    if fs2::available_space(dir)? < size.saturating_mul(5) + 16777216 {
        return Err("磁盘空间不足".into());
    }
    let backup = copy(&original, &dir.join("before.sqlite"))?;
    let shadow = copy(&backup, &dir.join("runner.sqlite"))?;
    seal(&dir.join("before.sqlite"))?;
    init(&shadow)?;
    shadow.execute(
        "INSERT INTO preferences VALUES('paused_at',?)",
        [crate::runner::now()],
    )?;
    shadow.execute_batch("CREATE VIEW legacy_plan AS SELECT s.id,
 CASE WHEN s.enabled=0 THEN 'disabled'
 WHEN coalesce((SELECT value FROM settings WHERE key='dailyRunEnabled'),'true')!='false' THEN 'daily'
 WHEN s.schedule_enabled THEN 'site'
 WHEN coalesce(s.schedule_mode,'inherit')!='manual' AND f.schedule_enabled THEN 'group'
 ELSE 'manual' END effective FROM sites s LEFT JOIN site_folders f ON s.folder_id=f.id;
 INSERT INTO preferences VALUES('migration','paused');")?;
    let mut report = json!({"paused":true});
    for table in [
        "sites",
        "run_records",
        "run_logs",
        "browser_profiles",
        "site_folders",
        "settings",
        "notification_channels",
        "notification_receipts",
    ] {
        let sql = format!("SELECT count(*) FROM {table}");
        let count = backup.query_row(&sql, [], |r| r.get::<_, i64>(0))?;
        if shadow.query_row(&sql, [], |r| r.get::<_, i64>(0))? != count {
            return Err("记录数不一致".into());
        }
        report[table] = json!(count);
    }
    report["channelReview"] = stage_channels(&shadow)?;
    check(&shadow)?;
    Ok(report)
}
pub fn rollback(dir: &Path) -> Result<Value> {
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("runner.lock"))?;
    fs2::FileExt::try_lock_exclusive(&lock)?;
    verify(&dir.join("before.sqlite"))?;
    let after = copy(
        &read(&dir.join("runner.sqlite"))?,
        &dir.join("after.sqlite"),
    )?;
    let unresolved =
        after.query_row("SELECT count(*) FROM actions WHERE confirmed=0", [], |r| {
            r.get::<_, i64>(0)
        })?;
    seal(&dir.join("after.sqlite"))?;
    let restored = copy(
        &read(&dir.join("before.sqlite"))?,
        &dir.join("restore.sqlite"),
    )?;
    restored.execute_batch(
        "BEGIN IMMEDIATE;
 UPDATE sites SET enabled=0,schedule_enabled=0;
 UPDATE site_folders SET schedule_enabled=0;
 INSERT OR REPLACE INTO settings VALUES('dailyRunEnabled','false'),('notifyScheduledRuns','false');
 COMMIT;",
    )?;
    check(&restored)?;
    Ok(json!({"paused":true,"unresolved":unresolved,"actionsRetained":true}))
}

// Refer to the preserved source instead of duplicating credentials.
// Every destination stays disabled until the new format has been reviewed.
fn stage_channels(db: &Connection) -> Result<Value> {
    let tx = db.unchecked_transaction()?;
    tx.execute_batch("CREATE TABLE channel_review(source TEXT PRIMARY KEY REFERENCES notification_channels(id),kind TEXT,policy TEXT,was_enabled INTEGER,enabled INTEGER DEFAULT 0,review TEXT)")?;
    let mut ready = 0;
    let mut manual = 0;
    {
        let mut stmt = tx.prepare(
            "SELECT id,provider_type,event_policy,enabled,config_json FROM notification_channels",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let kind = row.get_ref(1)?.as_str()?;
            let review = match legacy_settings(kind, row.get_ref(4)?.as_str()?) {
                Some(_) => {
                    ready += 1;
                    "confirm_format"
                }
                None => {
                    manual += 1;
                    "manual"
                }
            };
            tx.execute("INSERT INTO channel_review(source,kind,policy,was_enabled,review) VALUES(?,?,?,?,?)",rusqlite::params![row.get::<_,String>(0)?,kind,row.get::<_,String>(2)?,row.get::<_,bool>(3)?,review])?;
        }
    }
    tx.commit()?;
    Ok(json!({"confirmFormat":ready,"manual":manual,"enabled":0}))
}
fn legacy_settings(kind: &str, raw: &str) -> Option<crate::channels::Settings> {
    let fields: Value = serde_json::from_str(raw).ok()?;
    let mut c = crate::channels::Settings::default();
    match kind {
        "ntfy" => {
            c.ntfy_url = fields["serverUrl"].as_str()?.to_string();
            if c.ntfy_url.is_empty() {
                return None;
            }
            c.topic = fields["topic"].as_str()?.to_string();
            if let Some(token) = fields.get("token") {
                c.token = token.as_str()?.to_string()
            }
            if fields
                .as_object()?
                .keys()
                .any(|k| !matches!(k.as_str(), "serverUrl" | "topic" | "token"))
            {
                return None;
            }
        }
        "webhook" => {
            c.webhook = fields["url"].as_str()?.to_string();
            if c.webhook.is_empty()
                || fields
                    .as_object()?
                    .keys()
                    .any(|k| !matches!(k.as_str(), "url" | "method" | "headers"))
            {
                return None;
            }
            if let Some(m) = fields.get("method") {
                if !m.as_str()?.eq_ignore_ascii_case("post") {
                    return None;
                }
            }
            if let Some(h) = fields.get("headers") {
                if !h.as_object()?.is_empty() {
                    return None;
                }
            }
        }
        _ => return None,
    }
    crate::channels::validate_settings(&c).ok()?;
    Some(c)
}

fn channel_source(source: &Path) -> Result<Connection> {
    let file = source.join("before.sqlite");
    if !file
        .with_added_extension("sha256")
        .symlink_metadata()?
        .is_file()
    {
        return Err("需要带校验文件的备份".into());
    }
    verify(&file)?;
    let db = read(&file)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
    if db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? != 6 {
        return Err("需要 v6 备份".into());
    }
    Ok(db)
}

// Show only allowlisted descriptions. Old channel names, URLs, tokens and
// user-defined IDs can all contain private text.
pub fn preview_channels(source: &Path) -> Result<Value> {
    let db = channel_source(source)?;
    let mut stmt=db.prepare("SELECT rowid,provider_type,event_policy,enabled,config_json FROM notification_channels ORDER BY rowid")?;
    let mut rows = stmt.query([])?;
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
        let kind = row.get_ref(1)?.as_str()?;
        let policy = row.get_ref(2)?.as_str()?;
        let enabled = row.get::<_, bool>(3)?;
        let known = matches!(policy, "normal" | "alert" | "all");
        let ready = known && enabled && legacy_settings(kind, row.get_ref(4)?.as_str()?).is_some();
        items.push(json!({"number":row.get::<_,i64>(0)?,
            "kind":if matches!(kind,"ntfy"|"webhook"){kind}else{"other"},
            "policy":if known {policy}else{"other"},"enabled":enabled,"ready":ready}));
    }
    Ok(Value::Array(items))
}

/// Only a selected, sealed v6 backup may supply credentials. The review file
/// deliberately has a different name from the live startup configuration.
pub fn stage_selected_channels(source: &Path, dest: &Path, selected: &[String]) -> Result<Value> {
    if !(1..=2).contains(&selected.len()) {
        return Err("请选择一到两个渠道".into());
    }
    let db = channel_source(source)?;
    let mut draft = json!({"scheduled":false,"desktop":false,"webhook_site_names":false});
    for id in selected {
        let (kind,policy,enabled,raw):(String,String,bool,String)=db.query_row(
            "SELECT provider_type,event_policy,enabled,config_json FROM notification_channels WHERE rowid=?",
            [id.parse::<i64>()?],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
        if !matches!(policy.as_str(), "normal" | "alert" | "all") {
            return Err("请手动检查通知策略".into());
        }
        let settings = legacy_settings(&kind, &raw).ok_or("请手动检查通知配置")?;
        match kind.as_str() {
            "ntfy" if draft.get("ntfy_url").is_none() => {
                draft["ntfy_url"] = json!(settings.ntfy_url);
                draft["topic"] = json!(settings.topic);
                draft["token"] = json!(settings.token);
            }
            "webhook" if draft.get("webhook").is_none() => {
                draft["webhook"] = json!(settings.webhook);
                draft["webhook_format"] = json!("legacy");
            }
            _ => return Err("每类渠道只能选择一个".into()),
        }
        if !enabled {
            return Err("旧渠道未启用，请手动复核".into());
        }
        draft[format!("{kind}_manual")] = json!(policy);
    }
    crate::channels::validate_settings(
        &serde_json::from_value(draft.clone()).map_err(|_| "渠道配置无效")?,
    )?;
    let mut dir = fs::DirBuilder::new();
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        dir.mode(0o700);
        options.mode(0o600);
    }
    dir.create(dest)?;
    let mut output = options
        .write(true)
        .create_new(true)
        .open(dest.join("channels.review.json"))?;
    output.write_all(&serde_json::to_vec_pretty(&draft)?)?;
    output.sync_all()?;
    Ok(json!({"staged":selected.len(),"enabled":0}))
}

/// Private SQLite snapshots are intentionally separate from portable rules.
/// Never replace the live DB. Restore only into a newly created directory.
pub fn snapshot_lab(source: &Path, destination: &Path, restore: bool) -> Result<Value> {
    copy_lab(source, destination, restore, None)
}

fn lineage(db: &Connection) -> Result<String> {
    let value: String = db.query_row(
        "SELECT value FROM preferences WHERE name='database_lineage'",
        [],
        |r| r.get(0),
    )?;
    if value.len() != 32 || !value.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("invalid database lineage".into());
    }
    Ok(value)
}

pub fn rollback_lab(before: &Path, after: &Path, destination: &Path) -> Result<Value> {
    for file in [before, after] {
        if !file
            .with_added_extension("sha256")
            .symlink_metadata()?
            .is_file()
        {
            return Err("sealed snapshots required".into());
        }
    }
    verify(after)?;
    let newer = read(after)?;
    check(&newer)?;
    copy_lab(before, destination, true, Some(&newer))
}

fn copy_lab(
    source: &Path,
    destination: &Path,
    restore: bool,
    after: Option<&Connection>,
) -> Result<Value> {
    if restore {
        verify(source)?;
    }
    let original = read(source)?;
    if let Some(after) = after {
        if lineage(&original)? != lineage(after)? {
            return Err("snapshots belong to different databases".into());
        }
    }
    for table in [
        "actions",
        "jobs",
        "attempts",
        "deliveries",
        "catalog",
        "versions",
    ] {
        if !original.table_exists(None, table)? {
            return Err("请选择验证版数据库".into());
        }
    }
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    let size = original.query_row(
        "SELECT page_count * page_size FROM pragma_page_count,pragma_page_size",
        [],
        |r| r.get::<_, u64>(0),
    )?;
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if fs2::available_space(parent)? < size.saturating_mul(2).saturating_add(16777216) {
        return Err("insufficient disk space".into());
    }
    builder.create(destination)?;
    let name = if after.is_some() {
        "rollback.staging"
    } else if restore {
        "runner.sqlite"
    } else {
        "snapshot.sqlite"
    };
    let mut target = copy(&original, &destination.join(name))?;
    if restore {
        init(&target)?;
        crate::engine::recover(&mut target, crate::runner::now())?;
        let tx = target.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO preferences VALUES('paused_at',?)",
            [crate::runner::now()],
        )?;
        tx.execute("DELETE FROM jobs WHERE version IS NOT NULL AND state='pending' AND generation=0 AND due>?",[crate::runner::now()])?;
        tx.execute_batch(
            "DELETE FROM live_plans;
          UPDATE versions SET ends=unixepoch() WHERE ends IS NULL AND json_extract(spec,'$.source')='real';
          DELETE FROM permissions;
          DELETE FROM preferences WHERE name='retention';
          UPDATE jobs SET state='stopped',code='CANCELLED' WHERE state='pending';
          UPDATE deliveries SET state='cancelled' WHERE state IN ('pending','sending');
          UPDATE channels SET enabled=0;",
        )?;
        if let Some(newer) = after {
            // Newer job numbers can be reused by the old database. Only the
            // logical action key crosses the boundary, never a job reference.
            let mut stmt = newer.prepare("SELECT key,stamp,confirmed FROM actions")?;
            let mut incoming = stmt.query([])?;
            let mut merge=tx.prepare("INSERT INTO actions(key,job,generation,stamp,confirmed) VALUES(?,0,0,?,?)
                ON CONFLICT(key) DO UPDATE SET confirmed=max(actions.confirmed,excluded.confirmed),stamp=max(actions.stamp,excluded.stamp)")?;
            while let Some(row) = incoming.next()? {
                let key: String = row.get(0)?;
                let confirmed: i64 = row.get(2)?;
                if key.is_empty() || !matches!(confirmed, 0 | 1) {
                    return Err("invalid action".into());
                }
                merge.execute(rusqlite::params![key, row.get::<_, i64>(1)?, confirmed])?;
            }
        }
        tx.commit()?;
        check(&target)?;
    }
    let (actions, unknown): (i64, i64) = target.query_row(
        "SELECT count(*),count(*) FILTER(WHERE confirmed=0) FROM actions",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    drop(target);
    if after.is_some() {
        let ready = destination.join("runner.sqlite");
        if ready.try_exists()? {
            return Err("destination occupied".into());
        }
        fs::rename(destination.join(name), ready)?;
    }
    if !restore {
        seal(&destination.join(name))?;
    }
    Ok(json!({"restoredPaused":restore,"actions":actions,"unresolved":unknown}))
}

// Only sealed backup-lab directories are eligible. Shadow migrations, restored
// databases and user files never participate in this retention policy.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
struct Archive {
    name: String,
    size: u64,
    modified: u128,
    sealed: u128,
    digest: String,
}

fn plain_directory(path: &Path) -> Result<bool> {
    let info = path.symlink_metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if info.file_attributes() & 0x400 != 0 {
            return Ok(false);
        }
    }
    Ok(info.is_dir())
}

fn archive(path: &Path) -> Result<Option<Archive>> {
    if !plain_directory(path)? {
        return Ok(None);
    }
    let file = path.join("snapshot.sqlite");
    let side = file.with_added_extension("sha256");
    if !file.symlink_metadata().is_ok_and(|m| m.is_file())
        || !side
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() == 64)
        || fs::read_dir(path)?.count() != 2
    {
        return Ok(None);
    }
    let db = file.symlink_metadata()?;
    let meta = side.symlink_metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if (db.file_attributes() | meta.file_attributes()) & 0x400 != 0 {
            return Ok(None);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if db.nlink() != 1 || meta.nlink() != 1 {
            return Ok(None);
        }
    }
    let digest = fs::read_to_string(side)?;
    if digest != checksum(&file)? {
        return Ok(None);
    }
    let source = read(&file)?;
    if !source.table_exists(None, "actions")? || !source.table_exists(None, "catalog")? {
        return Ok(None);
    }
    check(&source)?;
    drop(source);
    if fs::read_dir(path)?.count() != 2 {
        return Ok(None);
    }
    Ok(Some(Archive {
        name: path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("invalid directory")?
            .to_owned(),
        size: db.len(),
        modified: db
            .modified()?
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos(),
        sealed: meta
            .modified()?
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos(),
        digest,
    }))
}

pub fn retain_backups(root: &Path, days: u32, confirm: Option<&str>) -> Result<Value> {
    if !(1..=3650).contains(&days) || !plain_directory(root)? {
        return Err("invalid archive root or retention".into());
    }
    let root = root.canonicalize()?;
    let now = crate::runner::now();
    let at = match confirm {
        Some(t) => t
            .split_once('-')
            .ok_or("invalid preview")?
            .0
            .parse::<i64>()?,
        None => now,
    };
    if !(0..600).contains(&now.saturating_sub(at)) {
        return Err("preview expired".into());
    }
    let mut entries = Vec::new();
    for entry in fs::read_dir(&root)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            if let Some(info) = archive(&entry.path())? {
                entries.push(info)
            }
        }
    }
    entries.sort();
    let latest = entries.iter().map(|a| a.sealed).max().unwrap_or_default();
    let cutoff = (at - i64::from(days) * 86400).max(0) as u128 * 1_000_000_000;
    let digest = Sha256::digest(serde_json::to_vec(&(&root, days, at, &entries))?);
    let hash: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let token = format!("{at}-{hash}");
    let candidates: Vec<_> = entries
        .iter()
        .filter(|a| a.sealed < latest && a.modified.max(a.sealed) < cutoff)
        .collect();
    if let Some(provided) = confirm {
        if provided != token {
            return Err("archive list changed, preview again".into());
        }
        for item in &candidates {
            let dir = root.join(&item.name);
            if archive(&dir)?.as_ref() != Some(*item) {
                return Err("archive changed".into());
            }
            fs::remove_file(dir.join("snapshot.sqlite"))?;
            fs::remove_file(dir.join("snapshot.sqlite.sha256"))?;
            fs::remove_dir(dir)?;
        }
        return Ok(json!({"removed":candidates.len()}));
    }
    Ok(
        json!({"count":candidates.len(),"bytes":candidates.iter().map(|a|a.size).sum::<u64>(),"token":token,"expires":at+600}),
    )
}

// Use the sealed, consistent v6 copy. Never execute source scripts, transfer
// sessions, or convert an old "success" into a confirmed check-in.
pub fn import_sites(db: &mut Connection, file: &Path, zone: &str) -> Result<Value> {
    use rusqlite::params;
    let _: chrono_tz::Tz = zone.parse()?;
    if !file.with_added_extension("sha256").is_file() {
        return Err("缺少旧库快照校验文件".into());
    }
    verify(file)?;
    let src = read(file)?;
    src.execute_batch("PRAGMA trusted_schema=OFF;BEGIN;")?;
    if src.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? != 6 {
        return Err("请选择 0.4.4 数据库".into());
    }
    check(&src)?;
    let daily: String = src.query_row(
        "SELECT coalesce((SELECT value FROM settings WHERE key='dailyRunTime'),'09:00')",
        [],
        |r| r.get(0),
    )?;
    let mut sites=src.prepare("SELECT s.id,s.name,s.url,s.script,s.browser_profile_id,s.schedule_cron,f.name,f.schedule_cron,
      CASE WHEN coalesce((SELECT value FROM settings WHERE key='dailyRunEnabled'),'true')!='false' THEN 'daily'
      WHEN s.schedule_enabled THEN 'site' WHEN coalesce(s.schedule_mode,'inherit')!='manual' AND f.schedule_enabled THEN 'group' ELSE 'manual' END,
      s.enabled FROM sites s LEFT JOIN site_folders f ON s.folder_id=f.id ORDER BY s.id")?;
    let mut rows = sites.query([])?;
    let tx = db.transaction()?;
    let mut imported = 0;
    let mut skipped = 0;
    let mut records = 0;
    let mut scripts = 0;
    let digest = |s: &str| {
        Sha256::digest(s.as_bytes())[..12]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    let mut history = src.prepare(
        "SELECT started_at,finished_at,status,trigger,outcome FROM run_records WHERE site_id=?",
    )?;
    while let Some(r) = rows.next()? {
        let source: String = r.get(0)?;
        let id = format!("legacy-{}", digest(&source));
        let profile = format!("legacy-{}", digest(&r.get::<_, String>(4)?));
        let site =
            json!({"url":r.get::<_,String>(2)?,"profile":profile,"zone":zone,"entry":"unknown"});
        if crate::intake::inspect(&site).is_err()
            || tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM drafts WHERE id=?)",
                [&id],
                |r| r.get::<_, bool>(0),
            )?
        {
            skipped += 1;
            continue;
        }
        let policy: String = r.get(8)?;
        let mut cron: String = match policy.as_str() {
            "daily" => chrono::NaiveTime::parse_from_str(&daily, "%H:%M")
                .map(|t| t.format("%M %H * * *").to_string())
                .unwrap_or_default(),
            "site" => r.get(5)?,
            "group" => r.get(7)?,
            _ => String::new(),
        };
        if cron.split_whitespace().count() != 5 || cron.parse::<croner::Cron>().is_err() {
            cron.clear()
        }
        let key = format!("import-{}", digest(&source));
        let body = json!({"id":id,"expected":0,"name":"site","version":"checkin/v2","request":key,"cron":cron,"site":site});
        tx.execute(
            "INSERT INTO drafts(id,revision,request,body) VALUES(?,1,?,?)",
            params![id, key, body.to_string()],
        )?;
        tx.execute(
            "INSERT INTO imported_sites VALUES(?,?,?,?)",
            params![
                id,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(6)?,
                if r.get::<_, bool>(9)? {
                    policy.as_str()
                } else {
                    "disabled"
                }
            ],
        )?;
        if let Some(code) = r.get::<_, Option<String>>(3)?.filter(|s| !s.is_empty()) {
            scripts += tx.execute(
                "INSERT INTO site_scripts(id,bound,version,source) VALUES(?,1,1,?)",
                params![id, code],
            )?;
        }
        let mut runs = history.query([source])?;
        while let Some(run) = runs.next()? {
            records += tx.execute(
                "INSERT INTO imported_runs VALUES(?,?,?,?,?,?)",
                params![
                    id,
                    run.get::<_, String>(0)?,
                    run.get::<_, String>(1)?,
                    run.get::<_, String>(2)?,
                    run.get::<_, String>(3)?,
                    run.get::<_, Option<String>>(4)?
                ],
            )?;
        }
        imported += 1;
    }
    tx.commit()?;
    Ok(
        json!({"imported":imported,"skipped":skipped,"records":records,"scripts":scripts,"enabled":0}),
    )
}

pub fn import_desktop(db: &mut Connection, root: &Path, key: &str) -> Result<Value> {
    if key.len() != 32 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("无效的预览编号".into());
    }
    let dir = root.join(format!("migration-{key}"));
    if !dir.symlink_metadata()?.is_dir() {
        return Err("无效的迁移目录".into());
    }
    let nonce: String = db.query_row("SELECT hex(randomblob(12))", [], |r| r.get(0))?;
    let backup = dir.join(format!("lab-{nonce}"));
    snapshot_lab(&root.join("runner.sqlite"), &backup, false)?;
    let mut report = import_sites(
        db,
        &dir.join("before.sqlite"),
        &iana_time_zone::get_timezone()?,
    )?;
    report["backup"] = json!(backup);
    Ok(report)
}

#[cfg(test)]
mod import_tests {
    use super::*;
    #[test]
    fn desktop_restore_point_and_repeat_import() -> Result<()> {
        let root = std::env::temp_dir().join(format!("site-import-{}", std::process::id()));
        let key = "abcdef0123456789abcdef0123456789";
        let dir = root.join(format!("migration-{key}"));
        fs::create_dir(&root)?;
        fs::create_dir(&dir)?;
        let path = dir.join("before.sqlite");
        let source = Connection::open(&path)?;
        source.execute_batch("PRAGMA user_version=6;
 CREATE TABLE settings(key,value);
 CREATE TABLE site_folders(id,name,schedule_cron,schedule_enabled);
 CREATE TABLE sites(id,name,url,script,browser_profile_id,schedule_cron,schedule_enabled,schedule_mode,enabled,folder_id);
 CREATE TABLE run_records(site_id,started_at,finished_at,status,trigger,outcome);
 INSERT INTO sites VALUES('a','Test','https://example.invalid/','test','x','',0,'manual',1,NULL),('b','B','https://example.invalid/?token=secret',NULL,'x','',0,'manual',1,NULL);")?;
        drop(source);
        seal(&path)?;
        let mut db = Connection::open(root.join("runner.sqlite"))?;
        init(&db)?;
        let first = import_desktop(&mut db, &root, key)?;
        assert_eq!(first["imported"], 1);
        assert_eq!(first["skipped"], 1);
        let desktop = crate::dashboard::desktop_snapshot(&db)?;
        assert_eq!(desktop["drafts"][0]["legacy"]["label"], "Test");
        assert!(crate::dashboard::snapshot(&db)?["drafts"][0]["legacy"].is_null());
        let backup = Path::new(first["backup"].as_str().unwrap()).join("snapshot.sqlite");
        verify(&backup)?;
        assert_eq!(
            read(&backup)?.query_row("SELECT count(*) FROM drafts", [], |r| r.get::<_, i64>(0))?,
            0
        );
        assert_eq!(import_desktop(&mut db, &root, key)?["imported"], 0);
        assert_eq!(
            db.query_row("SELECT count(*) FROM drafts", [], |r| r.get::<_, i64>(0))?,
            1
        );
        assert!(import_desktop(&mut db, &root, "../other").is_err());
        drop(db);
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
