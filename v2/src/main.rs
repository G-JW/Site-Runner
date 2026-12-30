#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
use rusqlite::Connection;
use serde_json::{json, Value};
use site_runner_lab::service_log::{record, Event};
use site_runner_lab::{
    channels,
    dashboard::*,
    engine, manual, notify, planner,
    runner::{now, Batch},
};
use std::{
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
        Mutex,
    },
    time::Duration,
};
use tauri::{
    menu::MenuBuilder, tray::TrayIconBuilder, AppHandle, Emitter, Manager, RunEvent, WebviewUrl,
    WebviewWindowBuilder,
};
use tauri_plugin_autostart::ManagerExt;

struct MenuLabels {
    items: Vec<(
        tauri::menu::MenuItem<tauri::Wry>,
        &'static str,
        &'static str,
    )>,
    english: AtomicBool,
}
impl MenuLabels {
    fn apply(&self, english: bool) -> tauri::Result<()> {
        for (item, zh, en) in &self.items {
            item.set_text(if english { *en } else { *zh })?;
        }
        self.english.store(english, Ordering::SeqCst);
        Ok(())
    }
}
enum Request {
    Language(bool),
    Schedule,
    ImportLegacy(String, Sender<Result<Value, String>>),
    EditorProbe(bool),
    CalendarProbe(Vec<f64>),
    TryDraft(Value, Sender<Result<Value, String>>),
    Clean(
        site_runner_lab::history::Preview,
        Sender<Result<usize, String>>,
    ),
    Wake,
    Agent(String),
    Permission(String, bool),
    Stop,
    Receipt(notify::Outgoing, u16, Option<i64>),
    Edit(String, Value, Sender<Result<(), String>>),
    Retry(i64),
    Resend(i64, String),
    TestChannel(String),
    Review(i64, String),
    Daily(i64, i64, bool, bool),
    Pause(bool),
    Quit,
}
struct Core {
    scratch: Mutex<[Value; 3]>,
    tx: Sender<Request>,
    recorder: site_runner_lab::runner::Recorder,
    batch: Mutex<Batch>,
    senders: Mutex<Vec<std::thread::JoinHandle<()>>>,
    path: std::path::PathBuf,
    preview: Mutex<Option<site_runner_lab::history::Preview>>,
    status: Mutex<Value>,
    activity: Mutex<Value>,
    rendered: AtomicBool,
    paused_channels: bool,
    settings: Mutex<Option<channels::Settings>>,
    route: Mutex<Option<String>>,
}
fn show(app: &AppHandle) -> tauri::Result<()> {
    #[cfg(target_os = "macos")]
    app.set_dock_visibility(true)?;
    if let Some(w) = app.get_webview_window("main") {
        w.unminimize()?;
        w.set_focus()?;
    } else {
        let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::default());
        if std::env::args().any(|s| s == "--smoke") {
            builder = builder.initialization_script("window.__LAB_SMOKE__=true;");
        }
        builder
            .visible(
                !(std::env::args().any(|s| s == "--smoke")
                    && std::env::args().any(|s| s == "--cycles")),
            )
            .min_inner_size(390., 460.)
            .title("Site Runner · 本地验证")
            .inner_size(960., 636.)
            .build()?;
    }
    Ok(())
}

