use crate::engine::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    version: String,
    id: String,
    expected: i64,
    request: String,
    name: String,
    cron: String,
}
fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}
pub fn call(db: &mut Connection, request: &Value) -> Result<Value> {
    let args = &request["arguments"];
    match request["name"].as_str() {
        Some("contract") => Ok(serde_json::from_str(include_str!("../contract.json"))?),
        Some("trial_report") => {
            let key = args["request"]
                .as_str()
                .filter(|s| identifier(s))
                .ok_or("missing request")?;
            let id = args["id"]
                .as_str()
                .filter(|s| identifier(s))
                .ok_or("missing id")?;
            let raw:String=db.query_row("SELECT json_object('revision',d.revision,'stage',d.stage,'result',j.code,'state',j.state,'writes',(SELECT sum(writes) FROM attempts WHERE job=j.id),'target','loopback')
             FROM drafts d LEFT JOIN jobs j ON j.task='trial-'||d.rowid AND json_extract(j.spec,'$.source')='trial'
             WHERE d.request=? AND d.id=? ORDER BY j.id DESC LIMIT 1",params![key,id],|r|r.get(0)).optional()?.ok_or("draft unavailable")?;
            Ok(serde_json::from_str(&raw)?)
        }
        Some("validate") | Some("save_draft") => {
            let d: Draft = serde_json::from_value(args.clone()).map_err(|_| "invalid fields")?;
            if !identifier(&d.id)
                || !identifier(&d.request)
                || d.version != "checkin/v2"
                || !matches!(d.name.as_str(), "ready" | "login" | "done")
                || d.expected < 0
                || d.cron.len() > 64
                || d.cron.split_whitespace().count() != 5
                || d.cron.parse::<croner::Cron>().is_err()
            {
                return Err("invalid contract".into());
            }
            if request["name"] == "validate" {
                return Ok(json!({"valid":true,"target":"loopback","enabled":false}));
            }
            let tx = db.transaction()?;
            let saved = tx
                .query_row(
                    "SELECT body FROM drafts WHERE request=?",
                    [&d.request],
                    |r| r.get::<_, String>(0),
                )
                .optional()?;
            let body = args.to_string();
            if let Some(saved) = saved {
                if saved != body {
                    return Err("idempotency conflict".into());
                }
            } else {
                let revision: i64 = tx.query_row(
                    "SELECT coalesce(max(revision),0) FROM drafts WHERE id=?",
                    [&d.id],
                    |r| r.get(0),
                )?;
                if revision != d.expected {
                    return Err(format!("revision conflict, current={revision}").into());
                }
                tx.execute(
                    "INSERT INTO drafts(id,revision,request,body) VALUES(?,?,?,?)",
                    params![d.id, revision + 1, d.request, body],
                )?;
            }
            tx.commit()?;
            Ok(json!({"id":d.id,"revision":d.expected+1,"enabled":false}))
        }
        _ => Err("permission denied".into()),
    }
}
pub fn dispatch(db: &mut Connection, req: &Value, mcp: bool) -> Option<Value> {
    if !mcp {
        return Some(call(db, req).unwrap_or_else(|e| json!({"error":e.to_string()})));
    }
    let id = req.get("id")?;
    let result = match req["method"].as_str() {
        Some("initialize") => {
            json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"Site Runner Lab","version":"2.0.0-alpha.0"}})
        }
        Some("ping") => json!({}),
        Some("tools/list") => {
            let schema = json!({"type":"object","properties":{"version":{"const":"checkin/v2"},"id":{"type":"string"},"request":{"type":"string"},"name":{"enum":["done","ready","login"]},"expected":{"type":"integer","minimum":0},"cron":{"type":"string"}},"required":["version","id","request","name","expected","cron"],"additionalProperties":false});
            json!({"tools":[{"name":"contract","description":"Read restricted actions","inputSchema":{"type":"object"}},{"name":"trial_report","description":"Read the latest local trial by draft and request ID","inputSchema":{"type":"object","properties":{"id":{"type":"string"},"request":{"type":"string"}},"required":["id","request"],"additionalProperties":false}},{"name":"validate","description":"Validate local simulation only","inputSchema":schema},{"name":"save_draft","description":"Save a disabled local simulation draft","inputSchema":schema}]})
        }
        Some("tools/call") => match call(db, &req["params"]) {
            Ok(v) => json!({"content":[{"type":"text","text":v.to_string()}]}),
            Err(e) => json!({"isError":true,"content":[{"type":"text","text":e.to_string()}]}),
        },
        _ => {
            return Some(
                json!({"id":id,"jsonrpc":"2.0","error":{"code":-32601,"message":"Method not found"}}),
            )
        }
    };
    Some(json!({"id":id,"jsonrpc":"2.0","result":result}))
}

