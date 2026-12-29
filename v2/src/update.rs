// A development bundle cannot consume the Electron updater or silently
// replace itself. Return metadata only, never an executable URL from JSON.
use crate::engine::Result;
use semver::Version;
use serde_json::{json, Value};
use std::time::Duration;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub fn assess(release: &Value) -> Result<Value> {
    let tag = release["tag_name"].as_str().ok_or("版本信息不完整")?;
    let candidate =
        Version::parse(tag.strip_prefix('v').unwrap_or(tag)).map_err(|_| "版本号无效")?;
    let current = Version::parse(VERSION)?;
    let newer = release["draft"] == false
        && release["prerelease"] == false
        && candidate.pre.is_empty()
        && candidate.major == current.major
        && candidate > current;
    Ok(json!({"version":candidate.to_string(),"newer":newer}))
}
pub fn check() -> Result<Value> {
    let client: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    let mut response = client
        .get("https://api.github.com/repos/G-JW/Site-Runner/releases/latest")
        .header("User-Agent", "Site-Runner-Lab")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|_| "无法访问 GitHub 发布信息，请检查网络或稍后再试")?;
    if response.status() != 200 {
        return Err("发布信息不可用".into());
    }
    let release: Value = response
        .body_mut()
        .with_config()
        .limit(2_000_000)
        .read_json()
        .map_err(|_| "发布信息无效")?;
    assess(&release)
}