#[tauri::command]
fn automation_paths(app: AppHandle) -> Result<Value, String> {
    let exe = std::env::current_exe()
        .map_err(|_| "无法定位程序")?
        .with_file_name(format!("runnerctl{}", std::env::consts::EXE_SUFFIX));
    if !exe.is_file() {
        return Err("缺少 runnerctl".into());
    }
    let core = app.state::<Core>();
    let root = core.path.parent().ok_or("缺少数据目录")?;
    Ok(json!({"platform":std::env::consts::OS,"executable":exe.to_str(),"userData":root.to_str()}))
}
#[tauri::command]
fn status(app: AppHandle) -> Value {
    let core = app.state::<Core>();
    let mut s = core.status.lock().unwrap().clone();
    s["activity"] = core.activity.lock().unwrap().clone();
    s["route"] = json!(core.route.lock().unwrap().take());
    s["version"] = json!(site_runner_lab::update::VERSION);
    let current = core.settings.lock().unwrap();
    s["simulation"] = json!(current.is_none() && !core.paused_channels);
    if let Some(settings) = current.as_ref() {
        s["channelOptions"] = channels::summary(settings);
        s["scheduledNotifications"] = json!(settings.scheduled != Some(false));
        s["manualPolicies"] =
            json!({"ntfy":settings.ntfy_manual,"webhook":settings.webhook_manual});
    }
    if core.paused_channels {
        s["error"]=json!("通知已暂停。请检查 channels.private.json 的权限、格式和 HTTPS 地址后重启。任务仍会运行。");
        s["routes"] = json!([]);
    }
    s
}
#[tauri::command]
fn rendered(app: AppHandle, done: i64, english: bool) {
    if app.state::<MenuLabels>().english.load(Ordering::SeqCst) != english {
        let _ = app.state::<Core>().tx.send(Request::Language(english));
    }
    let s = app.state::<Core>().status.lock().unwrap().clone();
    if s["days"][s["today"].as_str().unwrap_or("")]["done"] == done {
        app.state::<Core>().rendered.store(true, Ordering::SeqCst);
    }
}
#[tauri::command]
fn scratch(app: AppHandle, slot: String, value: Option<Value>) -> Result<Value, String> {
    // Process lifetime only. Never include editor contents in status events or logs.
    let core = app.state::<Core>();
    let mut slots = core.scratch.lock().map_err(|_| "draft unavailable")?;
    let current = match slot.as_str() {
        "template" => &mut slots[0],
        "intake" => &mut slots[1],
        "siteScript" => &mut slots[2],
        _ => return Err("invalid editor".into()),
    };
    match value {
        None => Ok(current.clone()),
        Some(v) => {
            *current = if v == false { Value::Null } else { v };
            Ok(Value::Null)
        }
    }
}
#[tauri::command]
fn recording_state(app: AppHandle) -> Value {
    app.state::<Core>().recorder.snapshot()
}
#[tauri::command]
fn record_lab(app: AppHandle, cancel: bool, draft: Option<Value>) -> Result<(), String> {
    let recorder = &app.state::<Core>().recorder;
    if cancel {
        recorder.cancel();
        return Ok(());
    }
    recorder
        .reserve(draft.ok_or("缺少草稿")?)
        .map_err(|e| e.to_string())?;
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle.state::<Core>().recorder.run();
        let _ = handle.emit("recording-changed", ());
    });
    Ok(())
}
#[tauri::command]
fn templates(app: AppHandle) -> Result<Value, String> {
    let db = Connection::open_with_flags(
        &app.state::<Core>().path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| e.to_string())?;
    site_runner_lab::templates::list(&db).map_err(|e| e.to_string())
}
#[tauri::command]
async fn day_jobs(app: AppHandle, date: String) -> Result<Value, String> {
    let db = Connection::open_with_flags(
        &app.state::<Core>().path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| e.to_string())?;
    calendar(&db, &date).map_err(|e| e.to_string())
}
#[tauri::command]
async fn profile_info(app: AppHandle, row: i64, url: String, check: bool) -> Result<Value, String> {
    if std::env::args().any(|s| s == "--smoke") {
        return Err("验证模式".into());
    }
    let path = app.state::<Core>().path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| e.to_string())?;
        site_runner_lab::live::profile_info(&db, row, &url, check).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn live_login(app: AppHandle, row: i64, url: String) -> Result<(), String> {
    if std::env::args().any(|s| s == "--smoke") {
        return Err("验证模式".into());
    }
    let path = app.state::<Core>().path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| e.to_string())?;
        site_runner_lab::live::login(&db, row, &url).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
