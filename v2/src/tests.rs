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
    dashboard::configure(&mut db, 9, 0, true).unwrap();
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
    dashboard::configure(&mut db, 9, 0, false).unwrap();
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
