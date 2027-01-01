// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! User-scoped release notices, independent of analysis and project data.

use std::fs::{self, OpenOptions};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use semver::Version;
use serde::{Deserialize, Serialize};

/// The release feed. Nightly builds share it: a page has room for the seven
/// that are kept and for more than 20 versioned releases, so nightly builds
/// push none of those out. A larger page nears the decoded response limit.
const RELEASES: &str = "https://api.github.com/repos/vlie-dev/vlie/releases?per_page=30";
const DAY: u64 = 86_400;
/// Bound the decoded release list, including ignored fields such as release notes.
const MAX_RESPONSE_BYTES: u64 = 8 * 1024 * 1024;

/// The private argument used by a detached CLI release worker.
pub const WORKER_ARG: &str = "--release-notice-worker";

/// Whether the environment permits a background release worker.
pub fn environment_enabled() -> bool {
    permitted(|key| std::env::var_os(key).is_some(), || Some(None))
}

/// Port for fetching release-feed JSON bytes without direct network I/O.
pub trait ReleaseTransport: Send + Sync {
    /// Fetch the release-feed payload from `url`, returning `None` on any error.
    fn get_bytes(&self, url: &str, max_bytes: u64) -> Option<Vec<u8>>;
}

/// Port for reading the current Unix timestamp in seconds.
pub trait Clock: Send + Sync {
    /// Seconds elapsed since the Unix epoch.
    fn now_unix_secs(&self) -> Option<u64>;
}

/// Operating-system wall clock adapter for [`Clock`].
#[derive(Copy, Clone, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_unix_secs(&self) -> Option<u64> {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs())
    }
}

/// `ureq`-backed HTTP adapter for [`ReleaseTransport`].
#[derive(Clone, Debug, Default)]
pub struct UreqReleaseTransport {
    proxy: Option<ureq::Proxy>,
}

impl UreqReleaseTransport {
    /// Construct a transport using proxy settings from the process environment.
    pub fn from_env() -> Self {
        Self {
            proxy: ureq::Proxy::try_from_env(),
        }
    }

    /// Construct a transport with an explicit optional proxy.
    pub fn with_proxy(proxy: Option<ureq::Proxy>) -> Self {
        Self { proxy }
    }
}

impl ReleaseTransport for UreqReleaseTransport {
    fn get_bytes(&self, url: &str, max_bytes: u64) -> Option<Vec<u8>> {
        let agent = ureq::Agent::config_builder()
            .proxy(self.proxy.clone())
            .timeout_global(Some(Duration::from_secs(5)))
            .max_redirects(0)
            .user_agent("vlie-release-check")
            .build()
            .new_agent();
        agent
            .get(url)
            .call()
            .ok()?
            .body_mut()
            .with_config()
            .limit(max_bytes)
            .read_to_vec()
            .ok()
    }
}

/// Whether this user's configuration and environment permit a release lookup.
pub fn enabled() -> bool {
    permitted(
        |key| std::env::var_os(key).is_some(),
        || vlie_config::load().ok().map(|config| config.release_check),
    )
}

fn permitted(
    present: impl Fn(&str) -> bool,
    configured: impl FnOnce() -> Option<Option<bool>>,
) -> bool {
    !present("CI")
        && !present("VLIE_NO_RELEASE_CHECK")
        && !present("VLIE_BUNDLED_SERVER")
        && configured().is_some_and(|value| value != Some(false))
}

#[derive(Default, Deserialize, Serialize)]
struct State {
    checked: Option<u64>,
    stable: Option<String>,
    preview: Option<String>,
    notified_stable: Option<String>,
    notified_preview: Option<String>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

fn save(path: &Path, state: &State) -> Option<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent()?).ok()?;
    serde_json::to_writer(&mut file, state).ok()?;
    file.persist(path).ok()?;
    Some(())
}

fn parse_releases(body: &[u8]) -> Option<(Option<String>, Option<String>)> {
    let releases: Vec<Release> = serde_json::from_slice(body).ok()?;
    let mut stable: Option<Version> = None;
    let mut preview: Option<Version> = None;
    for release in releases {
        if release.draft {
            continue;
        }
        let Some(version) = release
            .tag_name
            .strip_prefix('v')
            .and_then(|tag| Version::parse(tag).ok())
        else {
            continue;
        };
        if !version.build.is_empty() {
            continue;
        }
        let valid_preview = matches!(version.pre.as_str(), "pre-alpha" | "alpha" | "beta" | "rc");
        let slot = if release.prerelease && valid_preview {
            &mut preview
        } else if !release.prerelease && version.pre.is_empty() {
            &mut stable
        } else {
            continue;
        };
        if slot.as_ref().is_none_or(|old| &version > old) {
            *slot = Some(version);
        }
    }
    Some((
        stable.map(|v| v.to_string()),
        preview.map(|v| v.to_string()),
    ))
}