fn site_script(app: AppHandle, row: i64) -> Result<Value, String> {
    let db = Connection::open_with_flags(
        &app.state::<Core>().path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| e.to_string())?;
    site_runner_lab::intake::script(&db, row).map_err(|e| e.to_string())
}
#[tauri::command]
async fn review_page(
    app: AppHandle,
    row: i64,
    confirmed: Option<String>,
) -> Result<String, String> {
    let path = app.state::<Core>().path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| e.to_string())?;
        let target = site_runner_lab::intake::review_url(&db, row).map_err(|e| e.to_string())?;
        if let Some(expected) = confirmed {
            if expected != target || std::env::args().any(|s| s == "--smoke") {
                return Err("无法打开该页面".to_owned());
            }
            site_runner_lab::runner::open_in_edge(&target).map_err(|e| e.to_string())?;
        }
        Ok(target)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn browsers(install: bool) -> Result<Value, String> {
    if install && std::env::args().any(|s| s == "--smoke") {
        return Err("隔离测试不安装浏览器".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        if install {
            site_runner_lab::runner::install_managed().map_err(|e| e.to_string())?
        }
        site_runner_lab::runner::browser_status().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn check_update() -> Result<Value, String> {
    if std::env::args().any(|s| s == "--smoke") {
        return Err("隔离测试不访问 GitHub".into());
    }
    tauri::async_runtime::spawn_blocking(|| {
        site_runner_lab::update::check().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
fn failure_image(app: AppHandle, id: i64, generation: i64) -> Result<String, String> {
    let db = Connection::open_with_flags(
        &app.state::<Core>().path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| e.to_string())?;
    db.query_row(
        "SELECT png FROM attempt_details WHERE job=? AND generation=? AND png IS NOT NULL",
        [id, generation],
        |r| r.get(0),
    )
    .map_err(|_| "截图已清理".into())
}
#[tauri::command]
fn records(
    app: AppHandle,
    day: String,
    task: String,
    status: String,
    index: u32,
) -> Result<Value, String> {
    let db = Connection::open_with_flags(
        &app.state::<Core>().path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| e.to_string())?;
    site_runner_lab::history::page(&db, &day, &task, &status, index).map_err(|e| e.to_string())
}
#[tauri::command]
async fn cleanup(app: AppHandle, days: Option<i64>) -> Result<usize, String> {
    let core = app.state::<Core>();

    if let Some(days) = days {
        let db =
            Connection::open_with_flags(&core.path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|e| e.to_string())?;
        let plan =
            site_runner_lab::history::preview(&db, now(), days).map_err(|e| e.to_string())?;
        let n = plan.count();
        *core.preview.lock().unwrap() = Some(plan);
        Ok(n)
    } else {
        let (reply, rx) = mpsc::channel();
        let preview = core.preview.lock().unwrap().take().ok_or("请先预览")?;
        core.tx
            .send(Request::Clean(preview, reply))
            .map_err(|_| "核心已退出")?;
        tauri::async_runtime::spawn_blocking(move || {
            rx.recv().unwrap_or_else(|_| Err("核心已退出".into()))
        })
        .await
        .map_err(|e| e.to_string())?
    }
}
#[tauri::command]
async fn preview_agent(app: AppHandle, row: i64) -> Result<Value, String> {
    let db = Connection::open_with_flags(
        &app.state::<Core>().path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| e.to_string())?;
    site_runner_lab::agent::preview(&db, row, now()).map_err(|e| e.to_string())
}
#[tauri::command]
async fn preview_schedule(app: AppHandle, value: Value) -> Result<Value, String> {
    let db = Connection::open_with_flags(
        &app.state::<Core>().path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| e.to_string())?;
    site_runner_lab::catalog::preview(&db, &value, now()).map_err(|e| e.to_string())
}
#[tauri::command]
async fn try_draft(app: AppHandle, value: Value) -> Result<Value, String> {
    let (reply, rx) = mpsc::channel();
    app.state::<Core>()
        .tx
        .send(Request::TryDraft(value, reply))
        .map_err(|_| "核心已退出")?;
    tauri::async_runtime::spawn_blocking(move || {
        rx.recv().unwrap_or_else(|_| Err("核心已退出".into()))
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn catalog(app: AppHandle, op: String, value: Value) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    app.state::<Core>()
        .tx
        .send(Request::Edit(op, value, tx))
        .map_err(|_| "核心已退出".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        rx.recv().unwrap_or_else(|_| Err("核心已退出".into()))
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
fn calendar_probe(app: AppHandle, samples: Vec<f64>) -> Result<(), String> {
    if !std::env::args().any(|s| s == "--smoke") || samples.len() > 100 {
        return Err("calendar probe unavailable".into());
    }
    app.state::<Core>()
        .tx
        .send(Request::CalendarProbe(samples))
        .map_err(|_| "probe disconnected".into())
}
#[tauri::command]
fn action(
    app: AppHandle,
    op: String,
    client: Option<String>,
    id: Option<i64>,
    hour: Option<i64>,
    minute: Option<i64>,
    catch_up: Option<bool>,
    enabled: Option<bool>,
) -> Result<(), String> {
    let req = match op.as_str() {
        "editor_probe" if std::env::args().any(|s| s == "--smoke") => {
            Request::EditorProbe(enabled.unwrap_or(false))
        }
        "permission" => {
            Request::Permission(client.ok_or("缺少客户端")?, enabled.ok_or("缺少选择")?)
        }
        "stop" => Request::Stop,
        "schedule" => Request::Schedule,
        "trial" | "activate" | "disable" => Request::Review(id.ok_or("无效草稿")?, op),
        "resend" => Request::Resend(id.ok_or("无效消息")?, client.ok_or("请选择渠道")?),
        "test_channel" => Request::TestChannel(client.ok_or("请选择渠道")?),
        "retry" => Request::Retry(id.ok_or("无效任务")?),
        "daily" => Request::Daily(
            hour.ok_or("缺少小时")?,
            minute.ok_or("缺少分钟")?,
            enabled.ok_or("缺少选择")?,
            catch_up.ok_or("缺少补跑选择")?,
        ),
        "pause" => Request::Pause(true),
        "resume" => Request::Pause(false),
        _ => return Err("未知操作".into()),
    };
    app.state::<Core>()
        .tx
        .send(req)
        .map_err(|_| "核心已退出".into())
}
#[tauri::command]
fn startup(app: AppHandle, enabled: Option<bool>) -> Result<bool, String> {
    if std::env::args().any(|s| s == "--smoke") {
        return Err("验证期间不操作登录项".into());
    }
    let manager = app.autolaunch();
    if let Some(value) = enabled {
        (if value {
            manager.enable()
        } else {
            manager.disable()
        })
        .map_err(|e| e.to_string())?;
    }
    manager.is_enabled().map_err(|e| e.to_string())
}
#[tauri::command]
fn quit(app: AppHandle) {
    let _ = app.state::<Core>().tx.send(Request::Quit);
}

fn publish(h: &AppHandle, db: &Connection, error: Option<String>) {
    let mut data = desktop_snapshot(db).unwrap_or_else(|_| json!({"error":"无法读取数据库"}));
    if let Some(e) = error {
        data["error"] = json!(e)
    }
    *h.state::<Core>().status.lock().unwrap() = data;
    let _ = h.emit("changed", ());
}
fn cycle(h: &AppHandle, db: &mut Connection, req: Option<Request>) -> engine::Result<u64> {
    match req {
        Some(Request::Clean(preview, reply)) => {
            let _ = reply.send(
                site_runner_lab::history::clean(db, &preview, now()).map_err(|e| e.to_string()),
            );
        }
        Some(Request::TryDraft(value, reply)) => {
            let _ = reply
                .send(site_runner_lab::catalog::try_draft(db, &value).map_err(|e| e.to_string()));
        }
        Some(Request::Agent(id)) => {
            site_runner_lab::mailbox::process(db, &h.path().app_data_dir()?, &id)?
        }
        Some(Request::Language(english)) => {
            h.state::<MenuLabels>().apply(english)?;
            db.execute(
                "INSERT OR REPLACE INTO preferences(name,value) VALUES('ui_language',?)",
                [if english { "en" } else { "zh-CN" }],
            )?;
        }
        Some(Request::Permission(client, enabled)) => {
            site_runner_lab::agent::authorize(db, &client, enabled)?
        }
        Some(Request::Receipt(job, status, retry)) => {
            notify::record(db, job, now(), status, retry)?
        }
        Some(Request::ImportLegacy(key, reply)) => {
            let result =
                site_runner_lab::migration::import_desktop(db, &h.path().app_data_dir()?, &key)
                    .map_err(|e| e.to_string());
            publish(h, db, None);
            let _ = reply.send(result);
        }
        Some(Request::Edit(op, value, reply)) => {
            let result = if op == "notification_settings" {
                let core = h.state::<Core>();
                if core.paused_channels || std::env::args().any(|s| s == "--smoke") {
                    Err("当前无法覆盖通知配置".to_string())
                } else {
                    let mut slot = core.settings.lock().unwrap();
                    channels::save(
                        db,
                        core.path.parent().ok_or("无效数据目录")?,
                        slot.as_ref(),
                        &value,
                    )
                    .map(|c| *slot = Some(c))
                    .map_err(|e| e.to_string())
                }
            } else {
                site_runner_lab::catalog::edit(db, &op, &value).map_err(|e| e.to_string())
            };
            publish(h, db, None);
            let _ = reply.send(result);
        }
        Some(Request::Stop) => {
            let ids=db.prepare("SELECT id FROM jobs WHERE day=? AND state='pending' AND json_extract(spec,'$.source') NOT IN ('manual','trial') AND due<=(SELECT min(due) FROM jobs WHERE state='pending' AND json_extract(spec,'$.source') NOT IN ('manual','trial'))")?.query_map([day(now())],|r|r.get::<_,i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
            for id in ids {
                engine::stop(db, id, now())?;
            }
        }
        Some(Request::Schedule) => arrange(db, now())?,
        Some(Request::Review(row, step)) => site_runner_lab::agent::review(db, row, &step)?,
        Some(Request::TestChannel(channel)) => {
            if h.state::<Core>().paused_channels {
                return Err("通知已暂停".into());
            }
            notify::enqueue_test(db, &channel, now())?;
        }
        Some(Request::Resend(id, channel)) => {
            db.execute("UPDATE deliveries SET state='pending',next_try=0,tries=0 WHERE event=? AND channel=? AND state='failed' AND EXISTS(SELECT 1 FROM channels c WHERE c.id=deliveries.channel AND c.revision=deliveries.revision AND c.enabled)",rusqlite::params![id,channel])?;
        }
        Some(Request::Retry(id)) => repair(db, id)?,
        Some(Request::Daily(hour, minute, on, catch_up)) => {
            configure(db, hour, minute, on, catch_up)?
        }
        Some(Request::Pause(value)) => planner::set_paused(db, now(), value)?,
        _ => {}
    }
    planner::expand(db, now())?;
    if due(db)?.is_some() {
        h.state::<Core>()
            .batch
            .lock()
            .unwrap()
            .scheduled(db, now())?;
    } else if manual::busy(db)? {
        manual::run_next(db, &mut h.state::<Core>().batch.lock().unwrap())?;
    }
    let config = h.state::<Core>().settings.lock().unwrap().clone();
    if let Some(config) = config {
        let core = h.state::<Core>();
        let mut senders = core.senders.lock().unwrap();
        senders.retain(|handle| !handle.is_finished());
        for job in notify::take_ready(db, now())? {
            let app = h.clone();
            let config = config.clone();
            let tx = core.tx.clone();
            let message = job.message.clone();
            let task = std::thread::spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let m = &message;
                    if m.channel == "desktop" {
                        let h = app.clone();
                        let day = m.day.clone();
                        channels::desktop(m, move || {
                            *h.state::<Core>().route.lock().unwrap() = Some(day.clone());
                            let a = h.clone();
                            let _ = h.run_on_main_thread(move || {
                                let _ = show(&a);
                                let _ = a.emit("changed", ());
                            });
                        })
                    } else {
                        config.mobile(m)
                    }
                }))
                .unwrap_or((0, None));
                let _ = tx.send(Request::Receipt(job, result.0, result.1));
            });
            senders.push(task);
        }
    } else if !h.state::<Core>().paused_channels {
        notify::drain(db, now(), |_| (200, None))?;
    }
    let queued = manual::busy(db)?;
    if !queued && due(db)?.is_none() {
        *h.state::<Core>().batch.lock().unwrap() = Batch::default();
    }
    let error = if !queued && due(db)?.is_none() {
        site_runner_lab::history::maintain(db, now())
            .err()
            .map(|_| "历史清理失败，设置中可关闭自动清理".to_string())
    } else {
        None
    };
    publish(h, db, error);
    if queued {
        return Ok(0);
    }
    delay_with_channels(db, !h.state::<Core>().paused_channels)
}
fn cycles(h: &AppHandle) -> engine::Result<()> {
    for i in 1..=50 {
        h.get_webview_window("main")
            .ok_or("window missing")?
            .close()?;
        for _ in 0..100 {
            if h.webview_windows().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(30))
        }
        if !h.webview_windows().is_empty() {
            return Err("window leaked".into());
        }
        h.state::<Core>().rendered.store(false, Ordering::SeqCst);
        let app = h.clone();
        h.run_on_main_thread(move || {
            let _ = show(&app);
        })?;
        for _ in 0..150 {
            if h.state::<Core>().rendered.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(30))
        }
        if !h.state::<Core>().rendered.load(Ordering::SeqCst) || h.webview_windows().len() != 1 {
            return Err("render failed".into());
        }
        if i % 10 == 0 {
            println!("window cycles: {i}")
        }
    }
    Ok(())
}
fn smoke_check(
    h: &AppHandle,
    db: &mut Connection,
    rx: &mpsc::Receiver<Request>,
) -> engine::Result<()> {
    let labels = h.state::<MenuLabels>();
    labels.apply(true)?;
    if labels.items[0].0.text()? != "Open Site Runner Lab" {
        return Err("English tray label missing".into());
    }
    labels.apply(false)?;
    if labels.items[0].0.text()? != "打开验证窗口" {
        return Err("Chinese tray label missing".into());
    }
    let s = snapshot(db)?;
    let summary = &s["days"][day(now())];
    let n = s["notices"].as_array().unwrap().len();
    println!("background: {summary}, deliveries: {n}");
    let activity = h.state::<Core>().activity.lock().unwrap().clone();
    if !activity["active"].is_null() || activity["serial"].as_u64().unwrap_or(0) <= 7 {
        return Err("missing execution phases or stale activity".into());
    }
    if summary["done"] != 2 || n != 3 || !h.webview_windows().is_empty() {
        return Err("background verification failed".into());
    }
    h.state::<Core>().rendered.store(false, Ordering::SeqCst);
    if !Command::new(std::env::current_exe()?)
        .arg("--smoke")
        .arg("--reopen")
        .status()?
        .success()
    {
        return Err("reopen failed".into());
    }
    for _ in 0..100 {
        if h.state::<Core>().rendered.load(Ordering::SeqCst) && h.webview_windows().len() == 1 {
            let w = h.get_webview_window("main").unwrap();
            w.eval(r#"(()=> {
                document.querySelector('[data-view="log"]').click();
                const notice=Array.from(document.querySelectorAll('#messages .line')).find(n=>n.textContent.startsWith('电脑'));
                document.addEventListener('day-drawn',()=>document.querySelector('#summary .primary')?.click(),{once:true});
                notice.querySelector('button').click();
            })()"#)?;
            let request = rx.recv_timeout(Duration::from_secs(5))?;
            if !matches!(request, Request::Retry(_)) {
                return Err("repair command missing".into());
            }
            h.state::<Core>().rendered.store(false, Ordering::SeqCst);
            cycle(h, db, Some(request))?;
            let s = snapshot(db)?;
            let today = &s["days"][day(now())];
            let writes: i64 = db.query_row("SELECT sum(writes) FROM attempts", [], |r| r.get(0))?;
            let reports:i64=db.query_row("SELECT count(*) FROM events WHERE kind='daily' AND json_extract(snapshot,'$.done')=2",[],|r|r.get(0))?;
            println!("recovered: {today}, writes: {writes}, original reports: {reports}");
            if today["done"] != 3
                || today["recovered"] != 1
                || writes != 2
                || reports != 1
                || s["notices"].as_array().unwrap().len() != 3
            {
                return Err("repair failed".into());
            }
            for _ in 0..50 {
                if h.state::<Core>().rendered.load(Ordering::SeqCst) {
                    if std::env::args().any(|s| s == "--editor") {
                        w.eval(include_str!("../editor-probe.js"))?;
                        if !matches!(
                            rx.recv_timeout(Duration::from_secs(20))?,
                            Request::EditorProbe(true)
                        ) {
                            return Err("offline editor verification failed".into());
                        }
                        println!("offline editor: format and plain-text round trip passed");
                    }
                    if std::env::args().any(|s| s == "--calendar") {
                        db.execute_batch("WITH RECURSIVE n(x) AS (SELECT 0 UNION ALL SELECT x+1 FROM n WHERE x<99999)
                          INSERT INTO jobs(task,spec,day,due,cutoff,logical,state,code)
                          SELECT 'benchmark','{\"source\":\"demo\",\"profile\":\"benchmark\",\"activity\":\"local\"}',date('2000-01-01','+'||(x/25)||' days'),x,x+100,x,'done','ALREADY_DONE' FROM n;")?;
                        w.eval(include_str!("../calendar-probe.js"))?;
                        let Request::CalendarProbe(mut times) =
                            rx.recv_timeout(Duration::from_secs(45))?
                        else {
                            return Err("missing calendar report".into());
                        };
                        if times.len() != 100 || times.iter().any(|x| !x.is_finite() || *x < 0.0) {
                            return Err("calendar samples incomplete".into());
                        }
                        times.sort_by(f64::total_cmp);
                        println!(
                            "100k jobs, 100 months: median {:.2} ms, p95 {:.2} ms, max {:.2} ms",
                            (times[49] + times[50]) / 2.0,
                            times[94],
                            times[99]
                        );
                        if times[94] > 300.0 {
                            return Err("calendar p95 over budget".into());
                        }
                    }
                    if std::env::args().any(|s| s == "--cycles") {
                        cycles(h)?;
                    }
                    if std::env::args().any(|s| s == "--measure") {
                        if let Some(window) = h.get_webview_window("main") {
                            window.destroy()?;
                        }
                        println!("idle start {}", std::process::id());
                        std::thread::sleep(Duration::from_secs(65));
                    }
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            return Err("repaired view missing".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("window did not render".into())
}

fn main() {
    // Isolated smoke launches must never raise a user's running preview or
    // mistake successful forwarding to that preview for a passing test.
    let mut context = tauri::generate_context!();
    if std::env::args().any(|arg| arg == "--smoke") {
        context.config_mut().identifier.push_str(".smoke");
    }
    let (tx, rx) = mpsc::channel();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|a, args, _| {
            if let Some(id) = args.iter().find_map(|s| s.strip_prefix("--agent-request=")) {
                if let Some(core) = a.try_state::<Core>() {
                    let _ = core.tx.send(Request::Agent(id.into()));
                }
            } else if args.iter().any(|s| s == "--wake") {
                if let Some(core) = a.try_state::<Core>() {
                    let _ = core.tx.send(Request::Wake);
                }
            } else if !args.iter().any(|s| s == "--background") {
                let h = a.clone();
                let _ = a.run_on_main_thread(move || {
                    if let Err(e) = show(&h) {
                        eprintln!("{e}")
                    }
                });
            }
        }))
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .arg("--background")
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            automation_paths,
            browsers,
            preview_agent,
            review_page,
            migration_preview,
            legacy_history,
            import_legacy,
            profile_info,
            live_login,
            site_script,
            preview_schedule,
            try_draft,
            check_update,
            calendar_probe,
            action,
            status,
            startup,
            quit,
            rendered,
            catalog,
            failure_image,
            records,
            cleanup,
            day_jobs,
            templates,
            recording_state,
            scratch,
            record_lab
        ])
        .setup(move |app| {
            let h = app.handle().clone();
            #[cfg(target_os = "macos")]
            if std::env::args().any(|s| s == "--background" || s == "--wake") {
                h.set_dock_visibility(false)?;
            }
            if std::env::args().any(|s| s == "--reopen" || s.starts_with("--agent-request=")) {
                return Err("single instance forwarding failed".into());
            }
            let smoke = std::env::args().any(|s| s == "--smoke");
            let dir = if smoke {
                std::env::temp_dir().join(format!("runner-lab-{}", std::process::id()))
            } else {
                app.path().app_data_dir()?
            };
            std::fs::create_dir_all(&dir)?;
            let path = dir.join("runner.sqlite");
            let lock = std::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(dir.join("runner.lock"))?;
            fs2::FileExt::try_lock_exclusive(&lock)?;
            let mut db = Connection::open(&path)?;
            engine::init(&db)?;
            engine::recover(&mut db, now())?;
            let (settings, paused_channels) = if smoke {
                (None, false)
            } else {
                channels::startup(&mut db, &dir)?
            };
            app.manage(Core {
                path: path.clone(),
                preview: Mutex::new(None),
                paused_channels,
                settings: Mutex::new(settings),
                route: Mutex::new(None),
                tx,
                status: Mutex::new(desktop_snapshot(&db)?),
                activity: Mutex::new(Value::Null),
                rendered: AtomicBool::new(false),
                recorder: Default::default(),
                scratch: Default::default(),
                batch: Mutex::new(Batch::default()),
                senders: Mutex::new(Vec::new()),
            });
            let english: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM preferences WHERE name='ui_language' AND value='en')",
                [],
                |r| r.get(0),
            )?;
            let mut labels = MenuLabels {
                items: Vec::new(),
                english: AtomicBool::new(english),
            };
            let mut menu = MenuBuilder::new(app);
            for (id, zh, en) in [
                ("open", "打开验证窗口", "Open Site Runner Lab"),
                (
                    "pause",
                    "暂停全部自动计划（保留已到期任务）",
                    "Pause schedules (keep due tasks)",
                ),
                (
                    "resume",
                    "恢复自动计划（跳过暂停期间）",
                    "Resume schedules (skip paused interval)",
                ),
                ("quit", "退出验证程序", "Quit Site Runner Lab"),
            ] {
                let item = tauri::menu::MenuItem::with_id(
                    app,
                    id,
                    if english { en } else { zh },
                    true,
                    None::<&str>,
                )?;
                menu = menu.item(&item);
                labels.items.push((item, zh, en));
            }
            let menu = menu.build()?;
            #[cfg(target_os = "macos")]
            {
                let exit = tauri::menu::MenuItem::with_id(
                    app,
                    "exit-lab",
                    if english {
                        "Quit Site Runner"
                    } else {
                        "退出 Site Runner"
                    },
                    true,
                    Some("CmdOrCtrl+Q"),
                )?;
                let submenu = tauri::menu::SubmenuBuilder::new(app, "Site Runner")
                    .item(&exit)
                    .build()?;
                app.set_menu(MenuBuilder::new(app).item(&submenu).build()?)?;
                labels
                    .items
                    .push((exit, "退出 Site Runner", "Quit Site Runner"));
                app.on_menu_event(|app, event| {
                    if event.id().as_ref() == "exit-lab" {
                        quit(app.clone())
                    }
                });
            }
            app.manage(labels);
            if !std::env::args().any(|s| s == "--no-tray") {
                if let Err(e) = TrayIconBuilder::new()
                    .icon(app.default_window_icon().unwrap().clone())
                    .menu(&menu)
                    .on_menu_event(|a, e| match e.id().as_ref() {
                        "open" => {
                            let _ = show(a);
                        }
                        "pause" => {
                            let _ = a.state::<Core>().tx.send(Request::Pause(true));
                        }
                        "resume" => {
                            let _ = a.state::<Core>().tx.send(Request::Pause(false));
                        }
                        "quit" => quit(a.clone()),
                        _ => {}
                    })
                    .build(app)
                {
                    eprintln!("托盘不可用 {e}")
                }
            }
            if !std::env::args().any(|s| s == "--background" || s == "--wake") {
                show(&h)?;
            }
            if smoke {
                arrange(&mut db, now())?;
                h.get_webview_window("main").unwrap().close()?;
            }
            std::thread::spawn(move || {
                let handle = h.clone();
                let serial = std::cell::Cell::new(0_u64);
                let current =
                    std::cell::RefCell::new(std::collections::BTreeMap::<i64, Value>::new());
                site_runner_lab::runner::observe_runs(move |active| {
                    serial.set(serial.get() + 1);
                    let mut current = current.borrow_mut();
                    if let Some(job) = active["job"].as_i64() {
                        if active["phase"] == "finished" {
                            current.remove(&job);
                        } else {
                            current.insert(job, active);
                        }
                    } else {
                        current.clear();
                    }
                    let jobs = current.values().collect::<Vec<_>>();
                    let state =
                        json!({"serial":serial.get(),"active":(!jobs.is_empty()).then_some(jobs)});
                    *handle.state::<Core>().activity.lock().unwrap() = state.clone();
                    let _ = handle.emit("execution-phase", state);
                });
                let log = |event| {
                    if !smoke {
                        record(&dir, event)
                    }
                };
                log(Event::Start);
                if paused_channels {
                    log(Event::ChannelsPaused)
                }
                let mut request = None;
                let mut idle_until = None;
                let mut exit = 0;
                loop {
                    match &request {
                        Some(Request::Wake) => log(Event::Wake),
                        Some(Request::Receipt(_, status, _)) if !(200..300).contains(status) => {
                            log(Event::DeliveryFailed)
                        }
                        _ => {}
                    }
                    let wait = match cycle(&h, &mut db, request) {
                        Ok(wait) => wait,
                        Err(e) => {
                            log(Event::CycleFailed);
                            if smoke {
                                eprintln!("{e}");
                            }
                            publish(&h, &db, Some(e.to_string()));
                            if smoke {
                                exit = 2;
                                break;
                            }
                            30
                        }
                    };
                    if smoke && wait > 60 && idle_until.is_none() {
                        if let Err(e) = smoke_check(&h, &mut db, &rx) {
                            eprintln!("{e}");
                            exit = 1;
                            break;
                        }
                        if !std::env::args().any(|s| s == "--idle-10m") {
                            break;
                        }
                        if let Some(w) = h.get_webview_window("main") {
                            let _ = w.destroy();
                        }
                        println!("idle start {}", std::process::id());
                        idle_until = Some(std::time::Instant::now() + Duration::from_secs(620));
                    }
                    let mut timeout = Duration::from_secs(wait);
                    if let Some(end) = idle_until {
                        let remaining = end.saturating_duration_since(std::time::Instant::now());
                        if remaining.is_zero() {
                            break;
                        }
                        timeout = timeout.min(remaining);
                    }
                    request = match rx.recv_timeout(timeout) {
                        Ok(Request::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Ok(r) => Some(r),
                        Err(_) => None,
                    };
                }
                *h.state::<Core>().batch.lock().unwrap() = Batch::default();
                let _ = manual::cancel(&db);
                h.state::<Core>().recorder.shutdown();
                for task in std::mem::take(&mut *h.state::<Core>().senders.lock().unwrap()) {
                    let _ = task.join();
                }
                // Only persist outstanding receipts. Do not enqueue fresh work on shutdown.
                for request in rx.try_iter() {
                    if let Request::Receipt(job, status, retry) = request {
                        if notify::record(&db, job, now(), status, retry).is_err() {
                            exit = 1
                        }
                    }
                }
                log(Event::Stop);
                drop(db);
                drop(lock);
                if smoke {
                    let _ = std::fs::remove_file(path);
                    let _ = std::fs::remove_file(dir.join("runner.lock"));
                    let _ = std::fs::remove_dir(dir);
                }
                h.exit(exit);
            });
            Ok(())
        })
        .build(context)
        .expect("启动验证程序失败");
    app.run(|_a, event| match event {
        RunEvent::ExitRequested {
            api, code: None, ..
        } => api.prevent_exit(),
        RunEvent::WindowEvent {
            event: tauri::WindowEvent::Destroyed,
            ..
        } => {
            #[cfg(target_os = "macos")]
            let _ = _a.set_dock_visibility(false);
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => {
            let _ = show(_a);
        }
        _ => {}
    });
}

#[tauri::command]
async fn migration_preview(app: AppHandle, source: String) -> Result<Value, String> {
    if std::env::args().any(|s| s == "--smoke") {
        return Err("验证模式".into());
    }
    let root = app.path().app_data_dir().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let key: String = Connection::open_in_memory()
            .and_then(|db| db.query_row("SELECT hex(randomblob(16))", [], |r| r.get(0)))
            .map_err(|e| e.to_string())?;
        let dir = root.join(format!("migration-{key}"));
        let mut report = site_runner_lab::migration::shadow(std::path::Path::new(&source), &dir)
            .map_err(|e| e.to_string())?;
        report["key"] = json!(key);
        report["dir"] = json!(dir);
        Ok(report)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn import_legacy(app: AppHandle, key: String) -> Result<Value, String> {
    if std::env::args().any(|s| s == "--smoke") {
        return Err("验证模式".into());
    }
    let (tx, rx) = mpsc::channel();
    app.state::<Core>()
        .tx
        .send(Request::ImportLegacy(key, tx))
        .map_err(|_| "核心已退出")?;
    tauri::async_runtime::spawn_blocking(move || {
        rx.recv().unwrap_or_else(|_| Err("核心已退出".into()))
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
fn legacy_history(app: AppHandle, index: u32) -> Result<Value, String> {
    let db = Connection::open_with_flags(
        &app.state::<Core>().path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| e.to_string())?;
    let records:String=db.query_row("SELECT json_group_array(json_object('name',label,'started',started,'status',status,'trigger',trigger,'outcome',outcome)) FROM (SELECT s.label,r.* FROM imported_runs r JOIN imported_sites s ON s.id=r.task ORDER BY started DESC,r.rowid DESC LIMIT 50 OFFSET ?)",[i64::from(index)*50],|r|r.get(0)).map_err(|e|e.to_string())?;
    serde_json::from_str(&records).map_err(|e| e.to_string())
}
