//! Finds, verifies and installs new releases.
//!
//! Each release has a small manifest with its version and the checksum of the
//! program, signed with a key that only the release workflow has. Signing the
//! version too means an old release cannot be passed off as a new one.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use ring::digest::{SHA256, digest};
use ring::signature::{ED25519, UnparsedPublicKey};
use ureq::tls::{TlsConfig, TlsProvider};

const RELEASES: &str = match option_env!("PULSAR_RELEASES_URL") {
    Some(url) => url,
    None => "https://github.com/wolfedme/pulsar-battery-icon/releases",
};
/// The public half of the release key, in hex. Set by the release workflow, so
/// builds from source have no updater.
const KEY: Option<&str> = option_env!("PULSAR_RELEASE_KEY");

const HEADER: &str = "pulsar-battery-icon release";
const MAX_MANIFEST: u64 = 4 * 1024;
const MAX_PROGRAM: u64 = 32 * 1024 * 1024;

type Result<T> = std::result::Result<T, String>;
type Version = (u32, u32, u32);

pub const fn is_available() -> bool {
    KEY.is_some()
}

#[derive(Debug, Eq, PartialEq)]
struct Release {
    version: String,
    sha256: Vec<u8>,
}

/// The version of the latest release, if it is newer than this program.
pub fn newer_version() -> Result<Option<String>> {
    Ok(newer_release(&download)?.map(|r| r.version))
}

/// Replaces `program` with the latest release, and returns its version.
pub fn update(program: &Path) -> Result<Option<String>> {
    let Some(release) = newer_release(&download)? else {
        return Ok(None);
    };
    let bytes = program_of(&release, &download)?;
    replace(program, &bytes, &release.version)?;
    Ok(Some(release.version))
}

type Download<'a> = &'a dyn Fn(&str, u64) -> Result<Vec<u8>>;

fn newer_release(download: Download) -> Result<Option<Release>> {
    let key = KEY.and_then(from_hex).ok_or("this build has no updater")?;
    let manifest = download("latest/download/release.txt", MAX_MANIFEST)?;
    let signature = download("latest/download/release.txt.sig", MAX_MANIFEST)?;
    let release = verify(&manifest, &signature, &key)?;
    let current = env!("CARGO_PKG_VERSION");
    Ok((parse_version(&release.version) > parse_version(current)).then_some(release))
}

fn verify(manifest: &[u8], signature: &[u8], key: &[u8]) -> Result<Release> {
    UnparsedPublicKey::new(&ED25519, key)
        .verify(manifest, signature)
        .map_err(|_| "the release is not signed with the right key")?;
    parse_manifest(manifest).ok_or_else(|| "the release manifest is malformed".into())
}

fn parse_manifest(manifest: &[u8]) -> Option<Release> {
    let mut lines = std::str::from_utf8(manifest).ok()?.lines();
    if lines.next()? != HEADER {
        return None;
    }
    let version = lines.next()?.strip_prefix("version ")?;
    parse_version(version)?;
    let sha256 = from_hex(lines.next()?.strip_prefix("sha256 ")?)?;
    Some(Release {
        version: version.into(),
        sha256,
    })
}

fn program_of(release: &Release, download: Download) -> Result<Vec<u8>> {
    let path = format!("download/v{}/pulsar-battery", release.version);
    let bytes = download(&path, MAX_PROGRAM)?;
    if digest(&SHA256, &bytes).as_ref() != release.sha256 {
        return Err("the downloaded program does not match its checksum".into());
    }
    Ok(bytes)
}

fn replace(program: &Path, bytes: &[u8], version: &str) -> Result<()> {
    let new = program.with_extension("new");
    let result = try_replace(program, &new, bytes, version);
    if result.is_err() {
        let _ = fs::remove_file(&new);
    }
    result
}

fn try_replace(program: &Path, new: &Path, bytes: &[u8], version: &str) -> Result<()> {
    let write = || -> io::Result<()> {
        fs::write(new, bytes)?;
        fs::set_permissions(new, fs::Permissions::from_mode(0o755))?;
        fs::File::open(new)?.sync_all()
    };
    write().map_err(|e| format!("cannot write {}: {e}", new.display()))?;
    // A program that does not run here must not replace one that does.
    let output = Command::new(new)
        .arg("--version")
        .output()
        .map_err(|e| format!("the new version does not start: {e}"))?;
    if output.stdout.trim_ascii() != version.as_bytes() {
        return Err("the new version does not run correctly".into());
    }
    fs::rename(new, program).map_err(|e| format!("cannot replace {}: {e}", program.display()))
}

