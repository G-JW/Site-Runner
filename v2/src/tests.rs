use crate::engine::*;
use rusqlite::Connection;
fn setup() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    init(&db).unwrap();
    db
}
const DAY: &str = "2026-12-29";
fn add(db: &mut Connection, name: &str, account: &str, due: i64) -> i64 {
    schedule(db, &Task::demo(name, account), DAY, due, due + 300).unwrap()
}
#[test]
fn generation_and_unknown() {
    let mut db = setup();
    let id = add(&mut db, "one", "A", 10);
    assert_eq!(id, add(&mut db, "one", "A", 10));
    assert!(claim(&mut db, id, 9).unwrap().is_none());
    let a = claim(&mut db, id, 10).unwrap().unwrap();
    assert!(claim(&mut db, id, 11).unwrap().is_none());
    recover(&mut db, 80).unwrap();
    let b = claim(&mut db, id, 81).unwrap().unwrap();
    assert!(!permit(&mut db, &a, 82).unwrap());
    assert!(permit(&mut db, &b, 82).unwrap());
    assert!(!permit(&mut db, &b, 83).unwrap());
    recover(&mut db, 84).unwrap();
    assert!(!finish(&mut db, &b, 85, "CHECKED_IN").unwrap());
    assert!(claim(&mut db, id, 86).unwrap().is_none());
    assert_eq!(summary(&db, DAY).unwrap()["unknown"], 1);
}
#[test]
fn groups_recovery() {
    let mut db = setup();
    let a = add(&mut db, "one", "A", 10);
    let b = add(&mut db, "two", "B", 200);
    let l = claim(&mut db, a, 10).unwrap().unwrap();
    finish(&mut db, &l, 11, "LOGIN_REQUIRED").unwrap();
    assert_eq!(count(&db, "deliveries"), 2);
    retry(&mut db, a, 12).unwrap();
    let l = claim(&mut db, a, 13).unwrap().unwrap();
    finish(&mut db, &l, 14, "ALREADY_DONE").unwrap();
    let l = claim(&mut db, b, 200).unwrap().unwrap();
    assert!(permit(&mut db, &l, 201).unwrap());
    finish(&mut db, &l, 202, "CHECKED_IN").unwrap();
    assert_eq!(count(&db, "deliveries"), 3);
    let s = summary(&db, DAY).unwrap();
    assert_eq!(s["done"], 2);
    assert_eq!(s["recovered"], 1);
}
fn count(db: &Connection, table: &str) -> i64 {
    db.query_row(&format!("select count(*) from {table}"), [], |r| r.get(0))
        .unwrap()
}
#[test]
fn version_changes_preserve_started_and_backfill() {
    use crate::planner::*;
    let mut db = setup();
    let mut t = Task::demo("one", "A");
    t.zone = "UTC".into();
    t.cron = "0 9 * * *".into();
    revise(&mut db, &t, 0, true).unwrap();
    expand(&mut db, 36000).unwrap();
    assert_eq!(count(&db, "jobs"), 2);
    t.cron = "0 12 * * *".into();
    revise(&mut db, &t, 36000, true).unwrap();
    expand(&mut db, 36000).unwrap();
    assert_eq!(count(&db, "jobs"), 3);
    expand(&mut db, 36000 + 86400 * 2).unwrap();
    assert_eq!(count(&db, "jobs"), 5);
    revise(&mut db, &t, 36000 + 86400 * 2, false).unwrap();
    expand(&mut db, 36000 + 86400 * 4).unwrap();
    assert_eq!(count(&db, "jobs"), 3);
}
#[test]
fn repeated_hour_has_one_trigger() {
    use crate::planner::*;
    let mut db = setup();
    let mut t = Task::demo("one", "A");
    t.zone = "America/New_York".into();
    t.cron = "30 1 * * *".into();
    let start = chrono::DateTime::parse_from_rfc3339("2026-11-01T00:00:00-04:00")
        .unwrap()
        .timestamp();
    revise(&mut db, &t, start, true).unwrap();
    expand(&mut db, start).unwrap();
    assert_eq!(summary(&db, "2026-11-01").unwrap()["total"], 1);
}
#[test]
fn account_and_snapshot() {
    let mut db = setup();
    let a = add(&mut db, "one", "A", 10);
    let b = add(&mut db, "two", "A", 10);
    let l = claim(&mut db, a, 10).unwrap().unwrap();
    assert!(claim(&mut db, b, 10).unwrap().is_none());
    assert!(permit(&mut db, &l, 11).unwrap());
    finish(&mut db, &l, 12, "TIMEOUT").unwrap();
    let next = claim(&mut db, b, 13).unwrap().unwrap();
    assert_eq!(next.prior, Some(false));
    assert!(!permit(&mut db, &next, 14).unwrap());
    finish(&mut db, &next, 15, "CONFIRMED_DONE").unwrap();
    assert!(retry(&mut db, a, 16).unwrap());
    let verify = claim(&mut db, a, 17).unwrap().unwrap();
    assert_eq!(verify.prior, Some(true));
    finish(&mut db, &verify, 18, "CONFIRMED_DONE").unwrap();
    assert_eq!(summary(&db, DAY).unwrap()["done"], 2);
    assert_eq!(
        db.query_row(
            "SELECT json_extract(snapshot,'$.done') FROM events WHERE kind='daily'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
}
#[test]
fn notifications() {
    use crate::notify::*;
    for (n, mode, expected) in [
        (0, "ok", 0),
        (13, "ok", 1),
        (4, "login", 3),
        (4, "offline", 3),
        (4, "stop", 1),
    ] {
        let mut db = setup();
        let ids: Vec<_> = (0..n)
            .map(|i| {
                add(
                    &mut db,
                    &i.to_string(),
                    if mode == "login" { "shared" } else { &"a" },
                    10,
                )
            })
            .collect();
        for id in ids {
            match mode {
                "offline" => {
                    claim(&mut db, id, 500).unwrap();
                }
                "stop" => {
                    stop(&mut db, id, 20).unwrap();
                }
                _ => {
                    let l = claim(&mut db, id, 20).unwrap().unwrap();
                    finish(
                        &mut db,
                        &l,
                        21,
                        if mode == "login" {
                            "LOGIN_REQUIRED"
                        } else {
                            "ALREADY_DONE"
                        },
                    )
                    .unwrap();
                }
            }
        }
        assert_eq!(count(&db, "deliveries"), expected);
        let mut titles = vec![];
        drain(&mut db, 501, |msg| {
            titles.push(msg.title.clone());
            (200, None)
        })
        .unwrap();
        assert_eq!(titles.len(), expected as usize);
        if n > 0 {
            assert!(titles.last().unwrap().starts_with(if mode == "ok" {
                "【已完成】"
            } else {
                "【有问题】"
            }));
        }
    }
}
#[test]
fn retry_and_disable() {
    use crate::notify::*;
    let mut db = setup();
    let a = add(&mut db, "one", "A", 10);
    let l = claim(&mut db, a, 10).unwrap().unwrap();
    finish(&mut db, &l, 11, "LOGIN_REQUIRED").unwrap();
    let mut first = vec![];
    drain(&mut db, 12, |m| {
        first.push(m.kind.clone());
        match (m.channel.as_str(), m.kind.as_str()) {
            ("desktop", _) => (401, None),
            (_, "alert") => (429, Some(90)),
            _ => (200, None),
        }
    })
    .unwrap();
    assert_eq!(first, ["alert", "alert", "daily"]);
    drain(&mut db, 101, |_| panic!()).unwrap();
    db.execute("UPDATE channels SET revision=2", []).unwrap();
    drain(&mut db, 102, |_| panic!()).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM deliveries WHERE state='failed'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
}
#[test]
fn proxy_utf8() {
    use crate::notify::*;
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let root = format!("http://{}/proxy", listener.local_addr().unwrap());
    let thread = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(&stream);
        let mut header = String::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                break;
            }
            header.push_str(&line)
        }
        let size = header
            .lines()
            .find_map(|l| {
                l.to_lowercase()
                    .strip_prefix("content-length: ")?
                    .parse::<usize>()
                    .ok()
            })
            .unwrap();
        let mut data = vec![0; size];
        reader.read_exact(&mut data).unwrap();
        stream
            .write_all(
                b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 90\r\nContent-Length: 0\r\n\r\n",
            )
            .unwrap();
        assert!(header.starts_with("POST /proxy/ HTTP"));
        assert!(header.to_lowercase().contains("authorization: bearer fake"));
        let body: serde_json::Value = serde_json::from_slice(&data).unwrap();
        assert_eq!(body["topic"], "demo");
        assert_eq!(body["title"], "【已完成】Site Runner · 13/13 · 12 月 29 日");
    });
    let m = message(
        1,
        "m".into(),
        "daily".into(),
        "",
        &serde_json::json!({"day":DAY,"done":13,"total":13}),
        false,
        false,
    )
    .unwrap();
    assert_eq!(
        post(
            &m,
            Endpoint::Ntfy {
                root: &root,
                topic: "demo"
            },
            Some("fake")
        ),
        (429, Some(90))
    );
    thread.join().unwrap()
}
#[test]
fn new_revision_invalidates_approval() {
    use crate::agent;
    let mut db = setup();
    for rev in 0..2 {
        let request = serde_json::json!({"name":"save_draft","arguments":{"id":"demo","name":"ready","request":format!("id{rev}"),"version":"checkin/v2","cron":"0 9 * * *","expected":rev}});
        agent::call(&mut db, &request).unwrap();
        if rev == 0 {
            db.execute("UPDATE drafts SET stage='tested'", []).unwrap();
        }
    }
    assert!(agent::preview(&db, 1, 0).is_err());
    let preview = agent::preview(&db, 2, 0).unwrap();
    assert!(preview["times"][0].as_str().unwrap().ends_with("09:00"));
    assert!(agent::review(&mut db, 1, "activate").is_err());
    assert!(agent::review(&mut db, 2, "activate").is_err());
    assert_eq!(count(&db, "versions"), 0);
}
#[test]
fn three_days_replayed_with_restarts_and_duplicate_wakeups() {
    use crate::{notify, planner};
    let mut db = setup();
    let mut t = Task::demo("ready", "A");
    t.zone = "UTC".into();
    t.site_zone = "UTC".into();
    t.cron = "0 * * * *".into();
    planner::revise(&mut db, &t, -1, true).unwrap();
    let mut writes = 0;
    let mut reports = vec![];
    for hour in 0..72 {
        let ts = hour * 3600;
        for _ in 0..2 {
            planner::expand(&mut db, ts).unwrap();
            let id = db
                .query_row("SELECT id FROM jobs WHERE due=?", [ts], |r| r.get(0))
                .unwrap();
            if let Some(l) = claim(&mut db, id, ts).unwrap() {
                if l.prior == Some(true) {
                    finish(&mut db, &l, ts + 1, "CONFIRMED_DONE").unwrap();
                } else {
                    assert!(permit(&mut db, &l, ts + 1).unwrap());
                    writes += 1;
                    finish(&mut db, &l, ts + 2, "CHECKED_IN").unwrap();
                }
            }
            recover(&mut db, ts + 3).unwrap();
            notify::drain(&mut db, ts + 4, |m| {
                reports.push(m.title.clone());
                (200, None)
            })
            .unwrap();
        }
    }
    assert_eq!(writes, 3);
    assert_eq!(count(&db, "attempts"), 72);
    assert_eq!(reports.len(), 3);
    assert!(reports
        .iter()
        .all(|s| s.contains("【已完成】Site Runner · 24/24")));
}
#[test]
fn transactional_failure_reopens_without_replay() {
    let mut db = setup();
    let id = add(&mut db, "one", "A", 10);
    let l = claim(&mut db, id, 10).unwrap().unwrap();
    db.execute_batch(
        "CREATE TRIGGER fail BEFORE INSERT ON actions BEGIN SELECT RAISE(ABORT,'full'); END;",
    )
    .unwrap();
    assert!(permit(&mut db, &l, 11).is_err());
    assert_eq!(count(&db, "actions"), 0);
    db.execute_batch("DROP TRIGGER fail; CREATE TRIGGER fail BEFORE INSERT ON deliveries BEGIN SELECT RAISE(ABORT,'full'); END;").unwrap();
    assert!(permit(&mut db, &l, 12).unwrap());
    assert!(finish(&mut db, &l, 13, "CHECKED_IN").is_err());
    assert_eq!(count(&db, "events"), 0);
    db.execute_batch("DROP TRIGGER fail").unwrap();
    recover(&mut db, 14).unwrap();
    assert_eq!(summary(&db, DAY).unwrap()["unknown"], 1);
    assert!(retry(&mut db, id, 15).unwrap());
    let verify = claim(&mut db, id, 16).unwrap().unwrap();
    assert_eq!(verify.prior, Some(false));
    assert!(!permit(&mut db, &verify, 17).unwrap());
}
#[test]
fn trial_reuses_action_without_entering_daily_count() {
    let mut db = setup();
    let mut t = Task::demo("ready", "A");
    t.source = "trial".into();
    let trial = schedule(&mut db, &t, DAY, 10, 70).unwrap();
    let l = claim(&mut db, trial, 10).unwrap().unwrap();
    assert!(permit(&mut db, &l, 11).unwrap());
    finish(&mut db, &l, 12, "CHECKED_IN").unwrap();
    assert_eq!(summary(&db, DAY).unwrap()["total"], 0);
    assert_eq!(count(&db, "events"), 0);
    let id = add(&mut db, "daily", "A", 20);
    let l = claim(&mut db, id, 20).unwrap().unwrap();
    assert_eq!(l.prior, Some(true));
    assert!(!permit(&mut db, &l, 21).unwrap());
    finish(&mut db, &l, 22, "CONFIRMED_DONE").unwrap();
    assert_eq!(summary(&db, DAY).unwrap()["total"], 1);
    assert_eq!(count(&db, "events"), 1);
}
#[test]
fn catalog_daily_overrides_manual_and_restores_custom() {
    use crate::{catalog, dashboard};
    let mut db = setup();
    let mut input = serde_json::json!({"name":"签到","group":"工作","adapter":"ready","enabled":true,"cron":"","profile":"A"});
    let id = catalog::save(&mut db, &input).unwrap();
    assert_eq!(count(&db, "versions"), 0);
    dashboard::configure(&mut db, 9, 0, true, true).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM versions WHERE ends IS NULL",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        4
    );
    input["id"] = id.clone().into();
    input["cron"] = "0 12 * * *".into();
    catalog::save(&mut db, &input).unwrap();
    dashboard::configure(&mut db, 9, 0, false, true).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT json_extract(spec,'$.cron') FROM versions WHERE ends IS NULL",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "0 12 * * *"
    );
}
#[test]
fn channel_config_never_backfills_or_leaks() {
    use crate::channels::*;
    let mut db = setup();
    let config = Settings {
        desktop: false,
        ntfy_url: "https://example.invalid/proxy".into(),
        topic: "fixture".into(),
        webhook: String::new(),
        token: "SENSITIVE".into(),
        ..Default::default()
    };
    configure(&mut db, &config).unwrap();
    let id = add(&mut db, "one", "a", 0);
    let l = claim(&mut db, id, 10).unwrap().unwrap();
    finish(&mut db, &l, 11, "LOGIN_REQUIRED").unwrap();
    assert_eq!(count(&db, "deliveries"), 2);
    configure(&mut db, &Settings::default()).unwrap();
    let mut sends = 0;
    crate::notify::drain(&mut db, 12, |_| {
        sends += 1;
        (200, None)
    })
    .unwrap();
    assert_eq!(sends, 0);
    let body = crate::dashboard::snapshot(&db).unwrap().to_string();
    assert!(!body.contains("SENSITIVE") && !body.contains("example.invalid"));
}
#[test]
fn same_profile_login_repair_is_linked_and_grouped() {
    let mut db = setup();
    let now = crate::runner::now();
    let today = crate::dashboard::day(now);
    let mut ids = vec![];
    for i in 0..4 {
        let id = schedule(
            &db,
            &Task::demo(&i.to_string(), "same"),
            &today,
            now,
            now + 300,
        )
        .unwrap();
        ids.push(id);
        let l = claim(&mut db, id, now).unwrap().unwrap();
        finish(&mut db, &l, now, "LOGIN_REQUIRED").unwrap();
    }
    assert_eq!(count(&db, "deliveries"), 3);
    crate::dashboard::repair(&mut db, ids[0]).unwrap();
    assert_eq!(summary(&db, &today).unwrap()["pending"], 4);
}
#[test]
fn deleting_only_future_jobs_settles_day() {
    let mut db = setup();
    let now = crate::runner::now();
    let today = crate::dashboard::day(now);
    let a = schedule(&db, &Task::demo("one", "A"), &today, now, now + 30).unwrap();
    let b = schedule(&db, &Task::demo("two", "B"), &today, now + 10, now + 300).unwrap();
    let l = claim(&mut db, a, now).unwrap().unwrap();
    finish(&mut db, &l, now, "ALREADY_DONE").unwrap();
    assert_eq!(count(&db, "events"), 0);
    stop(&mut db, b, now).unwrap();
    assert_eq!(count(&db, "events"), 1);
    assert_eq!(count(&db, "attempts"), 1);
}
#[test]
fn mailbox_expiry_and_revocation() {
    use crate::{agent, mailbox};
    let mut db = setup();
    let id = "0123456789abcdef0123456789abcdef";
    let dir = std::env::temp_dir().join(format!("runner-mail-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let request = serde_json::json!({"mcp":false,"request":{"name":"save_draft","arguments":{"id":"local","request":"key","expected":0,"name":"ready","version":"checkin/v2","cron":"0 9 * * *"}}});
    assert!(mailbox::process(&mut db, &dir, "../../bad").is_err());
    for expected in [false, true, false] {
        agent::authorize(&db, "cli", expected).unwrap();
        std::fs::write(dir.join(format!("in-{id}")), request.to_string()).unwrap();
        mailbox::process(&mut db, &dir, id).unwrap();
        let path = dir.join(format!("out-{id}"));
        let reply: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(reply["revision"] == 1, expected);
        std::fs::remove_file(path).unwrap();
    }
    assert_eq!(count(&db, "drafts"), 1);
    std::fs::remove_dir(&dir).unwrap();
}
#[test]
fn history_pages_and_cleanup_only_remove_previewed_details() {
    use crate::history::*;
    let db = setup();
    for i in 0..51 {
        let id = schedule(&db, &Task::demo("one", "a"), DAY, i, 200).unwrap();
        db.execute(
            "INSERT INTO attempts VALUES(?,1,1,2,0,'final','ALREADY_DONE')",
            [id],
        )
        .unwrap();
    }
    assert_eq!(
        page(&db, DAY, "one", "success", 0)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        50
    );
    assert_eq!(
        page(&db, DAY, "one", "success", 1)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let plan = preview(&db, 9000000, 90).unwrap();
    assert!(clean(&db, &plan, 9000601).is_err());
    let plan = preview(&db, 9000000, 90).unwrap();
    db.execute("UPDATE attempts SET ended=9000000 WHERE job=1", [])
        .unwrap();
    assert!(clean(&db, &plan, 9000001).is_err());
    let plan = preview(&db, 9000000, 90).unwrap();
    db.execute("UPDATE attempts SET writes=1 WHERE job=2", [])
        .unwrap();
    assert_eq!(clean(&db, &plan, 9000001).unwrap(), 50);
    assert_eq!(
        db.query_row("SELECT total FROM archived_writes WHERE job=2", [], |r| r
            .get::<_, i64>(
            0
        ))
        .unwrap(),
        1
    );
    assert_eq!(count(&db, "jobs"), 51);
}
#[test]
fn malformed_private_config_pauses_only_delivery() {
    let mut db = setup();
    let dir = std::env::temp_dir().join(format!("runner-invalid-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("channels.private.json");
    std::fs::write(&file, "{").unwrap();
    db.execute(
        "INSERT INTO deliveries(event,channel,revision,next_try) VALUES(NULL,'desktop',1,0)",
        [],
    )
    .unwrap();
    assert!(crate::channels::startup(&mut db, &dir).unwrap().1);
    assert_eq!(
        crate::dashboard::delay_with_channels(&db, false).unwrap(),
        900
    );
    assert_eq!(count(&db, "deliveries"), 1);
    let id = add(&mut db, "one", "A", 10);
    assert!(claim(&mut db, id, 10).unwrap().is_some());
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
#[test]
fn calendar_keeps_early_failures_on_busy_days() {
    let mut db = setup();
    let first = add(&mut db, "first", "A", 1);
    db.execute("WITH RECURSIVE n(i) AS (VALUES(2) UNION ALL SELECT i+1 FROM n WHERE i<1002)
 INSERT INTO jobs(task,spec,day,due,cutoff,logical) SELECT task,spec,day,i,cutoff,i||'-extra' FROM jobs,n WHERE id=?",[first]).unwrap();
    let jobs = crate::dashboard::details(&db, DAY).unwrap();
    assert_eq!(jobs.as_array().unwrap().len(), 1002);
    assert_eq!(jobs[1001]["id"], first);
}
#[test]
fn group_move_is_atomic_and_refreshes_inherited_plans() {
    use crate::catalog::{edit, list, save};
    use serde_json::json;
    let mut db = setup();
    let id=save(&mut db,&json!({"name":"move","group":"","adapter":"ready","enabled":true,"cron":"inherit","profile":"A"})).unwrap();
    edit(
        &mut db,
        "group",
        &json!({"group":"work","cron":"10 8 * * *"}),
    )
    .unwrap();
    assert!(edit(
        &mut db,
        "move",
        &json!({"group":"work","ids":[id,"removed"]})
    )
    .is_err());
    assert_eq!(list(&db).unwrap().last().unwrap().group, "");
    edit(&mut db, "move", &json!({"group":"work","ids":[id]})).unwrap();
    assert_eq!(count(&db, "versions"), 1);
}
#[test]
fn notification_tests_and_channel_incidents_are_isolated() {
    use crate::notify::*;
    let mut db = setup();
    assert!(enqueue_test(&db, "absent", 10).is_err());
    enqueue_test(&db, "mobile", 11).unwrap();
    drain(&mut db, 12, |m| {
        assert_eq!(m.kind, "test");
        assert_eq!(m.channel, "mobile");
        (200, None)
    })
    .unwrap();
    assert_eq!(count(&db, "jobs"), 0);
    let a = add(&mut db, "one", "A", 15);
    let l = claim(&mut db, a, 15).unwrap().unwrap();
    finish(&mut db, &l, 16, "LOGIN_REQUIRED").unwrap();
    drain(&mut db, 17, |m| {
        if m.channel == "mobile" {
            (401, None)
        } else {
            (200, None)
        }
    })
    .unwrap();
    let mut seen = 0;
    drain(&mut db, 18, |m| {
        seen += 1;
        assert_eq!(m.kind, "channel");
        assert_eq!(m.channel, "desktop");
        (401, None)
    })
    .unwrap();
    assert_eq!(seen, 1);
    drain(&mut db, 19, |_| panic!()).unwrap();
    assert_eq!(count(&db, "jobs"), 1);
}

// Run this test in a separate copy of the test harness so the supervisor can
// terminate it without running Drop or unwinding SQLite transactions.
#[test]
fn forced_exit_boundaries() {
    use crate::notify;
    use std::{
        fs,
        process::Command,
        thread,
        time::{Duration, Instant},
    };
    const CHILD: &str = "SITE_RUNNER_CRASH_FIXTURE";
    if let Ok(phase) = std::env::var(CHILD) {
        let checkpoint = |name: &str| {
            if phase == name {
                fs::write("ready", name).unwrap();
                thread::sleep(Duration::from_secs(25));
                panic!("supervisor missed checkpoint");
            }
        };
        let mut db = Connection::open("core.sqlite").unwrap();
        init(&db).unwrap();
        let id = add(&mut db, "one", "A", 10);
        let l = claim(&mut db, id, 10).unwrap().unwrap();
        checkpoint("claimed");
        checkpoint("before_intent");
        assert!(permit(&mut db, &l, 11).unwrap());
        checkpoint("intent");
        fs::write("site_receipt", "accepted").unwrap();
        checkpoint("submitted");
        assert!(fs::read_to_string("site_receipt").unwrap() == "accepted");
        checkpoint("verified");
        assert!(finish(&mut db, &l, 12, "CHECKED_IN").unwrap());
        checkpoint("committed");
        let msg = notify::take(&mut db, 13).unwrap().pop().unwrap();
        checkpoint("before_send");
        fs::write("channel_receipt", msg.message.id.to_string()).unwrap();
        checkpoint("after_send");
        notify::record(&db, msg, 14, 200, None).unwrap();
        checkpoint("recorded");
        panic!("unknown phase");
    }
    for (index, phase) in [
        "claimed",
        "before_intent",
        "intent",
        "submitted",
        "verified",
        "committed",
        "before_send",
        "after_send",
        "recorded",
    ]
    .into_iter()
    .enumerate()
    {
        let dir = std::env::temp_dir().join(format!(
            "runner-kill-{}-{phase}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_micros()
        ));
        fs::create_dir(&dir).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::forced_exit_boundaries"])
            .env(CHILD, phase)
            .current_dir(&dir)
            .spawn()
            .unwrap();
        let start = Instant::now();
        while !dir.join("ready").exists() {
            assert!(
                child.try_wait().unwrap().is_none(),
                "child exited at {phase}"
            );
            if start.elapsed().as_secs() > 15 {
                let _ = child.kill();
                let _ = child.wait();
                panic!("timeout at {phase}");
            }
            thread::sleep(Duration::from_millis(10));
        }
        child.kill().unwrap();
        assert!(!child.wait().unwrap().success());
        let mut db = Connection::open(dir.join("core.sqlite")).unwrap();
        init(&db).unwrap();
        recover(&mut db, 15).unwrap();
        recover(&mut db, 16).unwrap();
        assert_eq!(dir.join("site_receipt").exists(), index >= 3);
        assert_eq!(dir.join("channel_receipt").exists(), index >= 7);
        let s = summary(&db, DAY).unwrap();
        if index < 2 {
            assert_eq!(s["pending"], 1);
            assert_eq!(count(&db, "actions"), 0);
        } else if index < 5 {
            assert_eq!(s["unknown"], 1);
            assert!(retry(&mut db, 1, 17).unwrap());
            let l = claim(&mut db, 1, 18).unwrap().unwrap();
            assert_eq!(l.prior, Some(false));
            assert!(!permit(&mut db, &l, 19).unwrap());
        } else {
            assert_eq!(s["done"], 1);
            assert_eq!(count(&db, "deliveries"), 1);
            assert!(claim(&mut db, 1, 17).unwrap().is_none());
            let uncertain: bool = db
                .query_row("SELECT uncertain FROM deliveries", [], |r| r.get(0))
                .unwrap();
            assert_eq!(uncertain, matches!(index, 6 | 7));
            let outgoing = notify::take(&mut db, 18).unwrap();
            assert_eq!(outgoing.len(), usize::from(index != 8));
            if index == 7 {
                assert_eq!(
                    outgoing[0].message.id.to_string(),
                    fs::read_to_string(dir.join("channel_receipt")).unwrap()
                );
            }
        }
        drop(db);
        fs::remove_dir_all(dir).unwrap();
    }
}
#[test]
fn expiring_one_lease_does_not_restart_inflight_delivery_or_another_task() {
    let mut db = setup();
    crate::notify::enqueue_test(&db, "mobile", 10).unwrap();
    let job = crate::notify::take(&mut db, 10).unwrap().pop().unwrap();
    let id = add(&mut db, "ready", "A", 10);
    let other = add(&mut db, "done", "B", 10);
    let lease = claim(&mut db, id, 11).unwrap().unwrap();
    let live = claim(&mut db, other, 21).unwrap().unwrap();
    assert!(permit(&mut db, &lease, 12).unwrap());
    assert!(!finish_with_writes(&mut db, &lease, 72, "CHECKED_IN", Some(1)).unwrap());
    expire(&mut db, &lease, 72).unwrap();
    assert_eq!(summary(&db, DAY).unwrap()["unknown"], 1);
    assert!(finish_with_writes(&mut db, &live, 73, "ALREADY_DONE", Some(0)).unwrap());
    assert!(crate::notify::take(&mut db, 74)
        .unwrap()
        .iter()
        .all(|j| j.message.id != job.message.id));
    crate::notify::record(&db, job, 75, 200, None).unwrap();
    assert_eq!(
        db.query_row("SELECT writes FROM attempts WHERE job=?", [other], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}
#[test]
fn bilingual_template_files_import_as_independent_copies() {
    use crate::templates::{edit, list};
    use serde_json::json;
    let mut db = setup();
    let defaults = list(&db).unwrap();
    assert_eq!(defaults.as_array().unwrap().len(), 6);
    let mut file = json!({"format":"site-runner-templates","version":1,"templates":defaults});
    edit(&mut db, "template_import", &file).unwrap();
    let rows = list(&db).unwrap();
    assert_eq!(rows[6]["name"]["en"], "Open the webpage (2)");
    assert_eq!(rows[6]["name"]["zh-CN"], "只打开网页 (2)");
    assert_ne!(rows[6]["id"], defaults[0]["id"]);
    file["templates"][5]["script"] = json!(42);
    assert!(edit(&mut db, "template_import", &file).is_err());
    assert_eq!(list(&db).unwrap(), rows);
    edit(&mut db, "template_remove", &rows[0]).unwrap();
    assert_eq!(list(&db).unwrap()[5], rows[6]);
    edit(&mut db, "template_restore", &json!({})).unwrap();
    assert_eq!(list(&db).unwrap(), defaults);
}
#[test]
fn pause_preserves_due_work_and_skips_disabled_interval_even_after_edits() {
    use crate::planner::*;
    let mut db = setup();
    let mut t = Task::demo("one", "A");
    t.zone = "UTC".into();
    t.cron = "0 * * * *".into();
    revise(&db, &t, 1, true).unwrap();
    set_paused(&mut db, 3600, true).unwrap();
    assert_eq!(count(&db, "jobs"), 1);
    init(&db).unwrap();
    assert!(paused(&db).unwrap());
    t.cron = "30 * * * *".into();
    revise(&db, &t, 7200, true).unwrap();
    expand(&db, 172800).unwrap();
    assert_eq!(count(&db, "jobs"), 1);
    set_paused(&mut db, 172800, false).unwrap();
    set_paused(&mut db, 172801, false).unwrap();
    let next: i64 = db
        .query_row("SELECT min(due) FROM jobs WHERE due>3600", [], |r| r.get(0))
        .unwrap();
    assert_eq!(next, 172800 + 1800);
}
#[test]
fn daily_catch_up_switch_changes_only_future_deadlines() {
    use crate::{catalog, dashboard, planner};
    let db = setup();
    let s = catalog::list(&db).unwrap().remove(0);
    for (ts, allow, offset) in [(1, true, 86400), (86401, false, 59)] {
        catalog::refresh(
            &db,
            &s,
            ts,
            &serde_json::json!({"enabled":true,"hour":9,"minute":15,"catchUp":allow}),
        )
        .unwrap();
        planner::expand(&db, ts).unwrap();
        let window: i64 = db
            .query_row(
                "SELECT cutoff-due FROM jobs WHERE due>? ORDER BY due LIMIT 1",
                [ts],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(window, offset);
    }
    let mut db = setup();
    dashboard::configure(&mut db, 8, 30, true, false).unwrap();
    assert_eq!(dashboard::daily(&db).unwrap()["catchUp"], false);
}

#[test]
fn later_recovery_keeps_sent_text_and_allows_a_fresh_login_incident() {
    let mut db = setup();
    let a = add(&mut db, "one", "account", 10);
    let b = add(&mut db, "two", "account", 50);
    let c = add(&mut db, "three", "account", 90);
    let l = claim(&mut db, a, 11).unwrap().unwrap();
    finish(&mut db, &l, 12, "LOGIN_REQUIRED").unwrap();
    crate::notify::drain(&mut db, 13, |_| (200, None)).unwrap();
    let before = crate::dashboard::snapshot(&db).unwrap()["notices"].clone();
    let l = claim(&mut db, b, 51).unwrap().unwrap();
    finish(&mut db, &l, 52, "ALREADY_DONE").unwrap();
    assert_eq!(before, crate::dashboard::snapshot(&db).unwrap()["notices"]);
    let l = claim(&mut db, c, 91).unwrap().unwrap();
    finish(&mut db, &l, 92, "LOGIN_REQUIRED").unwrap();
    assert_eq!(count(&db, "deliveries"), 5);
}
#[test]
fn manual_batch_stops_after_current_and_never_replays_queued_work() {
    use crate::{catalog, manual};
    use serde_json::json;
    let mut db = setup();
    let selection = json!({"ids":["login","ready","done"]});
    manual::start(&mut db, &selection).unwrap();
    let id = manual::next(&mut db, 10).unwrap().unwrap();
    let l = claim(&mut db, id, 11).unwrap().unwrap();
    assert!(catalog::edit(&mut db, "remove", &json!({"id":"ready"})).is_err());
    finish(&mut db, &l, 12, "LOGIN_REQUIRED").unwrap();
    let id = manual::next(&mut db, 13).unwrap().unwrap();
    let l = claim(&mut db, id, 14).unwrap().unwrap();
    manual::cancel(&db).unwrap();
    finish(&mut db, &l, 15, "ALREADY_DONE").unwrap();
    let summary = manual::progress(&db).unwrap();
    assert_eq!(summary["attempted"], 2);
    assert_eq!(summary["cancelled"], 1);
    assert_eq!(summary["done"], 1);
    assert_eq!(summary["failed"], json!(["login"]));
    assert_eq!(count(&db, "events"), 0);
    assert!(manual::start(&mut db, &json!({"ids":["ready","ready"]})).is_err());
    assert_eq!(manual::progress(&db).unwrap(), summary);
    manual::start(&mut db, &selection).unwrap();
    let id = manual::next(&mut db, 16).unwrap().unwrap();
    let l = claim(&mut db, id, 16).unwrap().unwrap();
    finish(&mut db, &l, 16, "LOGIN_REQUIRED").unwrap();
    recover(&mut db, 17).unwrap();
    assert!(!manual::busy(&db).unwrap());
}
#[test]
fn browser_source_is_explicit_and_pinned_to_version() {
    use crate::catalog;
    let mut db = setup();
    let mut input = serde_json::json!({"name":"A","group":"","adapter":"ready","enabled":true,"cron":"0 9 * * *","profile":"A"});
    let id = catalog::save(&mut db, &input).unwrap();
    assert_eq!(
        catalog::list(&db).unwrap().last().unwrap().browser,
        "msedge"
    );
    input["id"] = id.clone().into();
    input["browser"] = "chrome".into();
    catalog::save(&mut db, &input).unwrap();
    input["browser"] = "arbitrary-path".into();
    assert!(catalog::save(&mut db, &input).is_err());
    let sources = db
        .prepare("SELECT json_extract(spec,'$.browser') FROM versions WHERE task=? ORDER BY id")
        .unwrap()
        .query_map([id], |r| r.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(sources, ["msedge", "chrome"]);
}
#[test]
fn release_check_rejects_old_installers_and_draft_assets() {
    use crate::update::assess;
    for (tag, draft, allowed) in [
        ("v0.4.4", false, false),
        ("v2.0.0", false, true),
        ("v2.1.0", true, false),
        ("v2.1.0-rc.1", false, false),
        ("v3.0.0", false, false),
    ] {
        let release = serde_json::json!({"tag_name":tag,"draft":draft,"prerelease":false,"html_url":"https://fixture.invalid/"});
        let result = assess(&release).unwrap();
        assert_eq!(result["newer"], allowed);
        assert!(result.get("html_url").is_none());
    }
}
#[test]
fn retention_is_opt_in_delayed_and_excludes_unknown_attempts() {
    use crate::history::*;
    let mut db = setup();
    for (i, code) in ["ALREADY_DONE", "SUBMISSION_UNKNOWN"].iter().enumerate() {
        let id = add(&mut db, code, code, 1 + i as i64);
        db.execute(
            "INSERT INTO attempts VALUES(?,1,1,2,0,'final',?)",
            rusqlite::params![id, code],
        )
        .unwrap();
    }
    assert_eq!(maintain(&db, 999999).unwrap(), 0);
    assert!(set_retention(&db, Some(0), 10).is_err());
    set_retention(&db, Some(1), 10).unwrap();
    assert_eq!(maintain(&db, 86409).unwrap(), 0);
    assert_eq!(maintain(&db, 86410).unwrap(), 1);
    assert_eq!(count(&db, "attempts"), 1);
    assert_eq!(retention(&db).unwrap()["removed"], 1);
    set_retention(&db, None, 86411).unwrap();
    assert!(retention(&db).unwrap().is_null());
}
#[test]
fn draft_preview_has_no_effect_on_saved_task_or_schedule() {
    use crate::catalog;
    let mut db = setup();
    let before = serde_json::to_value(catalog::list(&db).unwrap()).unwrap();
    let mut draft = before[0].clone();
    draft["enabled"] = true.into();
    draft["name"] = "edited".into();
    draft["adapter"] = "ready".into();
    let id = catalog::prepare_trial(&db, &draft, 10).unwrap();
    let l = claim(&mut db, id, 10).unwrap().unwrap();
    assert_eq!(l.task.source, "trial");
    assert!(permit(&mut db, &l, 11).unwrap());
    finish(&mut db, &l, 12, "CHECKED_IN").unwrap();
    assert_eq!(count(&db, "events"), 0);
    assert_eq!(count(&db, "versions"), 0);
    assert_eq!(
        serde_json::to_value(catalog::list(&db).unwrap()).unwrap(),
        before
    );
    let second = catalog::prepare_trial(&db, &draft, 20).unwrap();
    let repeat = claim(&mut db, second, 20).unwrap().unwrap();
    assert_eq!(repeat.prior, Some(true));
    assert!(!permit(&mut db, &repeat, 21).unwrap());
}
#[test]
fn visit_cannot_claim_a_checkin() {
    let mut db = setup();
    let mut input = serde_json::json!({"id":"","name":"visit","adapter":"ready","group":"","profile":"A","cron":"","enabled":false,"visit":{"stayMs":0,"detectChallenges":true}});
    let id = crate::catalog::prepare_trial(&db, &input, 10).unwrap();
    let l = claim(&mut db, id, 10).unwrap().unwrap();
    assert!(!permit(&mut db, &l, 11).unwrap());
    assert!(finish(&mut db, &l, 12, "VISITED").unwrap());
    assert_eq!(count(&db, "actions"), 0);
    input["visit"]["stayMs"] = 60001.into();
    assert!(crate::catalog::prepare_trial(&db, &input, 13).is_err());
}

#[test]
fn preview_uses_effective_policy_without_creating_jobs() {
    let db = setup();
    let mut site = serde_json::json!({"name":"preview","profile":"A","group":"g","adapter":"ready","enabled":true,"cron":"* * * * *"});
    let preview = |v: &serde_json::Value| crate::catalog::preview(&db, v, 1798566001).unwrap();
    assert_eq!(preview(&site)["times"].as_array().unwrap().len(), 3);
    site["cron"] = "inherit".into();
    assert_eq!(preview(&site)["times"], serde_json::json!([]));
    db.execute(
        "INSERT INTO group_schedule(folder,cron) VALUES('g','0 9 * * *')",
        [],
    )
    .unwrap();
    assert_eq!(preview(&site)["source"], "folder");
    db.execute(
        "INSERT INTO preferences(name,value) VALUES('daily',?)",
        [r#"{"enabled":true,"hour":8,"minute":5}"#],
    )
    .unwrap();
    let daily = preview(&site);
    assert_eq!(daily["source"], "daily");
    assert!(daily["times"][0].as_str().unwrap().contains("08:05"));
    site["enabled"] = false.into();
    assert_eq!(preview(&site)["times"], serde_json::json!([]));
    assert_eq!(count(&db, "jobs") + count(&db, "versions"), 0);
}
#[test]
fn trace_accepts_only_known_stages_and_cleans_up() {
    use crate::history::*;
    let mut db = setup();
    let id = add(&mut db, "one", "A", 10);
    let lease = claim(&mut db, id, 10).unwrap().unwrap();
    let report = serde_json::json!({"phase":"inspect","evidence":"daily-status","metrics":{"elapsed":52,"postStatus":429,"entryStatus":800,"private":"secret","info":"token"},"trace":[["prepare",0],["open",1],["private-data",2],["inspect",20]]});
    capture(&db, id, lease.generation, &report).unwrap();
    finish(&mut db, &lease, 12, "ALREADY_DONE").unwrap();
    let rows = page(&db, DAY, "one", "success", 0).unwrap();
    assert_eq!(
        rows[0]["trace"],
        serde_json::json!([["prepare", 0], ["open", 1], ["inspect", 20]])
    );
    let p = preview(&db, 9000000, 90).unwrap();
    clean(&db, &p, 9000000).unwrap();
    assert_eq!(
        rows[0]["metrics"],
        serde_json::json!({"elapsed":52,"postStatus":429})
    );
    assert_eq!(count(&db, "attempt_metrics"), 0);
    assert_eq!(count(&db, "attempt_trace"), 0);
}

#[test]
fn desktop_outbox_does_not_overlap_one_channel_or_spin() {
    use crate::{dashboard, notify};
    let mut db = setup();
    for channel in ["mobile", "mobile", "desktop"] {
        notify::enqueue_test(&db, channel, 10).unwrap();
    }
    let work = notify::take_ready(&mut db, 11).unwrap();
    assert_eq!(work.len(), 2);
    assert!(notify::take_ready(&mut db, 12).unwrap().is_empty());
    assert!(dashboard::delay(&db).unwrap() > 0);
    for job in work {
        notify::record(&db, job, 13, 200, None).unwrap();
    }
    assert_eq!(dashboard::delay(&db).unwrap(), 0);
    let second = notify::take_ready(&mut db, 14).unwrap();
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].message.channel, "mobile");
}

#[test]
fn service_log_rotates_three_archives_and_refuses_links() {
    use crate::service_log::{append, Event};
    use std::fs;
    let dir = std::env::temp_dir().join(format!("lab-log-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    for i in 0..6 {
        append(&dir, i, Event::Wake, 1).unwrap();
    }
    for i in 0..4 {
        let name = if i == 0 {
            "service.log".into()
        } else {
            format!("service.log.{i}")
        };
        let path = dir.join(name);
        let line = fs::read_to_string(&path).unwrap();
        assert_eq!(line, format!("{} wake\n", 5 - i));
        fs::remove_file(path).unwrap();
    }
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    #[cfg(unix)]
    {
        let link = dir.join("service.log");
        std::os::unix::fs::symlink(dir.join("elsewhere"), &link).unwrap();
        assert!(append(&dir, 7, Event::Wake, 1024).is_err());
        assert!(!dir.join("elsewhere").exists());
        fs::remove_file(link).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}

#[test]
fn recording_survives_view_loss_until_discard_or_quit() {
    let recorder = crate::runner::Recorder::default();
    let draft = serde_json::json!({"script":"original"});
    recorder.reserve(draft.clone()).unwrap();
    assert!(recorder.reserve(draft.clone()).is_err());
    assert_eq!(recorder.snapshot()["running"], true);
    recorder.complete(Ok("replacement".into()));
    let state = recorder.snapshot();
    assert_eq!(state["draft"], draft);
    assert_eq!(state["script"], "replacement");
    recorder.cancel();
    assert!(recorder.snapshot().is_null());
    recorder.reserve(draft.clone()).unwrap();
    recorder.cancel();
    recorder.complete(Ok("stale".into()));
    assert!(recorder.snapshot().is_null());
    recorder.shutdown();
    assert!(recorder.reserve(draft).is_err());
}

#[test]
fn daily_distinguishes_visited_stopped_and_unknown_without_double_counting() {
    let mut db = setup();
    let mut t = Task::demo("browse", "A");
    t.visit = Some(Visit {
        stay_ms: 0,
        detect_challenges: true,
    });
    t.activity = "visit".into();
    let visit = schedule(&db, &t, DAY, 10, 100).unwrap();
    let stopped = add(&mut db, "stopped", "B", 10);
    let unknown = add(&mut db, "unknown", "C", 10);
    let l = claim(&mut db, visit, 10).unwrap().unwrap();
    finish(&mut db, &l, 11, "VISITED").unwrap();
    stop(&mut db, stopped, 12).unwrap();
    let l = claim(&mut db, unknown, 13).unwrap().unwrap();
    assert!(permit(&mut db, &l, 14).unwrap());
    finish(&mut db, &l, 15, "TIMEOUT").unwrap();
    let s = summary(&db, DAY).unwrap();
    assert_eq!(s["stopped"], 1);
    assert_eq!(s["visited"], 1);
    let mut body = String::new();
    crate::notify::drain(&mut db, 16, |m| {
        if m.kind == "daily" {
            body = m.body.clone();
        }
        (200, None)
    })
    .unwrap();
    for part in ["访问完成 1 项", "用户停止 1 项", "待核对 1 项", "请先核对"] {
        assert!(body.contains(part), "{body}");
    }
    assert!(!body.contains("新签到"));
}

#[test]
fn login_repair_isolated_by_browser_but_action_key_shared() {
    let mut db = setup();
    let now = crate::runner::now();
    let today = crate::dashboard::day(now);
    let mut ids = vec![];
    let mut keys = vec![];
    for browser in ["msedge", "chrome"] {
        let mut t = Task::demo(browser, "one-profile");
        t.browser = browser.into();
        let id = schedule(&db, &t, &today, now, now + 300).unwrap();
        let l = claim(&mut db, id, now).unwrap().unwrap();
        keys.push(l.key.clone());
        finish(&mut db, &l, now, "LOGIN_REQUIRED").unwrap();
        ids.push(id);
    }
    assert_eq!(keys[0], keys[1]);
    crate::dashboard::repair(&mut db, ids[0]).unwrap();
    assert_eq!(summary(&db, &today).unwrap()["pending"], 1);
    assert_eq!(count(&db, "deliveries"), 5);
}

#[test]
fn optional_manual_policies_do_not_change_daily_rules() {
    use crate::{channels, notify};
    let mut db = setup();
    let mut c:channels::Settings=serde_json::from_value(serde_json::json!({"ntfy_url":"https://example.invalid","topic":"lab","webhook":"https://example.invalid/mock","ntfy_manual":"normal","webhook_manual":"alert"})).unwrap();
    channels::configure(&mut db, &c).unwrap();
    assert!(notify::manual_summary(&db, 0, 0, false, 10)
        .unwrap()
        .is_none());
    let first = notify::manual_summary(&db, 2, 0, false, 11)
        .unwrap()
        .unwrap();
    let second = notify::manual_summary(&db, 2, 1, false, 12)
        .unwrap()
        .unwrap();
    let id = add(&mut db, "one", "A", 10);
    let l = claim(&mut db, id, 13).unwrap().unwrap();
    finish(&mut db, &l, 14, "ALREADY_DONE").unwrap();
    let mut deliveries = vec![];
    notify::drain(&mut db, 15, |m| {
        deliveries.push((m.id, m.channel.clone()));
        (200, None)
    })
    .unwrap();
    assert!(deliveries.contains(&(first, "ntfy".into())));
    assert!(deliveries.contains(&(second, "webhook".into())));
    assert_eq!(deliveries.len(), 4);
    c.ntfy_manual = Some("all".into());
    c.scheduled = Some(false);
    channels::configure(&mut db, &c).unwrap();
    notify::manual_summary(&db, 2, 0, true, 16).unwrap();
    let id = add(&mut db, "two", "B", 16);
    let l = claim(&mut db, id, 16).unwrap().unwrap();
    finish(&mut db, &l, 17, "LOGIN_REQUIRED").unwrap();
    let jobs = notify::take(&mut db, 18).unwrap();
    assert_eq!(jobs.len(), 2);
    assert!(jobs
        .iter()
        .all(|j| j.message.kind == "manual" && j.message.title.contains("有问题")));
}
#[test]
fn expired_mobile_retry_still_creates_one_channel_incident() {
    use crate::notify::*;
    let mut db = setup();
    for _ in 0..2 {
        enqueue_test(&db, "mobile", 10).unwrap();
    }
    drain(&mut db, 11, |_| (503, None)).unwrap();
    assert!(take(&mut db, 86411).unwrap().is_empty());
    let warnings = take(&mut db, 86412).unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].message.kind, "channel");
    assert_eq!(warnings[0].message.channel, "desktop");
}

#[test]
fn site_intake_never_runs_or_leaks_the_target() {
    use crate::agent;
    use serde_json::json;
    let mut db = setup();
    let mut args = json!({"name":"site","site":{"url":"https://example.invalid/visit"},"id":"example","expected":0,"version":"checkin/v2","request":"example1","cron":""});
    let request = |args: &serde_json::Value| json!({"name":"save_draft","arguments":args});
    assert!(agent::serve(&mut db, &request(&args), false).unwrap()["error"].is_string());
    agent::authorize(&db, "cli", true).unwrap();
    let saved = agent::serve(&mut db, &request(&args), false).unwrap();
    assert_eq!(saved["enabled"], false);
    assert!(saved["missing"]
        .as_array()
        .unwrap()
        .contains(&json!("zone")));
    assert!(!saved.to_string().contains("example.invalid"));
    assert_eq!(agent::call(&mut db, &request(&args)).unwrap(), saved);
    assert!(agent::review(&mut db, 1, "trial").is_err());
    assert!(agent::review(&mut db, 1, "activate").is_err());
    let state = agent::call(
        &mut db,
        &json!({"name":"trial_report","arguments":{"id":"example","request":"example1"}}),
    )
    .unwrap();
    let local = crate::dashboard::snapshot(&db).unwrap();
    assert_eq!(
        local["drafts"][0]["site"]["url"],
        "https://example.invalid/visit"
    );
    assert_eq!(state["target"], "site");
    assert_eq!(state["stage"], "disabled");
    assert_eq!(count(&db, "jobs") + count(&db, "versions"), 0);
    args["expected"] = 1.into();
    args["request"] = "example2".into();
    args["cron"] = "0 9 * * *".into();
    for bad in [
        "http://example.invalid",
        "https://user:secret@example.invalid",
        "https://example.invalid/?token=test",
        "https://example.invalid/#fragment",
        "https://example.invalid/a\nb",
    ] {
        args["site"]["url"] = bad.into();
        assert!(agent::call(&mut db, &request(&args)).is_err());
    }
    args["site"] =
        json!({"url":"https://example.invalid/visit","entry":"write","zone":"Asia/Shanghai"});
    let result = agent::call(&mut db, &request(&args)).unwrap();
    assert_eq!(result["revision"], 2);
    assert!(result["missing"]
        .as_array()
        .unwrap()
        .contains(&json!("statusPath")));
    assert!(agent::review(&mut db, 2, "trial").is_err());
    let preview = agent::preview(&db, 2, 0).unwrap();
    assert_eq!(preview["times"][0], "1970-01-01 09:00");
    assert_eq!(preview["times"].as_array().unwrap().len(), 3);
    assert_eq!(preview["changed"], json!(["entry", "zone", "cron"]));
    assert_eq!(preview["executable"], false);
    assert!(!preview.to_string().contains("example.invalid"));
    assert!(agent::preview(&db, 1, 0).is_err());
    assert_eq!(count(&db, "jobs") + count(&db, "versions"), 0);
    args["site"]["token"] = "secret".into();
    assert!(agent::call(&mut db, &json!({"name":"validate","arguments":args})).is_err());
}

#[test]
fn legacy_webhook_preserves_batch_and_event_time() {
    use crate::{channels, notify};
    for include_names in [false, true] {
        let mut db = setup();
        let mut config: channels::Settings = serde_json::from_value(serde_json::json!({
        "webhook":"https://example.invalid/notify","webhook_manual":"all","webhook_format":"legacy"
    }))
    .unwrap();
        config.webhook_site_names = include_names;
        channels::configure(&mut db, &config).unwrap();
        notify::manual_report(&db, 3, 1, false, 12, &["站点甲".to_owned()]).unwrap();
        let sites = if include_names {
            vec!["站点甲"]
        } else {
            vec![]
        };
        let job = notify::take(&mut db, 20).unwrap().pop().unwrap();
        let m = &job.message;
        let body = serde_json::to_value(m).unwrap();
        assert_eq!(body.as_object().unwrap().len(), 6);
        assert!(!body.to_string().contains("站点甲"));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        config.webhook = format!("http://{}/notify", listener.local_addr().unwrap());
        let receive = std::thread::spawn(move || {
            use std::io::{BufRead, BufReader, Read, Write};
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(&stream);
            let mut len = 0;
            for line in reader.by_ref().lines() {
                let line = line.unwrap();
                if line.is_empty() {
                    break;
                }
                if let Some(size) = line.to_lowercase().strip_prefix("content-length: ") {
                    len = size.parse().unwrap();
                }
            }
            let mut bytes = vec![0; len];
            reader.read_exact(&mut bytes).unwrap();
            stream
                .write_all(b"HTTP/1.1 204 No Content\r\n\r\n")
                .unwrap();
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()
        });
        assert_eq!(config.mobile(m).0, 204);
        assert_eq!(
            receive.join().unwrap(),
            serde_json::json!({
                "title":m.title,"body":m.body,"level":"alert","timestamp":"1970-01-01T00:00:12.000Z",
                "batch":{"total":3,"success":2,"failed":1,"failedSites":sites}
            })
        );
    }
}

#[test]
fn mcp_pairing_only_grants_a_single_pending_transport() {
    use crate::agent::*;
    use serde_json::json;
    let mut db = setup();
    let key = "mcp-0123456789ABCDEF0123456789ABCDEF";
    let label = &key[..16];
    let hello = json!({"id":1,"method":"initialize","jsonrpc":"2.0"});
    assert!(authorize(&db, label, true).is_err());
    assert!(authorize(&db, "mcp", true).is_err());
    let init = serve_session(&mut db, &hello, true, Some(key)).unwrap();
    assert!(init.to_string().contains(label));
    let snapshot = crate::dashboard::snapshot(&db).unwrap();
    assert!(snapshot["permissions"][label].as_i64().unwrap() < 0);
    assert!(!snapshot.to_string().contains(key));
    authorize(&db, label, true).unwrap();
    let request = json!({"id":2,"method":"tools/call","jsonrpc":"2.0","params":{"name":"save_draft","arguments":{"id":"test","request":"test","expected":0,"name":"ready","version":"checkin/v2","cron":"0 9 * * *"}}});
    assert_ne!(
        serve_session(&mut db, &request, true, Some(key)).unwrap()["result"]["isError"],
        true
    );
    authorize(&db, label, false).unwrap();
    assert_eq!(
        serve_session(&mut db, &request, true, Some(key)).unwrap()["result"]["isError"],
        true
    );
    db.execute("UPDATE permissions SET expires=-1", []).unwrap();
    assert!(authorize(&db, label, true).is_err());
}

#[test]
fn rejection_without_a_recorded_write_stays_unknown() {
    for (writes, expected) in [
        (None, "SUBMISSION_UNKNOWN"),
        (Some(0), "SUBMISSION_UNKNOWN"),
        (Some(1), "SITE_REJECTED"),
    ] {
        let mut db = setup();
        let id = add(&mut db, "one", "A", 0);
        let lease = claim(&mut db, id, 1).unwrap().unwrap();
        assert!(permit(&mut db, &lease, 2).unwrap());
        finish_with_writes(&mut db, &lease, 3, "SITE_REJECTED", writes).unwrap();
        assert_eq!(
            db.query_row("SELECT code FROM jobs WHERE id=?", [id], |r| r
                .get::<_, String>(0))
                .unwrap(),
            expected
        );
        assert!(retry(&mut db, id, 4).unwrap());
        let next = claim(&mut db, id, 5).unwrap().unwrap();
        assert!(!permit(&mut db, &next, 6).unwrap());
    }
}

#[test]
fn rollback_carries_both_completed_and_in_flight_actions_into_reused_job_numbers() {
    use crate::migration::{rollback_lab, snapshot_lab};
    let root = std::env::temp_dir().join(format!("runner-rollback-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let source = root.join("live.sqlite");
    let mut db = Connection::open(&source).unwrap();
    init(&db).unwrap();
    let before = root.join("before");
    let after = root.join("after");
    let dest = root.join("result");
    snapshot_lab(&source, &before, false).unwrap();
    for account in ["A", "B"] {
        let id = add(&mut db, account, account, 10);
        let lease = claim(&mut db, id, 11).unwrap().unwrap();
        assert!(permit(&mut db, &lease, 12).unwrap());
        if account == "A" {
            finish_with_writes(&mut db, &lease, 13, "CHECKED_IN", Some(1)).unwrap();
        }
    }
    drop(db);
    snapshot_lab(&source, &after, false).unwrap();
    rollback_lab(
        &before.join("snapshot.sqlite"),
        &after.join("snapshot.sqlite"),
        &dest,
    )
    .unwrap();
    let mut db = Connection::open(dest.join("runner.sqlite")).unwrap();
    assert!(crate::planner::paused(&db).unwrap());
    for account in ["A", "B"] {
        let id = add(&mut db, account, account, 20);
        let lease = claim(&mut db, id, 21).unwrap().unwrap();
        assert_eq!(lease.prior, Some(account == "A"));
        assert!(!permit(&mut db, &lease, 22).unwrap());
    }
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn execution_limit_is_persisted_and_rejects_invalid_updates() {
    let mut db = setup();
    for n in [0, 11, -1] {
        assert!(
            crate::catalog::edit(&mut db, "concurrency", &serde_json::json!({"limit":n})).is_err()
        );
    }
    assert_eq!(crate::dashboard::snapshot(&db).unwrap()["concurrency"], 3);
    crate::catalog::edit(&mut db, "concurrency", &serde_json::json!({"limit":2})).unwrap();
    assert_eq!(crate::dashboard::snapshot(&db).unwrap()["concurrency"], 2);
}

#[test]
fn manual_groups_obey_capacity_browser_and_profile_order() {
    use crate::manual;
    let mut db = setup();
    db.execute_batch("UPDATE catalog SET profile='shared' WHERE id IN ('ready','login');")
        .unwrap();
    manual::start(
        &mut db,
        &serde_json::json!({"ids":["ready","login","done"]}),
    )
    .unwrap();
    let jobs = manual::next_group(&mut db, 10, 3).unwrap();
    assert_eq!(jobs.len(), 2);
    let names: Vec<String> = jobs
        .iter()
        .map(|(id, _)| {
            db.query_row("SELECT task FROM jobs WHERE id=?", [id], |r| r.get(0))
                .unwrap()
        })
        .collect();
    assert_eq!(names, ["ready", "done"]);
    manual::cancel(&db).unwrap();
    assert_eq!(manual::progress(&db).unwrap()["cancelled"], 1);
    let a = Task::demo("a", "A");
    let mut b = Task::demo("b", "B");
    b.browser = "chrome".into();
    let c = Task::demo("c", "B");
    let d = Task::demo("d", "D");
    let items = vec![(1, a), (2, b), (3, c), (4, d)];
    assert_eq!(crate::runner::wave(items.clone(), 1), [1]);
    assert_eq!(crate::runner::wave(items, 3), [1, 4]);
}

#[test]
fn calendar_loads_old_months_without_scanning_the_entire_ledger() {
    let db = setup();
    db.execute_batch("WITH RECURSIVE n(x) AS (SELECT 0 UNION ALL SELECT x+1 FROM n WHERE x<99999)
    INSERT INTO jobs(task,spec,day,due,cutoff,logical,state,code)
    SELECT 'test','{\"source\":\"demo\"}',date('2016-01-01','+'||(x/25)||' days'),x,x+100,x,'done','ALREADY_DONE' FROM n;
    CREATE TABLE run_records(started_at TEXT);
    INSERT INTO run_records VALUES('2016-02-15T12:00:00Z'),('2016-03-15T12:00:00Z');").unwrap();
    let page = crate::dashboard::calendar(&db, "2016-02-29").unwrap();
    assert_eq!(page["days"].as_object().unwrap().len(), 29);
    assert_eq!(page["days"]["2016-02-29"]["done"], 25);
    assert_eq!(page["jobs"].as_array().unwrap().len(), 25);
    assert_eq!(page["incomplete"].as_array().unwrap().len(), 1);
    assert!(crate::dashboard::calendar(&db, "2017-02-29").is_err());
    assert!(
        crate::dashboard::desktop_snapshot(&db).unwrap()["days"]
            .as_object()
            .unwrap()
            .len()
            <= 1
    );
}

#[test]
fn site_review_only_opens_current_read_only_target() {
    use crate::{agent, intake};
    use serde_json::json;
    let mut db = setup();
    for (i, (entry, path, expected)) in [
        ("unknown", "", None),
        ("write", "", None),
        ("write", "/status", Some("https://example.invalid/status")),
        ("readOnly", "", Some("https://example.invalid/start")),
    ]
    .into_iter()
    .enumerate()
    {
        let request = json!({"name":"save_draft","arguments":{"version":"checkin/v2","name":"site","id":"review","request":format!("r{i}"),"expected":i,"cron":"","site":{"url":"https://example.invalid/start","entry":entry,"statusPath":path}}});
        agent::call(&mut db, &request).unwrap();
        let row = i as i64 + 1;
        assert_eq!(intake::review_url(&db, row).ok().as_deref(), expected);
        assert!(intake::review_url(&db, row - 1).is_err());
        assert!(agent::call(
            &mut db,
            &json!({"name":"open_review","arguments":{"row":row}})
        )
        .is_err());
    }
    assert_eq!(count(&db, "jobs") + count(&db, "actions"), 0);
}

#[test]
fn local_site_script_is_private_and_bound_to_draft_revision() {
    use crate::{agent, catalog, intake};
    use serde_json::json;
    let mut db = setup();
    let draft = |rev: i64| json!({"name":"save_draft","arguments":{"version":"checkin/v2","name":"site","id":"script","request":format!("v{rev}"),"expected":rev,"cron":"","site":{"url":"https://example.invalid/"}}});
    agent::call(&mut db, &draft(0)).unwrap();
    let edit = json!({"row":1,"expected":0,"source":"  // private-marker\nexport default function run(){}\n"});
    catalog::edit(&mut db, "site_script", &edit).unwrap();
    assert!(catalog::edit(&mut db, "site_script", &edit).is_err());
    assert_eq!(intake::script(&db, 1).unwrap()["source"], edit["source"]);
    assert!(!crate::dashboard::snapshot(&db)
        .unwrap()
        .to_string()
        .contains("private-marker"));
    assert!(agent::call(&mut db, &json!({"name":"site_script","arguments":edit})).is_err());
    agent::call(&mut db, &draft(1)).unwrap();
    assert!(intake::script(&db, 1).is_err());
    let pending = intake::script(&db, 2).unwrap();
    assert_eq!(pending["revision"], 2);
    assert_eq!(pending["version"], 1);
    assert_eq!(pending["bound"], 1);
    assert!(catalog::edit(
        &mut db,
        "site_script",
        &json!({"row":1,"expected":1,"source":"other"})
    )
    .is_err());
    assert!(agent::review(&mut db, 2, "trial").is_err());
    assert_eq!(count(&db, "jobs"), 0);
}

#[test]
fn private_channels_save_redacts_and_separates_alerts_and_daily() {
    use crate::channels::{save, summary as public, Settings};
    use serde_json::json;
    let mut db = setup();
    let dir = std::env::temp_dir().join(format!("sr-private-ui-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let mut v = json!({"desktop":true,"alerts":false,"daily":true,"ntfy":{"change":"replace","url":"https://example.invalid/notify","topic":"secret_topic","token":"secret_token"},"webhook":{"change":"keep"}});
    let c = save(&mut db, &dir, None, &v).unwrap();
    assert!(!public(&c).to_string().contains("secret"));
    let run = |db: &mut Connection, day: &str, n: i64| {
        let job = schedule(db, &Task::demo(day, day), day, n, n + 60).unwrap();
        let l = claim(db, job, n).unwrap().unwrap();
        finish(db, &l, n, "LOGIN_REQUIRED").unwrap();
    };
    run(&mut db, "2026-11-01", 1);
    assert_eq!(count(&db, "deliveries"), 1);
    v["alerts"] = true.into();
    v["daily"] = false.into();
    v["ntfy"] = json!({"change":"replace","url":"http://example.invalid","topic":"demo"});
    assert!(save(&mut db, &dir, Some(&c), &v).is_err());
    assert_eq!(Settings::load(&dir).unwrap().unwrap().token, "secret_token");
    v["ntfy"] = json!({"change":"replace","url":"https://other.invalid","topic":"demo"});
    let new = save(&mut db, &dir, Some(&c), &v).unwrap();
    assert!(new.token.is_empty());
    assert!(save(&mut db, &dir, Some(&c), &v).is_err());
    run(&mut db, "2026-11-02", 10);
    let mut sent = 0;
    crate::notify::drain(&mut db, 12, |m| {
        assert_eq!(m.kind, "alert");
        sent += 1;
        (200, None)
    })
    .unwrap();
    assert_eq!(sent, 2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn profile_source_is_allowlisted_and_optional() {
    let mut site = serde_json::json!({"url":"https://example.invalid","entry":"readOnly"});
    let gaps = crate::intake::inspect(&site).unwrap();
    for browser in ["msedge", "chrome", "chromium"] {
        site["browser"] = browser.into();
        assert_eq!(crate::intake::inspect(&site).unwrap(), gaps);
    }
    site["browser"] = "../other".into();
    assert!(crate::intake::inspect(&site).is_err());
}
