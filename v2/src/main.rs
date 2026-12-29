#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
use rusqlite::Connection;
use serde_json::{json, Value};
use site_runner_lab::{
    dashboard::*,
    engine, notify, planner,
    runner::{now, run},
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

enum Request {
    Schedule,
    Retry(i64),
    Review(i64, String),
    Daily(i64, i64, bool),
    Pause,
    Quit,
}
struct Core {
    tx: Sender<Request>,
    status: Mutex<Value>,
    rendered: AtomicBool,
}
fn show(app: &AppHandle) -> tauri::Result<()> {
    #[cfg(target_os = "macos")]
    app.set_dock_visibility(true)?;
    if let Some(w) = app.get_webview_window("main") {
        w.unminimize()?;
        w.set_focus()?;
    } else {
        WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
            .visible(!std::env::args().any(|s| s == "--cycles"))
            .min_inner_size(390., 460.)
            .title("Site Runner · 本地验证")
            .inner_size(960., 636.)
            .build()?;
    }
    Ok(())
}

#[tauri::command]
fn status(app: AppHandle) -> Value {
    app.state::<Core>().status.lock().unwrap().clone()
}
#[tauri::command]
fn rendered(app: AppHandle, done: i64) {
    let s = status(app.clone());
    if s["days"][s["today"].as_str().unwrap_or("")]["done"] == done {
        app.state::<Core>().rendered.store(true, Ordering::SeqCst);
    }
}
#[tauri::command]
fn action(
    app: AppHandle,
    op: String,
    id: Option<i64>,
    hour: Option<i64>,
    minute: Option<i64>,
    enabled: Option<bool>,
) -> Result<(), String> {
    let req = match op.as_str() {
        "schedule" => Request::Schedule,
        "trial" | "activate" | "disable" => Request::Review(id.ok_or("无效草稿")?, op),
        "retry" => Request::Retry(id.ok_or("无效任务")?),
        "daily" => Request::Daily(
            hour.ok_or("缺少小时")?,
            minute.ok_or("缺少分钟")?,
            enabled.ok_or("缺少选择")?,
        ),
        "pause" => Request::Pause,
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
    let mut data = snapshot(db).unwrap_or_else(|_| json!({"error":"无法读取数据库"}));
    if let Some(e) = error {
        data["error"] = json!(e)
    }
    *h.state::<Core>().status.lock().unwrap() = data;
    let _ = h.emit("changed", ());
}
fn cycle(h: &AppHandle, db: &mut Connection, req: Option<Request>) -> engine::Result<u64> {
    match req {
        Some(Request::Schedule) => arrange(db, now())?,
        Some(Request::Review(row, step)) => site_runner_lab::agent::review(db, row, &step)?,
        Some(Request::Retry(id)) => repair(db, id)?,
        Some(Request::Daily(hour, minute, on)) => configure(db, hour, minute, on)?,
        Some(Request::Pause) => {
            let d = daily(db)?;
            configure(
                db,
                d["hour"].as_i64().unwrap_or(9),
                d["minute"].as_i64().unwrap_or(0),
                !d["enabled"].as_bool().unwrap_or(false),
            )?
        }
        _ => {}
    }
    planner::expand(db, now())?;
    if let Some(id) = due(db)? {
        let login = db.query_row(
            "SELECT repaired AND code='LOGIN_REQUIRED' FROM jobs WHERE id=?",
            [id],
            |r| r.get(0),
        )?;
        run(db, id, login)?;
    }
    // The lab deliberately has only in-memory desktop and mobile sinks.
    notify::drain(db, now(), |_| (200, None))?;
    publish(h, db, None);
    delay(db)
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
    let s = snapshot(db)?;
    let summary = &s["days"][day(now())];
    let n = s["notices"].as_array().unwrap().len();
    println!("background: {summary}, deliveries: {n}");
    if summary["done"] != 2 || n != 3 || !h.webview_windows().is_empty() {
        return Err("background verification failed".into());
    }
    h.state::<Core>().rendered.store(false, Ordering::SeqCst);
    if !Command::new(std::env::current_exe()?)
        .arg("--reopen")
        .status()?
        .success()
    {
        return Err("reopen failed".into());
    }
    for _ in 0..100 {
        if h.state::<Core>().rendered.load(Ordering::SeqCst) && h.webview_windows().len() == 1 {
            let w = h.get_webview_window("main").unwrap();
            w.eval(r#"document.querySelector('[data-view="log"]').click();Array.from(document.querySelectorAll('#messages .line')).find(n=>n.textContent.startsWith('电脑')).querySelector('button').click();document.querySelector('#summary .primary').click()"#)?;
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
                    if std::env::args().any(|s| s == "--cycles") {
                        cycles(h)?;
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
    let (tx, rx) = mpsc::channel();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|a, args, _| {
            if !args.iter().any(|s| s == "--background") {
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
            action, status, startup, quit, rendered
        ])
        .setup(move |app| {
            let h = app.handle().clone();
            #[cfg(target_os = "macos")]
            if std::env::args().any(|s| s == "--background") {
                h.set_dock_visibility(false)?;
            }
            if std::env::args().any(|s| s == "--reopen") {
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
            app.manage(Core {
                tx,
                status: Mutex::new(snapshot(&db)?),
                rendered: AtomicBool::new(false),
            });
            let menu = MenuBuilder::new(app)
                .text("open", "打开验证窗口")
                .text("pause", "暂停或恢复每日模拟计划")
                .text("quit", "退出验证程序")
                .build()?;
            if !std::env::args().any(|s| s == "--no-tray") {
                if let Err(e) = TrayIconBuilder::new()
                    .icon(app.default_window_icon().unwrap().clone())
                    .menu(&menu)
                    .on_menu_event(|a, e| match e.id().as_ref() {
                        "open" => {
                            let _ = show(a);
                        }
                        "pause" => {
                            let _ = a.state::<Core>().tx.send(Request::Pause);
                        }
                        "quit" => quit(a.clone()),
                        _ => {}
                    })
                    .build(app)
                {
                    eprintln!("托盘不可用 {e}")
                }
            }
            if !std::env::args().any(|s| s == "--background") {
                show(&h)?;
            }
            if smoke {
                arrange(&mut db, now())?;
                h.get_webview_window("main").unwrap().close()?;
            }
            std::thread::spawn(move || {
                let mut request = None;
                let mut exit = 0;
                loop {
                    let wait = match cycle(&h, &mut db, request) {
                        Ok(wait) => wait,
                        Err(e) => {
                            eprintln!("{e}");
                            publish(&h, &db, Some(e.to_string()));
                            if smoke {
                                exit = 2;
                                break;
                            }
                            30
                        }
                    };
                    if smoke && wait > 60 {
                        if let Err(e) = smoke_check(&h, &mut db, &rx) {
                            eprintln!("{e}");
                            exit = 1
                        }
                        break;
                    }
                    request = match rx.recv_timeout(Duration::from_secs(wait)) {
                        Ok(Request::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Ok(r) => Some(r),
                        Err(_) => None,
                    };
                }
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
        .build(tauri::generate_context!())
        .expect("启动验证程序失败");
    app.run(|_a, event| match event {
        RunEvent::ExitRequested {
            api, code: None, ..
        } => api.prevent_exit(),
        #[cfg(target_os = "macos")]
        RunEvent::WindowEvent {
            event: tauri::WindowEvent::Destroyed,
            ..
        } => {
            let _ = _a.set_dock_visibility(false);
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => {
            let _ = show(_a);
        }
        _ => {}
    });
}
