use crate::{
    dashboard,
    engine::{self, Result, Task},
    planner, runner,
};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    #[serde(default)]
    pub visit: Option<engine::Visit>,
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub group: String,
    pub adapter: String,
    #[serde(default = "engine::default_browser")]
    pub browser: String,
    pub profile: String,
    pub cron: String,
    pub enabled: bool,
}
impl Site {
    pub fn task(&self) -> Task {
        let mut t = dashboard::task(&self.adapter);
        t.id = self.id.clone();
        t.group = self.group.clone();
        t.profile = self.profile.clone();
        t.visit = self.visit.clone();
        if t.visit.is_some() {
            t.activity = "visit".into()
        }
        t.browser = self.browser.clone();
        t
    }
}
pub fn list(db: &Connection) -> Result<Vec<Site>> {
    let mut stmt = db.prepare(
        "SELECT id,name,folder,adapter,profile,cron,enabled,coalesce((SELECT browser FROM browser_sources WHERE site=catalog.id),'msedge'),(SELECT stay FROM visit_options WHERE site=catalog.id),(SELECT challenges FROM visit_options WHERE site=catalog.id) FROM catalog ORDER BY rowid",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Site {
                id: r.get(0)?,
                name: r.get(1)?,
                group: r.get(2)?,
                adapter: r.get(3)?,
                profile: r.get(4)?,
                cron: r.get(5)?,
                enabled: r.get(6)?,
                browser: r.get(7)?,
                visit: match r.get::<_, Option<u32>>(8)? {
                    Some(stay_ms) => Some(engine::Visit {
                        stay_ms,
                        detect_challenges: r.get(9)?,
                    }),
                    None => None,
                },
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}
fn valid(cron: &str) -> bool {
    cron.len() <= 64 && cron.split_whitespace().count() == 5 && cron.parse::<croner::Cron>().is_ok()
}
pub fn refresh(db: &Connection, s: &Site, ts: i64, daily: &Value) -> Result<()> {
    let (t, enabled) = effective(db, s, daily)?;
    planner::revise(db, &t, ts, enabled)
}
pub fn preview(db: &Connection, value: &Value, now: i64) -> Result<Value> {
    let s: Site = serde_json::from_value(value.clone())?;
    validate_site(&s)?;
    let tx = db.unchecked_transaction()?;
    let (t, enabled) = effective(&tx, &s, &dashboard::daily(&tx)?)?;
    let paused = planner::paused(&tx)?;
    tx.commit()?;
    let times = if enabled {
        planner::upcoming(&t, now)?
    } else {
        Vec::new()
    };
    Ok(serde_json::json!({"times":times,"source":t.source,"zone":t.zone,"paused":paused}))
}
fn effective(db: &Connection, s: &Site, daily: &Value) -> Result<(Task, bool)> {
    let mut t = s.task();
    let (enabled, expression, source) = if daily["enabled"] == true {
        (
            s.enabled,
            format!("{} {} * * *", daily["minute"], daily["hour"]),
            "daily",
        )
    } else if s.cron == "inherit" {
        let cron: String = db.query_row(
            "SELECT coalesce((SELECT cron FROM group_schedule WHERE folder=?),'')",
            [&s.group],
            |r| r.get(0),
        )?;
        (s.enabled && !cron.is_empty(), cron, "folder")
    } else {
        (s.enabled && !s.cron.is_empty(), s.cron.clone(), "custom")
    };
    if enabled {
        t.cron = expression
    }
    t.source = source.into();
    t.catch_up = source == "daily" && daily["catchUp"] != false;
    Ok((t, enabled))
}
fn validate_site(s: &Site) -> Result<()> {
    if s.visit.as_ref().is_some_and(|v| v.stay_ms > 60000)
        || !matches!(s.browser.as_str(), "msedge" | "chrome" | "chromium")
        || s.name.trim().is_empty()
        || s.profile.trim().is_empty()
        || [&s.name, &s.group, &s.profile]
            .iter()
            .any(|v| v.len() > 128 || v.chars().any(char::is_control))
        || !matches!(
            s.adapter.as_str(),
            "done"
                | "ready"
                | "login"
                | "wrong"
                | "challenge"
                | "late"
                | "double"
                | "extra"
                | "conflict"
                | "rate"
                | "flaky"
                | "lost"
                | "offline"
                | "rejected"
                | "empty"
                | "midnight"
                | "redirect"
        )
        || !(s.cron.is_empty() || s.cron == "inherit" || valid(&s.cron))
    {
        return Err("请检查名称、档案、模拟场景和五段 Cron".into());
    }
    Ok(())
}
fn put(db: &Connection, s: &mut Site) -> Result<()> {
    validate_site(s)?;
    if s.id.is_empty() {
        s.id = db.query_row("SELECT hex(randomblob(12))", [], |r| r.get(0))?
    } else if !db.query_row(
        "SELECT EXISTS(SELECT 1 FROM catalog WHERE id=?)",
        [&s.id],
        |r| r.get::<_, bool>(0),
    )? {
        return Err("任务不存在".into());
    }
    db.execute(
        "INSERT INTO catalog VALUES(?,?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET name=excluded.name,folder=excluded.folder,adapter=excluded.adapter,profile=excluded.profile,cron=excluded.cron,enabled=excluded.enabled",
        params![s.id, s.name, s.group, s.adapter, s.profile, s.cron, s.enabled],
    )?;
    db.execute(
        "INSERT OR REPLACE INTO browser_sources VALUES(?,?)",
        params![s.id, s.browser],
    )?;
    if let Some(v) = &s.visit {
        db.execute(
            "INSERT OR REPLACE INTO visit_options VALUES(?,?,?)",
            params![s.id, v.stay_ms, v.detect_challenges],
        )?;
    } else {
        db.execute("DELETE FROM visit_options WHERE site=?", [&s.id])?;
    }
    Ok(())
}
pub fn save(db: &mut Connection, v: &Value) -> Result<String> {
    let mut s: Site = serde_json::from_value(v.clone())?;
    let tx = db.transaction()?;
    let ts = runner::now();
    put(&tx, &mut s)?;
    refresh(&tx, &s, ts, &dashboard::daily(&tx)?)?;
    planner::expand(&tx, ts)?;
    engine::settle(&tx, &dashboard::day(ts), ts)?;
    tx.commit()?;
    Ok(s.id)
}
pub fn edit(db: &mut Connection, op: &str, v: &Value) -> Result<()> {
    if op.starts_with("live_") {
        return crate::live::edit(db, op, v);
    }
    if op == "site_script" {
        return crate::intake::save_script(db, v);
    }
    if op == "site_draft" {
        if v["name"] != "site" {
            return Err("invalid draft type".into());
        }
        crate::agent::call(db, &serde_json::json!({"name":"save_draft","arguments":v}))?;
        return Ok(());
    }
    if op == "retention" {
        let days = if v["enabled"] == false {
            None
        } else if v["enabled"] == true {
            Some(v["days"].as_i64().ok_or("无效天数")?)
        } else {
            return Err("请选择是否启用".into());
        };
        return crate::history::set_retention(db, days, runner::now());
    }
    if op.starts_with("template_") {
        return crate::templates::edit(db, op, v);
    }
    if op == "stop_batch" {
        return crate::manual::cancel(db);
    }
    if op == "batch" {
        return crate::manual::start(db, v);
    }
    if crate::manual::busy(db)? {
        return Err("手动批次进行中，请先停止或等待完成".into());
    }
    if op == "concurrency" {
        let limit = v["limit"]
            .as_u64()
            .filter(|n| (1..=10).contains(n))
            .ok_or("并发数应为 1 至 10")?;
        db.execute(
            "INSERT OR REPLACE INTO preferences VALUES('maxConcurrency',?)",
            [limit.to_string()],
        )?;
        return Ok(());
    }
    if op == "save" {
        save(db, v)?;
        return Ok(());
    }
    if op == "manual" {
        let s = list(db)?
            .into_iter()
            .find(|s| s.id == v["id"])
            .ok_or("找不到任务")?;
        let result = manual(db, &s, false)?;
        let failed = result["status"] != "success";
        crate::notify::manual_report(
            db,
            1,
            usize::from(failed),
            false,
            runner::now(),
            if failed {
                std::slice::from_ref(&s.name)
            } else {
                &[]
            },
        )?;
        return Ok(());
    }
    let tx = db.transaction()?;
    let ts = runner::now();
    match op {
        "move" => {
            let group = v["group"].as_str().ok_or("缺少目标分组")?.trim();
            let ids: Vec<String> = serde_json::from_value(v["ids"].clone())?;
            if ids.is_empty() || ids.len() > 500 {
                return Err("每次可移动 1 至 500 项".into());
            }
            let mut sites = list(&tx)?
                .into_iter()
                .filter(|s| ids.contains(&s.id))
                .collect::<Vec<_>>();
            if sites.len() != ids.len() {
                return Err("任务已变化，请重新选择".into());
            }
            let daily = dashboard::daily(&tx)?;
            for s in &mut sites {
                if s.group != group {
                    s.group = group.to_owned();
                    put(&tx, s)?;
                    refresh(&tx, s, ts, &daily)?;
                }
            }
        }
        "import" => {
            let mut rows: Vec<Site> = serde_json::from_value(v.clone())?;
            if rows.len() > 500 || v.to_string().len() > 10_000_000 {
                return Err("超过导入上限".into());
            }
            for s in &mut rows {
                s.enabled = false;
                s.id.clear();
                put(&tx, s)?
            }
        }
        "remove" => {
            let id = v["id"].as_str().ok_or("缺少任务 ID")?;
            if matches!(id, "done" | "ready" | "login") {
                return Err("内置样例支持停用".into());
            }
            let s = list(&tx)?
                .into_iter()
                .find(|s| s.id == id)
                .ok_or("任务不存在")?;
            planner::revise(&tx, &s.task(), ts, false)?;
            tx.execute("DELETE FROM catalog WHERE id=?", [id])?;
        }
        "group" => {
            let folder = v["group"]
                .as_str()
                .filter(|v| !v.is_empty())
                .ok_or("缺少分组")?;
            let cron = v["cron"].as_str().ok_or("缺少 Cron")?;
            if !cron.is_empty() && !valid(cron) {
                return Err("五段 Cron 无效".into());
            }
            tx.execute(
                "INSERT OR REPLACE INTO group_schedule VALUES(?,?)",
                [folder, cron],
            )?;
            for s in list(&tx)?
                .into_iter()
                .filter(|s| s.group == folder && s.cron == "inherit")
            {
                refresh(&tx, &s, ts, &dashboard::daily(&tx)?)?
            }
        }
        _ => return Err("操作未开放".into()),
    }
    planner::expand(&tx, ts)?;
    engine::settle(&tx, &dashboard::day(ts), ts)?;
    tx.commit()?;
    Ok(())
}
pub fn manual(db: &mut Connection, s: &Site, headed: bool) -> Result<Value> {
    Ok(manual_sites(db, std::slice::from_ref(s), headed)?.remove(0))
}
pub fn manual_sites(db: &mut Connection, sites: &[Site], headed: bool) -> Result<Vec<Value>> {
    let limit = runner::concurrency(db)?;
    let mut results = vec![Value::Null; sites.len()];
    let mut batch = runner::Batch::default();
    while results.iter().any(Value::is_null) {
        let indices = runner::wave(
            sites
                .iter()
                .enumerate()
                .filter(|(i, _)| results[*i].is_null())
                .map(|(i, s)| (i, s.task())),
            limit,
        );
        let tasks: Vec<_> = indices.iter().map(|&i| &sites[i]).collect();
        let jobs = crate::manual::prepare(db, &tasks, runner::now(), false)?;
        batch.run_group(db, &jobs, headed)?;
        for (i, (job, _)) in indices.into_iter().zip(jobs) {
            let (code, state): (String, String) =
                db.query_row("SELECT code,state FROM jobs WHERE id=?", [job], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
            results[i] = serde_json::json!({"siteId":sites[i].id,"code":code,"status":if state=="done"{"success"}else{"failed"}});
        }
    }
    Ok(results)
}

pub fn prepare_trial(db: &Connection, input: &Value, ts: i64) -> Result<i64> {
    let site: Site = serde_json::from_value(input.clone())?;
    validate_site(&site)?;
    if crate::manual::busy(db)? {
        return Err("手动批次进行中".into());
    }
    let mut task = site.task();
    let key: String = db.query_row("SELECT hex(randomblob(16))", [], |r| r.get(0))?;
    task.source = "trial".into();
    task.id = format!("preview-{key}");
    engine::insert(db, &task, &dashboard::day(ts), ts, ts + 60, None, &key)
}
pub fn try_draft(db: &mut Connection, input: &Value) -> Result<Value> {
    let id = prepare_trial(db, input, runner::now())?;
    runner::run(db, id, false)?;
    let raw:String=db.query_row("SELECT json_object('code',j.code,'writes',a.writes,'stage',d.stage,'evidence',d.evidence,'job',j.id)
 FROM jobs j LEFT JOIN attempts a ON j.id=a.job AND j.generation=a.generation
 LEFT JOIN attempt_details d ON d.job=a.job AND d.generation=a.generation WHERE j.id=?",[id],|r|r.get(0))?;
    Ok(serde_json::from_str(&raw)?)
}
