use serde_json::json;
use site_runner_lab::{agent, engine};
use std::{
    io::{self, BufRead, Read},
    path::PathBuf,
};
fn main() -> engine::Result<()> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_default();
    if mode == "browsers" || mode == "install-chromium" {
        if args.next().is_some() {
            return Err("unexpected argument".into());
        }
        if mode == "install-chromium" {
            site_runner_lab::runner::install_managed()?
        }
        println!("{}", site_runner_lab::runner::browser_status()?);
        return Ok(());
    }
    if mode == "legacy-trial" {
        if args.next().as_deref() != Some("--trusted-stdin") || args.next().is_some() {
            std::process::exit(2);
        }
        std::process::exit(site_runner_lab::runner::legacy_trial()?);
    }
    if mode == "portable" {
        std::process::exit(site_runner_lab::runner::portable(args)?);
    }
    if mode == "soak" {
        return site_runner_lab::soak::start(&PathBuf::from(
            args.next().ok_or("missing new directory")?,
        ));
    }
    if mode.starts_with("--") {
        let code = oneshot()?;
        std::process::exit(code)
    }
    if matches!(mode.as_str(), "preview-backups" | "clean-backups") {
        let root = PathBuf::from(args.next().ok_or("missing archive root")?);
        let days = args.next().ok_or("missing days")?.parse::<u32>()?;
        let token = if mode == "clean-backups" {
            Some(args.next().ok_or("missing preview token")?)
        } else {
            None
        };
        if args.next().is_some() {
            return Err("unexpected argument".into());
        }
        println!(
            "{}",
            site_runner_lab::migration::retain_backups(&root, days, token.as_deref())?
        );
        return Ok(());
    }
    if mode == "rollback-lab" {
        let before = PathBuf::from(args.next().ok_or("missing pre-upgrade snapshot")?);
        let after = PathBuf::from(args.next().ok_or("missing post-upgrade snapshot")?);
        let destination = PathBuf::from(args.next().ok_or("missing new directory")?);
        if args.next().is_some() {
            return Err("unexpected argument".into());
        }
        println!(
            "{}",
            site_runner_lab::migration::rollback_lab(&before, &after, &destination)?
        );
        return Ok(());
    }
    if matches!(mode.as_str(), "backup-lab" | "restore-lab") {
        let source = PathBuf::from(args.next().ok_or("missing database")?);
        let destination = PathBuf::from(args.next().ok_or("missing new directory")?);
        if args.next().is_some() {
            return Err("unexpected argument".into());
        }
        let report =
            site_runner_lab::migration::snapshot_lab(&source, &destination, mode == "restore-lab")?;
        println!("{report}");
        return Ok(());
    }
    if mode == "verify-update" {
        let envelope = PathBuf::from(args.next().ok_or("missing manifest")?);
        let package = PathBuf::from(args.next().ok_or("missing artifact")?);
        if args.next().is_some() {
            return Err("unexpected argument".into());
        }
        println!(
            "{}",
            site_runner_lab::update::verify_package(&envelope, &package)?
        );
        return Ok(());
    }
    if mode == "preview-channels" {
        let source = PathBuf::from(args.next().ok_or("missing shadow directory")?);
        if args.next().is_some() {
            return Err("unexpected argument".into());
        }
        println!("{}", site_runner_lab::migration::preview_channels(&source)?);
        return Ok(());
    }
    if mode == "stage-channels" {
        let source = PathBuf::from(args.next().ok_or("missing shadow directory")?);
        let dest = PathBuf::from(args.next().ok_or("missing review directory")?);
        let selected: Vec<_> = args.collect();
        println!(
            "{}",
            site_runner_lab::migration::stage_selected_channels(&source, &dest, &selected)?
        );
        return Ok(());
    }
    if mode == "stage-sites" {
        let source = PathBuf::from(args.next().ok_or("missing sealed snapshot")?);
        let target = PathBuf::from(args.next().ok_or("missing new directory")?);
        if args.next().is_some() {
            return Err("unexpected argument".into());
        }
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&target)?;
        let mut db = rusqlite::Connection::open(target.join("runner.sqlite"))?;
        engine::init(&db)?;
        println!(
            "{}",
            site_runner_lab::migration::import_sites(
                &mut db,
                &source,
                &iana_time_zone::get_timezone()?
            )?
        );
        return Ok(());
    }
    if mode == "shadow" || mode == "rollback" {
        let first = PathBuf::from(args.next().ok_or("missing path")?);
        let report = if mode == "shadow" {
            site_runner_lab::migration::shadow(
                &first,
                &PathBuf::from(args.next().ok_or("missing new directory")?),
            )?
        } else {
            site_runner_lab::migration::rollback(&first)?
        };
        println!("{report}");
        return Ok(());
    }
    if !matches!(mode.as_str(), "cli" | "mcp") {
        eprintln!("runnerctl cli|mcp <lab-directory>");
        std::process::exit(2)
    }
    let dir = PathBuf::from(args.next().ok_or("missing lab directory")?);
    let session = if mode == "mcp" {
        Some(rusqlite::Connection::open_in_memory()?.query_row(
            "SELECT 'mcp-' || hex(randomblob(16))",
            [],
            |r| r.get::<_, String>(0),
        )?)
    } else {
        None
    };
    let mut input = io::stdin().lock();
    let mut connected = false;
    loop {
        let mut line = String::new();
        let bytes = input.by_ref().take(16387).read_line(&mut line)?;
        if bytes == 0 {
            if !connected {
                break;
            }
            connected = false;
            line = json!({"method":"notifications/site-runner/disconnect"}).to_string();
        }
        if bytes >= 16387 || line.trim_end_matches(['\n', '\r']).len() > 16384 {
            return Err("request too large".into());
        }
        let Ok(request) = serde_json::from_str::<serde_json::Value>(&line) else {
            println!(
                "{}",
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}})
            );
            continue;
        };
        connected |= session.is_some() && request["method"] == "initialize";
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("runner.lock"))?;
        if fs2::FileExt::try_lock_exclusive(&lock).is_err() {
            if let Some(reply) =
                site_runner_lab::mailbox::forward(&dir, &request, session.as_deref())?
            {
                println!("{reply}")
            }
            continue;
        }
        let mut db = rusqlite::Connection::open(dir.join("runner.sqlite"))?;
        engine::init(&db)?;
        if let Some(reply) =
            agent::serve_session(&mut db, &request, mode == "mcp", session.as_deref())
        {
            println!("{reply}")
        }
    }
    Ok(())
}