fn review_task(db: &Connection, row: i64) -> Result<(crate::engine::Task, String, Draft)> {
    use crate::engine;
    let (body,stage):(String,String)=db.query_row("SELECT body,stage FROM drafts d WHERE rowid=? AND (stage='active' OR revision=(SELECT max(revision) FROM drafts WHERE id=d.id))",[row],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let d: Draft = serde_json::from_str(&body)?;
    let mut t = engine::Task::demo(&d.name, &d.name);
    t.id = format!("draft-{}", d.id);
    t.cron = d.cron.clone();
    t.catch_up = false;
    t.source = "approved-mock".into();
    t.zone = iana_time_zone::get_timezone()?;
    t.site_zone = t.zone.clone();

    Ok((t, stage, d))
}
pub fn preview(db: &Connection, row: i64, now: i64) -> Result<Value> {
    let tx = db.unchecked_transaction()?;
    let (mut t, stage, _) = review_task(&tx, row)?;
    if stage == "active" {
        let spec: String = tx.query_row(
            "SELECT spec FROM versions WHERE task=? AND ends IS NULL",
            [&t.id],
            |r| r.get(0),
        )?;
        t = serde_json::from_str(&spec)?;
    }
    let paused = crate::planner::paused(&tx)?;
    tx.commit()?;
    Ok(json!({"zone":t.zone,"paused":paused,"times":crate::planner::upcoming(&t,now)?}))
}
/// This command is only registered with the desktop UI, never the MCP dispatcher.
pub fn review(db: &mut Connection, row: i64, step: &str) -> Result<()> {
    use crate::{engine, planner, runner};
    let (mut t, stage, d) = review_task(db, row)?;
    let now = runner::now();
    if step == "trial" {
        t.source = "trial".into();
        t.id = format!("trial-{row}");
        if !matches!(stage.as_str(), "disabled" | "failed") {
            return Err("草稿版本已失效".into());
        }
        let key: String = db.query_row("SELECT hex(randomblob(16))", [], |r| r.get(0))?;
        let id = engine::insert(
            db,
            &t,
            &crate::dashboard::day(now),
            now,
            now + 60,
            None,
            &key,
        )?;
        runner::run(db, id, false)?;
        let passed: bool = db.query_row("SELECT state='done' FROM jobs WHERE id=?", [id], |r| {
            r.get(0)
        })?;
        db.execute(
            "UPDATE drafts SET stage=? WHERE rowid=?",
            params![if passed { "tested" } else { "failed" }, row],
        )?;
        return Ok(());
    }
    let tx = db.transaction()?;
    let next = match (step, stage.as_str()) {
        ("activate", "tested") => {
            planner::revise(&tx, &t, now, true)?;
            tx.execute(
                "UPDATE drafts SET stage='superseded' WHERE id=? AND stage='active'",
                [&d.id],
            )?;
            "active"
        }
        ("disable", "active") => {
            planner::revise(&tx, &t, now, false)?;
            "disabled"
        }
        _ => return Err("请检查草稿版本或先进行模拟试运行".into()),
    };
    tx.execute(
        "UPDATE drafts SET stage=? WHERE rowid=?",
        params![next, row],
    )?;
    tx.commit()?;
    Ok(())
}

pub fn authorize(db: &Connection, client: &str, allow: bool) -> Result<()> {
    if !matches!(client, "cli" | "mcp") {
        return Err("未知客户端".into());
    }
    db.execute(
        "INSERT OR REPLACE INTO permissions VALUES(?,?)",
        params![
            client,
            if allow {
                crate::runner::now() + 86400
            } else {
                0
            }
        ],
    )?;
    Ok(())
}
pub fn serve(db: &mut Connection, req: &Value, mcp: bool) -> Option<Value> {
    let client = if mcp { "mcp" } else { "cli" };
    let tool = if mcp { &req["params"] } else { req };
    let op = match tool["name"].as_str() {
        Some("contract") => "contract",
        Some("validate") => "validate",
        Some("save_draft") => "save_draft",
        Some("trial_report") => "trial_report",
        _ => "other",
    };
    let ts = crate::runner::now();
    let allowed = !matches!(op, "save_draft" | "trial_report")
        || db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM permissions WHERE client=? AND expires>?)",
                params![client, ts],
                |r| r.get::<_, bool>(0),
            )
            .unwrap_or(false);
    let logged = db
        .execute(
            "INSERT INTO access_log VALUES(?,?,?,?)",
            params![ts, client, op, allowed],
        )
        .is_ok();
    if !allowed || !logged {
        return Some(if mcp {
            json!({"jsonrpc":"2.0","id":req["id"],"result":{"isError":true,"content":[{"type":"text","text":"authorization required"}]}})
        } else {
            json!({"error":"authorization required"})
        });
    }
    dispatch(db, req, mcp)
}
