// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! User-scoped release notices, independent of analysis and project data.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use semver::Version;
use serde::{Deserialize, Serialize};
use vlie_config::{ConfigSource, FileConfigSource};

/// The release feed. Nightly builds share it: a page has room for the seven
/// that are kept and for more than 20 versioned releases, so nightly builds
/// push none of those out. A larger page nears the decoded response limit.
const RELEASES: &str = "https://api.github.com/repos/vlie-dev/vlie/releases?per_page=30";
const DAY: u64 = 86_400;
/// Bound the decoded release list, including ignored fields such as release notes.
const MAX_RESPONSE_BYTES: u64 = 8 * 1024 * 1024;

/// The private argument used by a detached CLI release worker.
pub const WORKER_ARG: &str = "--release-notice-worker";

/// Whether the environment `var` reads permits a background release worker.
pub fn environment_enabled(var: impl Fn(&str) -> Option<OsString>) -> bool {
    ["CI", "VLIE_NO_RELEASE_CHECK", "VLIE_BUNDLED_SERVER"]
        .iter()
        .all(|key| var(key).is_none())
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
#[derive(Clone, Debug)]
pub struct UreqReleaseTransport {
    proxy: Option<ureq::Proxy>,
}

impl UreqReleaseTransport {
    /// Construct a transport that connects through `proxy`, or directly.
    pub fn new(proxy: Option<ureq::Proxy>) -> Self {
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

/// Whether the environment `var` reads, and the user configuration it leads
/// to, permit a release lookup.
pub fn enabled(var: impl Fn(&str) -> Option<OsString>) -> bool {
    enabled_from(var, &FileConfigSource)
}

/// Determine eligibility from the supplied environment and user
/// configuration source. An environment opt-out avoids even reading
/// configuration.
pub fn enabled_from(var: impl Fn(&str) -> Option<OsString>, source: &dyn ConfigSource) -> bool {
    environment_enabled(&var)
        && vlie_config::load_from(var, source)
            .is_ok_and(|config| config.release_check != Some(false))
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

/// A state session held exclusively for a complete release check.
pub trait ReleaseStateSession {
    /// Read the last published state, or `None` if missing or unreadable.
    fn read(&self) -> Option<Vec<u8>>;

    /// Atomically replace the published state. Failure leaves the previous
    /// publication in place and returns `None`.
    fn replace(&mut self, bytes: &[u8]) -> Option<()>;
}

/// Port that grants exclusive, nonblocking access to a user's release state.
pub trait ReleaseStateStore {
    /// Run `check` under the lock for its whole duration. Return `None`
    /// without running it if the store cannot be opened or is already held.
    fn with_lock<R>(&self, check: impl FnOnce(&mut dyn ReleaseStateSession) -> R) -> Option<R>;
}

/// Stores release state and the advisory lock in a user configuration
/// directory on disk.
pub struct FileReleaseStateStore<'a> {
    dir: &'a Path,
}

impl<'a> FileReleaseStateStore<'a> {
    /// Open state under `dir` when a check first acquires its lock.
    pub fn new(dir: &'a Path) -> Self {
        Self { dir }
    }
}

impl ReleaseStateStore for FileReleaseStateStore<'_> {
    fn with_lock<R>(&self, check: impl FnOnce(&mut dyn ReleaseStateSession) -> R) -> Option<R> {
        fs::create_dir_all(self.dir).ok()?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.dir.join("release-check.lock"))
            .ok()?;
        let mut lock = fd_lock::RwLock::new(lock);
        let _guard = lock.try_write().ok()?;
        Some(check(&mut FileReleaseState {
            path: self.dir.join("release-check.json"),
        }))
    }
}

struct FileReleaseState {
    path: PathBuf,
}

impl ReleaseStateSession for FileReleaseState {
    fn read(&self) -> Option<Vec<u8>> {
        fs::read(&self.path).ok()
    }

    fn replace(&mut self, bytes: &[u8]) -> Option<()> {
        let mut file = tempfile::NamedTempFile::new_in(self.path.parent()?).ok()?;
        file.write_all(bytes).ok()?;
        file.persist(&self.path).ok()?;
        Some(())
    }
}

fn save(session: &mut dyn ReleaseStateSession, state: &State) -> Option<()> {
    session.replace(&serde_json::to_vec(state).ok()?)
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
        || path.contains("/.linuxbrew/bin/")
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

/// Run a release check against explicit [`ReleaseTransport`] and [`Clock`]
/// ports, storing state under `dir` and delivering any notice to `notify`.
///
/// Returns `None` when a failure ends the check early or no release of the
/// channel is known.
pub fn check_with(
    dir: &Path,
    transport: &dyn ReleaseTransport,
    clock: &dyn Clock,
    current: &Version,
    executable: &Path,
    notify: impl FnOnce(String) -> bool,
) -> Option<()> {
    check_with_store(
        &FileReleaseStateStore::new(dir),
        transport,
        clock,
        current,
        executable,
        notify,
    )
}

/// Run the release policy through explicit storage, transport and clock
/// ports. Persist each state transition before proceeding to the next;
/// the exclusive session spans the lookup and any notice delivery.
///
/// Returns `None` on failure or if the channel has no known release.
pub fn check_with_store(
    store: &impl ReleaseStateStore,
    transport: &dyn ReleaseTransport,
    clock: &dyn Clock,
    current: &Version,
    executable: &Path,
    notify: impl FnOnce(String) -> bool,
) -> Option<()> {
    let now = clock.now_unix_secs()?;
    store.with_lock(|session| check_locked(session, transport, now, current, executable, notify))?
}

fn check_locked(
    session: &mut dyn ReleaseStateSession,
    transport: &dyn ReleaseTransport,
    now: u64,
    current: &Version,
    executable: &Path,
    notify: impl FnOnce(String) -> bool,
) -> Option<()> {
    let mut state: State = session
        .read()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    // A check that lies ahead of the clock was recorded before the clock was
    // put right, and says nothing about the last day.
    if state
        .checked
        .and_then(|last| now.checked_sub(last))
        .is_none_or(|age| age >= DAY)
    {
        state.checked = Some(now);
        state.stable = None;
        state.preview = None;
        save(session, &state)?;
        let found = transport
            .get_bytes(RELEASES, MAX_RESPONSE_BYTES)
            .and_then(|body| parse_releases(&body));
        if let Some((stable, preview)) = found {
            state.stable = stable;
            state.preview = preview;
            save(session, &state)?;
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
        save(session, &state)?;
    }
    Some(())
}

/// Check for a release and deliver a notice if the receiver accepts it.
/// Call only on a background worker; all errors are silent.
pub fn check_and_notify(notify: impl FnOnce(String) -> bool) {
    if !enabled(|key| std::env::var_os(key)) {
        return;
    }
    let (Some(dir), Ok(executable)) = (vlie_core::user_config_dir(), std::env::current_exe())
    else {
        return;
    };
    let current = Version::parse(env!("CARGO_PKG_VERSION"))
        .expect("invariant: Cargo refuses a package version that isn't semantic");
    let executable = executable.canonicalize().unwrap_or(executable);
    let transport = UreqReleaseTransport::new(ureq::Proxy::try_from_env());
    let _ = check_with(
        &dir,
        &transport,
        &SystemClock,
        &current,
        &executable,
        notify,
    );
}
