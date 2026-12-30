use crate::{
    engine::Result,
    notify::{self, Endpoint, Message},
};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use url::Url;
#[derive(Default, Deserialize, Serialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum WebhookFormat {
    Legacy,
    #[default]
    V2,
}

#[derive(Default, Deserialize, Serialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub desktop: bool,
    pub scheduled: Option<bool>,
    pub daily: Option<bool>,
    pub alerts: Option<bool>,
    pub ntfy_manual: Option<String>,
    pub webhook_manual: Option<String>,
    pub ntfy_url: String,
    pub topic: String,
    pub token: String,
    pub webhook: String,
    pub webhook_format: WebhookFormat,
    pub webhook_site_names: bool,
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
                let endpoint = match self.webhook_format {
                    WebhookFormat::Legacy => {
                        Endpoint::LegacyWebhook(&self.webhook, self.webhook_site_names)
                    }
                    WebhookFormat::V2 => Endpoint::Webhook(&self.webhook),
                };
                notify::post(m, endpoint, None)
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
    if c.webhook_site_names && (c.webhook_format != WebhookFormat::Legacy || c.webhook.is_empty()) {
        return Err("site names require a legacy webhook".into());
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
    tx.execute_batch("UPDATE channels SET enabled=0;DELETE FROM manual_policy;DELETE FROM preferences WHERE name IN ('scheduled_off','legacy_site_names','daily_off','alerts_off')")?;
    for (key, flag) in [("daily_off", c.daily), ("alerts_off", c.alerts)] {
        if flag == Some(false) {
            tx.execute("INSERT INTO preferences VALUES(?,'true')", [key])?;
        }
    }
    if c.webhook_site_names {
        tx.execute(
            "INSERT INTO preferences VALUES('legacy_site_names','true')",
            [],
        )?;
    }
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
        (
            "webhook",
            match c.webhook_format {
                WebhookFormat::Legacy if c.webhook_site_names => {
                    format!("legacy-names|{}", c.webhook)
                }
                WebhookFormat::Legacy => format!("legacy|{}", c.webhook),
                WebhookFormat::V2 => c.webhook.clone(),
            },
            !c.webhook.is_empty(),
        ),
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
            db.execute_batch("DELETE FROM manual_policy;DELETE FROM preferences WHERE name IN ('scheduled_off','legacy_site_names','daily_off','alerts_off');UPDATE channels SET enabled=0; INSERT OR REPLACE INTO channels VALUES('desktop','desktop',1,1),('mobile','mock',1,1);")?;
            Ok((None, false))
        }
        Ok(Some(config)) if configure(db, &config).is_ok() => Ok((Some(config), false)),
        _ => Ok((None, true)),
    }
}

// The webview sees presence flags only. Replacing a destination never reuses
// a credential that belonged to the old one.
pub fn summary(c: &Settings) -> serde_json::Value {
    serde_json::json!({"desktop":c.desktop,"ntfy":!c.ntfy_url.is_empty(),"webhook":!c.webhook.is_empty(),"alerts":c.scheduled!=Some(false)&&c.alerts!=Some(false),"daily":c.scheduled!=Some(false)&&c.daily!=Some(false)})
}
pub fn save(
    db: &mut Connection,
    dir: &Path,
    previous: Option<&Settings>,
    v: &serde_json::Value,
) -> Result<Settings> {
    use std::io::Write;
    if serde_json::to_value(Settings::load(dir)?)? != serde_json::to_value(previous)? {
        return Err("本地配置已变更，请重启后再编辑".into());
    }
    let mut c = previous.cloned().unwrap_or_default();
    c.desktop = v["desktop"].as_bool().ok_or("缺少桌面开关")?;
    c.daily = Some(v["daily"].as_bool().ok_or("缺少日报开关")?);
    c.alerts = Some(v["alerts"].as_bool().ok_or("缺少异常开关")?);
    c.scheduled = Some(true);
    for key in ["ntfy", "webhook"] {
        let new = &v[key];
        match new["change"].as_str() {
            Some("keep") => continue,
            Some("off") | Some("replace") => {
                let replace = new["change"] == "replace";
                let url = if replace {
                    new["url"]
                        .as_str()
                        .filter(|u| !u.is_empty())
                        .ok_or("请填写 HTTPS 地址")?
                } else {
                    ""
                };
                if key == "ntfy" {
                    c.ntfy_url = url.into();
                    c.topic = if replace {
                        new["topic"].as_str().unwrap_or_default().into()
                    } else {
                        String::new()
                    };
                    c.token = if replace {
                        new["token"].as_str().unwrap_or_default().into()
                    } else {
                        String::new()
                    };
                    c.ntfy_manual = None;
                } else {
                    c.webhook = url.into();
                    c.webhook_format = WebhookFormat::V2;
                    c.webhook_site_names = false;
                    c.webhook_manual = None;
                }
            }
            _ => return Err("未知渠道操作".into()),
        }
    }
    validate_settings(&c)?;
    let bytes = serde_json::to_vec_pretty(&c)?;
    if bytes.len() > 16384 {
        return Err("通知配置过长".into());
    }
    let nonce: String = db.query_row("SELECT hex(randomblob(12))", [], |r| r.get(0))?;
    let tmp = dir.join(format!(".channels-{nonce}"));
    let mut opts = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.create_new(true).write(true).open(&tmp)?;
    let result = (|| -> Result<()> {
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, dir.join("channels.private.json"))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result?;
    configure(db, &c).map_err(|_| "配置已保存，请重启以重新加载")?;
    Ok(c)
}