fn oneshot() -> engine::Result<i32> {
    use site_runner_lab::{catalog, dashboard, runner};
    let mut args = std::env::args().skip(1);
    let mut cmd = String::new();
    let (mut dir, mut target, mut headed) = (None, None, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--user-data" if dir.is_none() => {
                let Some(path) = args
                    .next()
                    .filter(|v| !v.is_empty() && !v.starts_with("--"))
                else {
                    return Ok(2);
                };
                dir = Some(PathBuf::from(path))
            }
            "--headless" | "--headed" if headed.is_none() => headed = Some(arg == "--headed"),
            "--list-sites" | "--list-folders" | "--run-all" | "--run-site" | "--run-folder"
            | "--summary" | "--help" | "--run-due"
                if cmd.is_empty() =>
            {
                if arg == "--run-site" || arg == "--run-folder" {
                    target = args
                        .next()
                        .filter(|v| !v.is_empty() && !v.starts_with("--"));
                    if target.is_none() {
                        return Ok(2);
                    }
                }
                cmd = arg
            }
            _ => return Ok(2),
        }
    }
    if (cmd == "--run-due" && headed == Some(true)) || cmd.is_empty() {
        return Ok(2);
    }
    if cmd == "--help" {
        println!("Site Runner Lab · local simulations only\n--list-sites | --list-folders | --run-all | --run-site ID | --run-folder NAME | --summary | --run-due [--headless|--headed] [--user-data DIR]");
        return Ok(0);
    }
    let root = dir
        .or_else(|| std::env::var_os("SITE_RUNNER_USER_DATA").map(PathBuf::from))
        .or_else(|| dirs::data_dir().map(|p| p.join("com.siterunner.lab")))
        .ok_or("无法获取用户目录")?;
    std::fs::create_dir_all(&root)?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(root.join("runner.lock"))?;
    if fs2::FileExt::try_lock_exclusive(&lock).is_err() {
        return Ok(3);
    }
    let mut db = rusqlite::Connection::open(root.join("runner.sqlite"))?;
    engine::init(&db)?;
    engine::recover(&mut db, runner::now())?;
    let mut sites = catalog::list(&db)?;
    let folders = sites
        .iter()
        .filter(|s| !s.group.is_empty())
        .map(|s| s.group.clone())
        .collect::<std::collections::BTreeSet<_>>();
    match cmd.as_str() {
        "--run-due" => {
            use site_runner_lab::{channels, notify, planner};
            let (config, paused) = channels::startup(&mut db, &root)?;
            let cutoff = runner::now();
            planner::expand(&db, cutoff)?;
            let mut batch = runner::Batch::default();
            let mut attempted = 0;
            let mut failed = 0;
            loop {
                let selected = batch.scheduled(&mut db, cutoff)?;
                if selected.is_empty() {
                    break;
                }
                for id in selected {
                    let state: String =
                        db.query_row("SELECT state FROM jobs WHERE id=?", [id], |r| r.get(0))?;
                    if state == "pending" {
                        return Err("档案占用，等待下一次唤醒".into());
                    }
                    attempted += 1;
                    if state != "done" {
                        failed += 1;
                    }
                }
            }
            drop(batch);
            if !paused {
                notify::drain(&mut db, runner::now(), |m| match &config {
                    None => (200, None),
                    Some(_) if m.channel == "desktop" => channels::desktop(m, || {}),
                    Some(settings) => settings.mobile(m),
                })?;
            }
            let next = dashboard::delay_with_channels(&db, !paused)?;
            println!(
                "{}",
                json!({"attempted":attempted,"failed":failed,"notificationsPaused":paused,"nextCheckSeconds":next})
            );
            return Ok(if failed > 0 || paused { 1 } else { 0 });
        }
        "--summary" => {
            let data = dashboard::snapshot(&db)?;
            println!("{}", json!({"days":data["days"]}));
            return Ok(0);
        }
        "--list-sites" => {
            println!(
                "{}",
                json!({"sites":sites.iter().map(|s|json!({"id":s.id,"name":s.name,"enabled":s.enabled})).collect::<Vec<_>>() })
            );
            return Ok(0);
        }
        "--list-folders" => {
            println!(
                "{}",
                json!({"folders":folders.iter().map(|s|json!({"name":s,"id":s})).collect::<Vec<_>>() })
            );
            return Ok(0);
        }
        "--run-folder" => {
            let group = target.unwrap();
            if !folders.contains(&group) {
                return Ok(2);
            }
            sites.retain(|s| s.group == group && s.enabled)
        }
        "--run-site" => {
            let name = target.unwrap();
            let exact = sites.iter().any(|s| s.id == name);
            sites.retain(|s| if exact { s.id == name } else { s.name == name });
            if sites.len() != 1 {
                println!("{}", json!({"error":"Missing or ambiguous site"}));
                return Ok(2);
            }
        }
        _ => sites.retain(|s| s.enabled),
    }
    let results = catalog::manual_sites(&mut db, &sites, headed.unwrap_or(false))?;
    let names: Vec<_> = sites
        .iter()
        .zip(&results)
        .filter(|(_, r)| r["status"] == "failed")
        .map(|(s, _)| s.name.clone())
        .collect();
    let failed = results.iter().filter(|v| v["status"] == "failed").count();
    let mut notifications = Vec::new();
    if !results.is_empty() {
        use site_runner_lab::{channels, notify};
        let (settings, paused) = channels::startup(&mut db, &root)?;
        if paused {
            notifications.push(json!({"error":"configuration unavailable"}));
        }
        if let Some(config) = settings {
            if let Some(id) =
                notify::manual_report(&db, results.len(), failed, false, runner::now(), &names)?
            {
                notifications = notify::send_manual(&mut db, &config, id)?;
            }
        }
    }
    println!(
        "{}",
        json!({"total":results.len(),"failed":failed,"success":results.len()-failed,"results":results,"notifications":notifications,"stopped":false})
    );
    Ok(i32::from(failed > 0))
}