// Deprecated for lacking post-quantum key exchange, which protects secrets. Here
// everything is public. The alternative needs CMake and a much larger C library.
#[expect(deprecated)]
fn download(path: &str, limit: u64) -> Result<Vec<u8>> {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(RELEASES.starts_with("https://"))
        .timeout_global(Some(Duration::from_secs(60)))
        .user_agent("pulsar-battery")
        .build()
        .into();
    agent
        .get(format!("{RELEASES}/{path}"))
        .call()
        .and_then(|mut r| r.body_mut().with_config().limit(limit).read_to_vec())
        .map_err(|e| format!("cannot download {path}: {e}"))
}

fn parse_version(version: &str) -> Option<Version> {
    let mut parts = version.split('.').map(|p| p.parse().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

fn from_hex(hex: &str) -> Option<Vec<u8>> {
    let digits: Option<Vec<u8>> = hex
        .chars()
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect();
    let digits = digits.filter(|d| d.len() == 64)?;
    Some(digits.chunks(2).map(|d| d[0] << 4 | d[1]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    fn key() -> Ed25519KeyPair {
        let document = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        Ed25519KeyPair::from_pkcs8(document.as_ref()).unwrap()
    }

    fn manifest(version: &str) -> String {
        format!("{HEADER}\nversion {version}\nsha256 {}\n", "ab".repeat(32))
    }

    #[test]
    fn accepts_a_signed_manifest() {
        let key = key();
        let m = manifest("1.2.3");
        let release = verify(
            m.as_bytes(),
            key.sign(m.as_bytes()).as_ref(),
            key.public_key().as_ref(),
        )
        .unwrap();
        assert_eq!(release.version, "1.2.3");
        assert_eq!(release.sha256, [0xab; 32]);
    }

    #[test]
    fn rejects_other_keys_and_changed_manifests() {
        let (ours, theirs) = (key(), key());
        let m = manifest("1.2.3");
        let signature = theirs.sign(m.as_bytes());
        assert!(verify(m.as_bytes(), signature.as_ref(), ours.public_key().as_ref()).is_err());
        let signature = ours.sign(m.as_bytes());
        let changed = manifest("9.9.9");
        assert!(
            verify(
                changed.as_bytes(),
                signature.as_ref(),
                ours.public_key().as_ref()
            )
            .is_err()
        );
    }

    #[test]
    fn rejects_malformed_manifests() {
        assert!(parse_manifest(manifest("1.2.3").as_bytes()).is_some());
        assert!(parse_manifest(manifest("../../x").as_bytes()).is_none());
        assert!(parse_manifest(b"").is_none());
        assert!(
            parse_manifest(format!("{HEADER}\nversion 1.2.3\nsha256 abcd\n").as_bytes()).is_none()
        );
    }

    #[test]
    fn rejects_a_program_with_another_checksum() {
        let release = parse_manifest(manifest("1.2.3").as_bytes()).unwrap();
        assert!(program_of(&release, &|_, _| Ok(b"something else".to_vec())).is_err());
    }

    #[test]
    fn compares_versions_as_numbers() {
        assert!(parse_version("0.10.0") > parse_version("0.9.9"));
        assert_eq!(parse_version("1.2"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
        assert_eq!(parse_version("1.2.x"), None);
    }

    #[test]
    fn keeps_the_old_program_if_the_new_one_does_not_run() {
        let dir =
            std::env::temp_dir().join(format!("pulsar-battery-update-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let program = dir.join("pulsar-battery");
        fs::write(&program, "old").unwrap();
        assert!(replace(&program, b"#!/bin/sh\necho 1.0.0\n", "2.0.0").is_err());
        assert_eq!(fs::read(&program).unwrap(), b"old");
        assert!(!program.with_extension("new").exists());
        replace(&program, b"#!/bin/sh\necho 2.0.0\n", "2.0.0").unwrap();
        assert!(fs::read(&program).unwrap().ends_with(b"echo 2.0.0\n"));
        fs::remove_dir_all(dir).unwrap();
    }
}
