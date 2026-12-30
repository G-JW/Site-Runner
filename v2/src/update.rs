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

use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{fs, io::Read, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    payload: String,
    signature: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: String,
    schema: u32,
    version: String,
    artifacts: Vec<Artifact>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Artifact {
    platform: String,
    arch: String,
    name: String,
    size: u64,
    sha256: String,
}

fn pinned_key() -> Result<[u8; 32]> {
    // Keep one source of truth for the public Ed25519 SPKI across 0.4.4 and 2.0.
    let source = include_str!("../../src/shared/update-config.ts");
    let data = source
        .split_once(r"-----BEGIN PUBLIC KEY-----\n")
        .and_then(|(_, v)| v.split_once(r"\n-----END PUBLIC KEY-----"))
        .ok_or("missing pinned key")?
        .0;
    let der = STANDARD.decode(data)?;
    let key = der
        .strip_prefix(&[0x30, 0x2a, 0x30, 5, 6, 3, 0x2b, 0x65, 0x70, 3, 0x21, 0])
        .ok_or("unexpected public key format")?;
    Ok(key.try_into()?)
}

/// Authenticate the exact bytes before parsing any artifact metadata. No path
/// is derived from the envelope and no verified file is launched or unpacked.
pub fn verify_package(path: &Path, package: &Path) -> Result<Value> {
    if !path.symlink_metadata()?.is_file() {
        return Err("regular manifest required".into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?.take(110001).read_to_end(&mut bytes)?;
    if bytes.len() > 110000 {
        return Err("manifest too large".into());
    }
    let platform = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        "linux" => "linux",
        _ => return Err("unsupported system".into()),
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        _ => return Err("unsupported architecture".into()),
    };
    verify_target(&bytes, package, &pinned_key()?, platform, arch)
}

fn verify_target(
    bytes: &[u8],
    package: &Path,
    key: &[u8],
    platform: &str,
    arch: &str,
) -> Result<Value> {
    let env: Envelope = serde_json::from_slice(bytes).map_err(|_| "invalid signed envelope")?;
    if env.payload.len() > 100000 {
        return Err("manifest too large".into());
    }
    let payload = STANDARD.decode(env.payload)?;
    let signature = STANDARD.decode(env.signature)?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(&payload, &signature)
        .map_err(|_| "invalid update signature")?;
    let m: Manifest = serde_json::from_slice(&payload).map_err(|_| "invalid manifest")?;
    let next = Version::parse(&m.version)?;
    let current = Version::parse(VERSION)?;
    if m.format != "site-runner-update"
        || m.schema != 2
        || !next.pre.is_empty()
        || !next.build.is_empty()
        || next.major != current.major
        || next <= current
        || !(1..=8).contains(&m.artifacts.len())
    {
        return Err("unsupported update".into());
    }
    let mut seen = std::collections::HashSet::new();
    let mut target = None;
    for a in &m.artifacts {
        let ext = match a.platform.as_str() {
            "darwin" => "zip",
            "win32" => "exe",
            "linux" => "AppImage",
            _ => return Err("invalid platform".into()),
        };
        if !matches!(a.arch.as_str(), "arm64" | "x64")
            || !seen.insert((&a.platform, &a.arch))
            || a.name
                != format!(
                    "Site-Runner-{}-{}-{}.{}",
                    m.version, a.platform, a.arch, ext
                )
            || !(1..=2_000_000_000).contains(&a.size)
            || a.sha256.len() != 64
            || !a
                .sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err("invalid artifact metadata".into());
        }
        if a.platform == platform && a.arch == arch {
            target = Some(a);
        }
    }
    let a = target.ok_or("missing platform build")?;
    if package.file_name().and_then(|s| s.to_str()) != Some(a.name.as_str())
        || !package.symlink_metadata()?.is_file()
    {
        return Err("wrong artifact".into());
    }
    let file = fs::File::open(package)?;
    if file.metadata()?.len() != a.size {
        return Err("wrong artifact size".into());
    }
    let mut input = file.take(a.size + 1);
    let mut hash = Sha256::new();
    let mut buf = [0; 65536];
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    let actual: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if input.limit() != 1 || actual != a.sha256 {
        return Err("artifact checksum mismatch".into());
    }
    Ok(
        json!({"verified":true,"version":m.version,"platform":platform,"arch":arch,"size":a.size,"installed":false}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::{
        rand::SystemRandom,
        signature::{Ed25519KeyPair, KeyPair},
    };

    #[test]
    fn isolated_signed_bundles_require_correct_platform_version_and_bytes() {
        let pair = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let signer = Ed25519KeyPair::from_pkcs8(pair.as_ref()).unwrap();
        let key = signer.public_key().as_ref();
        let envelope = |v: &Value| {
            let data = serde_json::to_vec(v).unwrap();
            serde_json::to_vec(&json!({"payload":STANDARD.encode(&data),"signature":STANDARD.encode(signer.sign(&data))})).unwrap()
        };
        let root = std::env::temp_dir().join(format!("runner-update-test-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        for (platform, arch, ext) in [
            ("linux", "x64", "AppImage"),
            ("darwin", "arm64", "zip"),
            ("win32", "x64", "exe"),
        ] {
            let name = format!("Site-Runner-2.0.0-{platform}-{arch}.{ext}");
            let path = root.join(&name);
            fs::write(&path, b"abc").unwrap();
            let item = json!({"name":name,"platform":platform,"arch":arch,"size":3,
                "sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"});
            let manifest = json!({"format":"site-runner-update","schema":2,"version":"2.0.0","artifacts":[item]});
            let signed = envelope(&manifest);
            let check = |bytes: &[u8]| verify_target(bytes, &path, key, platform, arch);
            assert_eq!(check(&signed).unwrap()["installed"], false);
            assert!(verify_target(&signed, &path, &pinned_key().unwrap(), platform, arch).is_err());
            assert!(verify_target(&signed, &path, key, platform, "other").is_err());
            for (field, invalid) in [
                ("schema", json!(1)),
                ("version", json!("0.4.4")),
                ("version", json!("2.0.0-rc.1")),
                ("artifacts", json!([item, item])),
            ] {
                let mut v = manifest.clone();
                v[field] = invalid;
                assert!(check(&envelope(&v)).is_err());
            }
            fs::write(&path, b"abd").unwrap();
            assert!(check(&signed).is_err());
            fs::write(&path, b"abcd").unwrap();
            assert!(check(&signed).is_err());
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(root).unwrap();
    }
}
