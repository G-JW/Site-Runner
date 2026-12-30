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
    #[serde(default)]
    site: Option<Value>,
    #[serde(default, rename = "postPath")]
    post_path: Option<String>,
    #[serde(default, rename = "demoDay")]
    demo_day: Option<String>,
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
        Some("contract") => {
            let mut contract: Value = serde_json::from_str(include_str!("../contract.json"))?;
            contract["siteIntake"] = json!({"name":"site","scope":"offline-only","executable":false,"schema":crate::intake::schema()});
            contract["guidedCheckin"] = json!({"tool":"propose_checkin","instructions":include_str!("../agent-guide.md"),"activation":"desktop-only"});
            Ok(contract)
        }
        Some("trial_report") => {
            let key = args["request"]
                .as_str()
                .filter(|s| identifier(s))
                .ok_or("missing request")?;
            let id = args["id"]
                .as_str()
                .filter(|s| identifier(s))
                .ok_or("missing id")?;
            let raw:String=db.query_row("SELECT json_object('revision',d.revision,'stage',CASE WHEN l.enabled=1 THEN 'active' WHEN l.enabled=2 THEN 'paused' ELSE d.stage END,'result',j.code,'state',j.state,'writes',(SELECT sum(writes) FROM attempts WHERE job=j.id),'target',CASE WHEN json_extract(d.body,'$.name')='site' THEN 'site' ELSE 'loopback' END)
             FROM drafts d LEFT JOIN live_plans l ON l.draft=d.rowid LEFT JOIN jobs j ON (j.id=l.trial OR j.task='trial-'||d.rowid) AND json_extract(j.spec,'$.source')='trial'
             WHERE d.request=? AND d.id=? ORDER BY j.id DESC LIMIT 1",params![key,id],|r|r.get(0)).optional()?.ok_or("draft unavailable")?;
            Ok(serde_json::from_str(&raw)?)
        }
        Some("validate") | Some("save_draft") | Some("propose_checkin") => {
            let guided = request["name"] == "propose_checkin";
            let d: Draft = serde_json::from_value(args.clone()).map_err(|_| "invalid fields")?;
            if !identifier(&d.id)
                || !identifier(&d.request)
                || d.version != "checkin/v2"
                || !matches!(d.name.as_str(), "ready" | "login" | "done" | "site")
                || (d.name == "site") != d.site.is_some()
                || d.expected < 0
                || d.cron.len() > 64
                || (!(d.name == "site" && d.cron.is_empty())
                    && (d.cron.split_whitespace().count() != 5
                        || d.cron.parse::<croner::Cron>().is_err()))
            {
                return Err("invalid contract".into());
            }
            let gaps = d.site.as_ref().map(crate::intake::inspect).transpose()?;
            if guided {
                let site = d.site.as_ref().ok_or("site required")?;
                if site.get("steps").is_some()
                    || d.expected != 0
                    || d.cron.is_empty()
                    || site["entry"] != "readOnly"
                {
                    return Err("new site with read-only entry and cron required".into());
                }
                let missing: Vec<_> = gaps
                    .as_ref()
                    .unwrap()
                    .iter()
                    .copied()
                    .filter(|k| !matches!(*k, "success" | "rejected"))
                    .collect();
                if !missing.is_empty() {
                    return Err(format!("missing evidence: {}", missing.join(", ")).into());
                }
                crate::live::validate_path(
                    &url::Url::parse(site["url"].as_str().ok_or("url required")?)?,
                    d.post_path.as_deref().ok_or("postPath required")?,
                )?;
            } else if args.get("postPath").is_some() || args.get("demoDay").is_some() {
                return Err("use propose_checkin".into());
            }
            if request["name"] == "validate" {
                if let Some(missing) = gaps {
                    return Ok(
                        json!({"valid":true,"target":"site","missing":missing,"enabled":false,"executable":false}),
                    );
                }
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
                if guided {
                    let site = d.site.as_ref().ok_or("site required")?;
                    let date = d.demo_day.as_deref().ok_or("demoDay required")?;
                    let day = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")?;
                    let zone = site["zone"]
                        .as_str()
                        .ok_or("zone required")?
                        .parse::<chrono_tz::Tz>()?;
                    if day.to_string() != date
                        || day != chrono::Utc::now().with_timezone(&zone).date_naive()
                    {
                        return Err("demoDay must match the current site day".into());
                    }
                }
                let revision: i64 = tx.query_row(
                    "SELECT coalesce(max(revision),0) FROM drafts WHERE id=?",
                    [&d.id],
                    |r| r.get(0),
                )?;
                if revision > 0 {
                    let was_site:bool=tx.query_row("SELECT json_extract(body,'$.name')='site' FROM drafts WHERE id=? AND revision=?",params![d.id,revision],|r|r.get(0))?;
                    if was_site != d.site.is_some() {
                        return Err("cannot switch draft kind".into());
                    }
                }
                if revision != d.expected {
                    return Err(format!("revision conflict, current={revision}").into());
                }
                if d.site.is_some() {
                    crate::live::invalidate(&tx, &d.id)?;
                }
                tx.execute(
                    "INSERT INTO drafts(id,revision,request,body) VALUES(?,?,?,?)",
                    params![d.id, revision + 1, d.request, body],
                )?;
                if guided {
                    tx.execute(
                        "INSERT INTO site_scripts(id,bound,version,source) VALUES(?,1,1,?)",
                        params![d.id, GUIDED_SOURCE],
                    )?;
                }
            }
            tx.commit()?;
            if guided {
                return Ok(
                    json!({"id":d.id,"revision":1,"enabled":false,"generated":"clickOnce","next":"desktop_review","demoDay":d.demo_day}),
                );
            }
            let mut reply = json!({"id":d.id,"revision":d.expected+1,"enabled":false});
            if let Some(missing) = gaps {
                reply["missing"] = json!(missing);
                reply["executable"] = json!(false);
            }
            Ok(reply)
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
            let mut schema = json!({"type":"object","properties":{"version":{"const":"checkin/v2"},"id":{"type":"string"},"request":{"type":"string"},"name":{"enum":["done","ready","login","site"]},"expected":{"type":"integer","minimum":0},"cron":{"type":"string"}},"required":["version","id","request","name","expected","cron"],"additionalProperties":false});
            schema["properties"]["site"] = crate::intake::schema();
            let mut proposal = schema.clone();
            proposal["properties"]["name"] = json!({"const":"site"});
            proposal["properties"]["expected"] = json!({"const":0});
            proposal["properties"]["postPath"] =
                json!({"type":"string","description":"Same-origin POST pathname without query"});
            proposal["properties"]["demoDay"] = json!({"type":"string","format":"date"});
            proposal["required"] = json!([
                "id", "request", "name", "version", "expected", "cron", "site", "postPath",
                "demoDay"
            ]);
            json!({"tools":[{"name":"propose_checkin","description":"Guide the user through one check-in using your browser tools. Read contract.guidedCheckin first. Install a disabled clickOnce script and schedule for desktop review.","inputSchema":proposal},{"name":"contract","description":"Read restricted actions","inputSchema":{"type":"object"}},{"name":"trial_report","description":"Read the latest local trial by draft and request ID","inputSchema":{"type":"object","properties":{"id":{"type":"string"},"request":{"type":"string"}},"required":["id","request"],"additionalProperties":false}},{"name":"validate","description":"Validate a simulation or offline site description","inputSchema":schema},{"name":"save_draft","description":"Save a disabled simulation or non-executable site description","inputSchema":schema}]})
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
    if d.site.is_some() || d.name == "site" {
        return Err("站点资料仅供离线审核，尚不可运行".into());
    }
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
    // Compare metadata only. Do not construct a Task for an unapproved URL.
    let pair: Option<(String, Option<String>)> = tx
        .query_row(
            "SELECT d.body, p.body FROM drafts d LEFT JOIN drafts p
         ON p.id=d.id AND p.revision=d.revision-1
         WHERE d.rowid=? AND json_extract(d.body,'$.name')='site'
         AND d.revision=(SELECT max(revision) FROM drafts WHERE id=d.id)",
            [row],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((raw, prior)) = pair {
        let d: Draft = serde_json::from_str(&raw)?;
        let site = d.site.ok_or("missing site")?;
        crate::intake::inspect(&site)?;
        let zone = site["zone"].as_str().unwrap_or("");
        let times = if zone.is_empty() || d.cron.is_empty() {
            vec![]
        } else {
            crate::planner::preview_times(zone, &d.cron, false, now)?
        };
        let mut changed = Vec::new();
        if let Some(body) = prior {
            let previous: Value = serde_json::from_str(&body)?;
            for key in crate::intake::FIELDS {
                if site[key] != previous["site"][key] {
                    changed.push(key);
                }
            }
            if previous["cron"] != d.cron {
                changed.push("cron");
            }
        }
        return Ok(json!({"zone":zone,"times":times,"changed":changed,"executable":false}));
    }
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
    if client != "cli" {
        let now = crate::runner::now();
        if !is_session(client, 12) {
            return Err("未知客户端".into());
        }
        let n = db.execute(
            "UPDATE permissions SET expires=?1 WHERE client=(
            SELECT min(client) FROM permissions WHERE substr(client,1,16)=?2
            AND length(client)=36 AND abs(expires)>?3 HAVING count(*)=1)",
            params![if allow { now + 86400 } else { 0 }, client, now],
        )?;
        if n != 1 {
            return Err("连接已过期，请重新连接".into());
        }
        return Ok(());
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
    serve_session(db, req, mcp, None)
}

fn is_session(client: &str, size: usize) -> bool {
    client
        .strip_prefix("mcp-")
        .is_some_and(|s| s.len() == size && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub fn serve_session(
    db: &mut Connection,
    req: &Value,
    mcp: bool,
    session: Option<&str>,
) -> Option<Value> {
    let ts = crate::runner::now();
    let client = if mcp {
        session.filter(|s| is_session(s, 32)).unwrap_or("unpaired")
    } else {
        "cli"
    };
    if mcp && req.get("id").is_none() {
        if req["method"] == "notifications/site-runner/disconnect" && client != "unpaired" {
            db.execute("DELETE FROM permissions WHERE client=?", [client])
                .ok()?;
        }
        return None;
    }
    let label = client.get(..16).unwrap_or(client);
    if mcp && client != "unpaired" && req["method"] == "initialize" {
        // A new stdio process must pair independently, even for identical clientInfo.
        db.execute(
            "DELETE FROM permissions WHERE client!='cli' AND abs(expires)<=?",
            [ts],
        )
        .ok()?;
        db.execute(
            "INSERT OR IGNORE INTO permissions VALUES(?,?)",
            params![client, -(ts + 600)],
        )
        .ok()?;
    }
    let tool = if mcp { &req["params"] } else { req };
    let op = match tool["name"].as_str() {
        Some("contract") => "contract",
        Some("validate") => "validate",
        Some("save_draft") => "save_draft",
        Some("propose_checkin") => "propose_checkin",
        Some("trial_report") => "trial_report",
        _ => "other",
    };
    let allowed = !matches!(op, "save_draft" | "trial_report" | "propose_checkin")
        || client != "unpaired"
            && db
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM permissions WHERE client=? AND expires>?)",
                    params![client, ts],
                    |r| r.get::<_, bool>(0),
                )
                .unwrap_or(false);
    let logged = db
        .execute(
            "INSERT INTO access_log VALUES(?,?,?,?)",
            params![ts, label, op, allowed],
        )
        .is_ok();
    if !allowed || !logged {
        return Some(if mcp {
            json!({"jsonrpc":"2.0","id":req["id"],"result":{"isError":true,"content":[{"type":"text","text":"authorization required"}]}})
        } else {
            json!({"error":"authorization required"})
        });
    }
    let mut reply = dispatch(db, req, mcp)?;
    if mcp && client != "unpaired" && req["method"] == "initialize" {
        reply["result"]["instructions"]=json!(format!("Pair {label} in Site Runner Lab settings within 10 minutes for disabled drafts and trial reports. For new check-ins read contract.guidedCheckin and guide one demonstration before propose_checkin."));
    }
    Some(reply)
}

const GUIDED_SOURCE: &str = r#"export default async function run({ page, config }) {
  await page.locator("css=" + config.button).click();
}"#;
