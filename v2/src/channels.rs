use crate::{
    engine::Result,
    notify::{self, Endpoint, Message},
};
use rusqlite::{params, Connection};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::Path;
use url::Url;
#[derive(Default, Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub desktop: bool,
    pub scheduled: Option<bool>,
    pub ntfy_manual: Option<String>,
    pub webhook_manual: Option<String>,
    pub ntfy_url: String,
    pub topic: String,
    pub token: String,
    pub webhook: String,
}
impl Settings {
    pub fn load(dir: &Path) -> Result<Option<Self>> {
        let file = dir.join("channels.private.json");
        if !file.try_exists()? {
            return Ok(None);
        }
        let info = file.symlink_metadata()?;
        if !info.is_file() || info.len() > 16384 {
            return Err("通知配置无效".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if info.permissions().mode() & 0o077 != 0 {
                return Err("请将通知配置文件权限改为 600".into());
            }
        }
        let settings =
            serde_json::from_slice(&std::fs::read(file)?).map_err(|_| "通知配置格式错误")?;
        Ok(Some(settings))
    }
    pub fn mobile(&self, m: &Message) -> (u16, Option<i64>) {
        match m.channel.as_str() {
            "ntfy" if !self.ntfy_url.is_empty() => notify::post(
                m,
                Endpoint::Ntfy {
                    root: &self.ntfy_url,
                    topic: &self.topic,
                },
                (!self.token.is_empty()).then_some(&self.token),
            ),
            "webhook" if !self.webhook.is_empty() => {
                notify::post(m, Endpoint::Webhook(&self.webhook), None)
            }
            _ => (400, None),
        }
    }
}
fn validate(s: &str) -> Result<()> {
    let url = Url::parse(s).map_err(|_| "地址无效")?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || url.password().is_some()
        || !url.username().is_empty()
        || url.fragment().is_some()
    {
        return Err("渠道需要 HTTPS 地址".into());
    }
    Ok(())
}
pub(crate) fn validate_settings(c: &Settings) -> Result<()> {
    for policy in [&c.ntfy_manual, &c.webhook_manual].into_iter().flatten() {
        if !matches!(policy.as_str(), "normal" | "alert" | "all") {
            return Err("invalid manual policy".into());
        }
    }
    if !c.ntfy_url.is_empty() {
        validate(&c.ntfy_url)?;
        if c.ntfy_url.contains('?')
            || c.topic.is_empty()
            || c.topic.len() > 64
            || !c
                .topic
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err("ntfy 根地址或主题无效".into());
        }
    }
    if !c.webhook.is_empty() {
        validate(&c.webhook)?
    }
    if c.token.chars().any(char::is_control) {
        return Err("渠道认证字段无效".into());
    }
    Ok(())
}
pub fn configure(db: &mut Connection, c: &Settings) -> Result<()> {
    validate_settings(c)?;
    let tx = db.transaction()?;
    tx.execute_batch("UPDATE channels SET enabled=0;DELETE FROM manual_policy;DELETE FROM preferences WHERE name='scheduled_off'")?;
    if c.scheduled == Some(false) {
        tx.execute("INSERT INTO preferences VALUES('scheduled_off','true')", [])?;
    }
    for (id, policy) in [("ntfy", &c.ntfy_manual), ("webhook", &c.webhook_manual)] {
        if let Some(policy) = policy {
            tx.execute("INSERT INTO manual_policy VALUES(?,?)", params![id, policy])?;
        }
    }
    for (id, target, on) in [
        ("desktop", "desktop".to_string(), c.desktop),
        (
            "ntfy",
            format!("{}|{}", c.ntfy_url, c.topic),
            !c.ntfy_url.is_empty(),
        ),
        ("webhook", c.webhook.clone(), !c.webhook.is_empty()),
    ] {
        let revision = i64::from_be_bytes(Sha256::digest(target.as_bytes())[..8].try_into()?);
        tx.execute(
            "INSERT OR REPLACE INTO channels VALUES(?1,?1,?2,?3)",
            params![id, revision, on],
        )?;
    }
    tx.execute("UPDATE deliveries SET state='cancelled' WHERE state='pending' AND NOT EXISTS(SELECT 1 FROM channels WHERE enabled AND id=deliveries.channel AND revision=deliveries.revision)",[])?;
    tx.commit()?;
    Ok(())
}

pub fn desktop(m: &Message, open: impl Fn() + Send + 'static) -> (u16, Option<i64>) {
    let title = m.title.clone();
    let body = m.body.clone();
    #[cfg(target_os = "macos")]
    {
        std::thread::spawn(move || {
            use mac_notification_sys::{Notification, NotificationResponse};
            if let Ok(NotificationResponse::Click) = Notification::new()
                .title(&title)
                .message(&body)
                .wait_for_click(true)
                .send()
            {
                open()
            }
        });
        (202, None)
    }
    #[cfg(target_os = "linux")]
    {
        match notify_rust::Notification::new()
            .summary(&title)
            .body(&body)
            .action("default", "打开")
            .show()
        {
            Ok(handle) => {
                std::thread::spawn(move || {
                    handle.wait_for_action(|a| {
                        if a == "default" {
                            open()
                        }
                    })
                });
                (202, None)
            }
            Err(_) => (400, None),
        }
    }
    #[cfg(windows)]
    {
        let sent = tauri_winrt_notification::Toast::new("com.siterunner.lab")
            .title(&title)
            .text1(&body)
            .on_activated(move |_| {
                open();
                Ok(())
            })
            .show();
        (if sent.is_ok() { 202 } else { 400 }, None)
    }
}

// Preserve the previous queue and target revisions until the configuration is repaired.
pub fn startup(db: &mut Connection, dir: &Path) -> Result<(Option<Settings>, bool)> {
    match Settings::load(dir) {
        Ok(None) => {
            db.execute_batch("DELETE FROM manual_policy;DELETE FROM preferences WHERE name='scheduled_off';UPDATE channels SET enabled=0; INSERT OR REPLACE INTO channels VALUES('desktop','desktop',1,1),('mobile','mock',1,1);")?;
            Ok((None, false))
        }
        Ok(Some(config)) if configure(db, &config).is_ok() => Ok((Some(config), false)),
        _ => Ok((None, true)),
    }
}