fn message(version: &Version, executable: &Path) -> String {
    let tag = format!("v{version}");
    let path = executable.to_string_lossy();
    let command = if path.contains("/.cargo/bin/") || path.contains("\\.cargo\\bin\\") {
        format!(
            "cargo install --locked --git https://github.com/vlie-dev/vlie --tag {tag} vlie vlied"
        )
    } else if path.contains("/Cellar/vlie/")
        || path.contains("/homebrew/bin/")
        || path.contains("/linuxbrew/bin/")
    {
        "brew upgrade vlie".to_owned()
    } else if path.contains("\\scoop\\apps\\vlie\\") {
        "scoop update vlie".to_owned()
    } else if path.contains("\\Microsoft\\WinGet\\") {
        "winget upgrade vlie".to_owned()
    } else if path.contains("/.local/bin/") {
        format!(
            "curl -fsSL https://raw.githubusercontent.com/vlie-dev/vlie/main/install.sh | sh -s -- --version {version}"
        )
    } else if path.contains("\\Programs\\vlie\\") {
        format!(
            "& ([scriptblock]::Create((Invoke-RestMethod https://raw.githubusercontent.com/vlie-dev/vlie/main/install.ps1))) -Version {version}"
        )
    } else {
        format!("Install both binaries from https://github.com/vlie-dev/vlie/releases/tag/{tag}")
    };
    format!(
        "Vlie {version} is available. Changelog: https://github.com/vlie-dev/vlie/releases/tag/{tag}. Upgrade: {command}"
    )
}

fn check(
    dir: &Path,
    lookup: impl FnOnce() -> Option<(Option<String>, Option<String>)>,
    current: &Version,
    executable: &Path,
    now: u64,
    notify: impl FnOnce(String) -> bool,
) -> Option<()> {
    fs::create_dir_all(dir).ok()?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("release-check.lock"))
        .ok()?;
    let mut lock = fd_lock::RwLock::new(lock);
    let _guard = lock.try_write().ok()?;
    let path = dir.join("release-check.json");
    let mut state: State = fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    if state
        .checked
        .is_none_or(|last| now.saturating_sub(last) >= DAY)
    {
        state.checked = Some(now);
        state.stable = None;
        state.preview = None;
        save(&path, &state)?;
        if let Some((stable, preview)) = lookup() {
            state.stable = stable;
            state.preview = preview;
            save(&path, &state)?;
        }
    }
    let (latest, notified) = if current.pre.is_empty() {
        (&state.stable, &mut state.notified_stable)
    } else {
        (&state.preview, &mut state.notified_preview)
    };
    let version = Version::parse(latest.as_deref()?).ok()?;
    if &version > current
        && notified
            .as_deref()
            .and_then(|tag| Version::parse(tag).ok())
            .is_none_or(|old| version > old)
        && notify(message(&version, executable))
    {
        *notified = latest.clone();
        save(&path, &state)?;
    }
    Some(())
}

/// Run a release check against explicit [`ReleaseTransport`] and [`Clock`]
/// ports, storing state under `dir` and delivering any notice to `notify`.
pub fn check_with(
    dir: &Path,
    transport: &dyn ReleaseTransport,
    clock: &dyn Clock,
    current: &Version,
    executable: &Path,
    notify: impl FnOnce(String) -> bool,
) -> Option<()> {
    let now = clock.now_unix_secs()?;
    check(
        dir,
        || {
            let body = transport.get_bytes(RELEASES, MAX_RESPONSE_BYTES)?;
            parse_releases(&body)
        },
        current,
        executable,
        now,
        notify,
    )
}

/// Check for a release and deliver a notice if the receiver accepts it.
/// Call only on a background worker; all errors are silent.
pub fn check_and_notify(notify: impl FnOnce(String) -> bool) {
    if !enabled() {
        return;
    }
    let Some(dir) = vlie_core::user_config_dir() else {
        return;
    };
    let Ok(current) = Version::parse(env!("CARGO_PKG_VERSION")) else {
        return;
    };
    let Ok(executable) = std::env::current_exe() else {
        return;
    };
    let executable = executable.canonicalize().unwrap_or(executable);
    let transport = UreqReleaseTransport::from_env();
    let _ = check_with(
        &dir,
        &transport,
        &SystemClock,
        &current,
        &executable,
        notify,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_notice_opt_outs_are_absolute() {
        for key in ["CI", "VLIE_NO_RELEASE_CHECK", "VLIE_BUNDLED_SERVER"] {
            assert!(!permitted(
                |name| name == key,
                || panic!("environment opt-out must short-circuit")
            ));
        }
        assert!(!permitted(|_| false, || Some(Some(false))));
        assert!(!permitted(|_| false, || None));
        assert!(permitted(|_| false, || Some(None)));
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(vlie_config::USER_CONFIG_FILE_NAME),
            "release_check = false",
        )
        .unwrap();
        assert!(!permitted(
            |_| false,
            || vlie_config::load_in(dir.path())
                .ok()
                .map(|config| config.release_check)
        ));
    }


}
