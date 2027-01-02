// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Host-level multi-agent resource broker.
//!
//! Multiple parallel agents (including sibling Linux Docker containers sharing
//! a bind-mounted `VLIE_AGENT_SLOTS_DIR`) running Cargo builds and test suites
//! on one host contend for CPU cores, memory bandwidth, and linker RAM. This
//! module uses OS-enforced advisory file locks (`File::lock` /
//! `File::try_lock`) on container-unique lease files so crashed processes or
//! containers automatically release their leases with zero stale state and no
//! PID-namespace collisions:
//!
//! - [`AgentBudget`] holds an exclusive lease for the current `xtask verify`
//!   process, counts how many agents are currently active, and derives a fair
//!   CPU share (`CARGO_BUILD_JOBS` / `--test-threads`).
//! - [`BuildSlotGuard`] caps how many heavy compile/link/clippy/doc steps run
//!   simultaneously across all agents on the host.

use std::collections::hash_map::DefaultHasher;
use std::ffi::OsString;
use std::fs::{self, File};
use std::hash::{Hash, Hasher};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};

use crate::filesystem::{OsFiles, effects::FileSystem};
use crate::locks::{LockAccess, LockError, LockMode, LockPort, LockState, OsLocks};

/// Process-local monotonic sequence number so multiple leases acquired within
/// the same process and nanosecond still get distinct lock filenames.
static LEASE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Minimum parallel jobs handed to any single agent so Cargo still pipelines
/// compilation and test execution.
const MIN_JOBS: usize = 2;

/// Cores reserved for the OS, editor, and non-Cargo agent work when computing
/// fair-share parallelism on multi-core hosts.
const HEADROOM_CORES: usize = 2;

/// First sleep between build-slot poll rounds when every slot is busy.
const POLL_BACKOFF_MIN: Duration = Duration::from_millis(50);

/// Cap on the exponential build-slot poll sleep, before jitter.
const POLL_BACKOFF_MAX: Duration = Duration::from_millis(350);

/// Upper bound of the per-lease jitter added to each poll sleep.
const POLL_JITTER_MAX: Duration = Duration::from_millis(50);

/// Configuration of one verification invocation before acquiring its lease.
pub struct AgentConfig {
    /// Directory shared by coordinating agents.
    pub directory: PathBuf,
    /// Number of logical CPUs available on the host.
    pub total_cpus: usize,
    /// Optional explicit number of concurrent jobs.
    pub jobs_override: Option<usize>,
    /// Optional explicit number of host-wide build slots.
    pub max_builds_override: Option<usize>,
}

impl AgentConfig {
    /// Resolves resource overrides from an explicit environment source.
    /// A command-line jobs override takes precedence over the environment.
    pub fn from_environment(
        total_cpus: usize,
        jobs_override: Option<usize>,
        temp: &Path,
        mut variable: impl FnMut(&str) -> Option<OsString>,
    ) -> Result<Self> {
        let directory = variable("VLIE_AGENT_SLOTS_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| temp.join("vlie-agent-slots"));
        let mut count = |name| {
            variable(name)
                .map(|value| parse_count(name, &value.to_string_lossy()))
                .transpose()
        };
        let max_builds_override = count("VLIE_MAX_CONCURRENT_BUILDS")?;
        let jobs_env = count("VLIE_VERIFY_JOBS")?;
        Ok(Self {
            directory,
            total_cpus,
            jobs_override: jobs_override.or(jobs_env),
            max_builds_override,
        })
    }
}

/// Unique identity of the lease before its filename is published.
pub struct LeaseIdentity(String);

impl LeaseIdentity {
    /// Builds an identity from host, process and monotonic sequence inputs.
    /// Host characters that cannot be used in a lease filename are removed.
    pub fn new(host: &str, pid: u32, nanos: u128, sequence: u64) -> Self {
        let clean_host: String = host
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(32)
            .collect();
        let host = if clean_host.is_empty() {
            "host"
        } else {
            &clean_host
        };
        Self(format!("{host}-{pid}-{nanos}-{sequence}"))
    }

    fn current() -> Self {
        let host = std::env::var("HOSTNAME")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| fs::read_to_string("/etc/hostname").ok())
            .unwrap_or_else(|| "host".to_owned());
        Self::new(
            &host,
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.as_nanos()),
            LEASE_SEQ.fetch_add(1, Ordering::Relaxed),
        )
    }
}

/// Active resource lease for one `xtask verify` invocation.
pub struct AgentBudget<F: FileSystem = OsFiles, L: LockPort = OsLocks> {
    files: F,
    locks: L,
    dir: PathBuf,
    lease_path: PathBuf,
    _lease_file: L::Guard,
    /// Number of active agents holding leases (at least 1, including self).
    pub active_agents: usize,
    /// Host logical CPU count.
    pub total_cpus: usize,
    /// Fair-share job budget for Cargo and test runners.
    pub jobs: usize,
    /// Maximum heavy compile/link steps allowed concurrently on the host.
    pub max_concurrent_builds: usize,
}

impl AgentBudget {
    /// Acquire an agent lease in the configured slots directory and compute
    /// the fair-share budget.
    pub fn acquire(jobs_override: Option<usize>) -> Result<Self> {
        let total_cpus = std::thread::available_parallelism()
            .map(std::num::NonZeroUsize::get)
            .unwrap_or(4);
        let config = AgentConfig::from_environment(
            total_cpus,
            jobs_override,
            &std::env::temp_dir(),
            |name| std::env::var_os(name),
        )?;
        Self::acquire_with(OsFiles, OsLocks, config, LeaseIdentity::current())
    }

    /// Acquire an agent lease inside an explicit directory.
    pub fn acquire_in(
        dir: &Path,
        total_cpus: usize,
        jobs_override: Option<usize>,
        max_builds_override: Option<usize>,
    ) -> Result<Self> {
        let config = AgentConfig {
            directory: dir.to_path_buf(),
            total_cpus,
            jobs_override,
            max_builds_override,
        };
        Self::acquire_with(OsFiles, OsLocks, config, LeaseIdentity::current())
    }
}

impl<F: FileSystem, L: LockPort> AgentBudget<F, L> {
    /// Acquires an agent lease through explicit filesystem and lock ports.
    /// The reserved name is locked before publication, and a failed
    /// publication discards the temporary name before returning an error.
    pub fn acquire_with(
        mut files: F,
        locks: L,
        config: AgentConfig,
        identity: LeaseIdentity,
    ) -> Result<Self> {
        let dir = config.directory;
        files
            .create_dir_all(&dir)
            .with_context(|| format!("creating agent slots directory {}", dir.display()))?;
        let mut name = identity.0;
        name.push_str(".lock");
        let unpublished = dir.join(format!("new-{name}"));
        name.insert_str(0, "agent-");
        let lease_path = dir.join(name);
        let state = match locks.acquire(&unpublished, LockAccess::New, LockMode::Wait) {
            Ok(state) => state,
            Err(error) => {
                if matches!(error, LockError::Acquire(_)) {
                    let _ = files.remove_file(&unpublished);
                }
                return Err(error.at(&unpublished));
            }
        };
        let LockState::Held(lease_file) = state else {
            bail!("could not reserve agent lease {}", unpublished.display());
        };
        if let Err(error) = files.rename(&unpublished, &lease_path) {
            drop(lease_file);
            let _ = files.remove_file(&unpublished);
            return Err(error)
                .with_context(|| format!("creating agent lease {}", lease_path.display()));
        }
        let active_agents = count_active_agents(&mut files, &locks, &dir, &lease_path);
        let budget = ResourceBudget::for_host(
            config.total_cpus,
            active_agents,
            config.jobs_override,
            config.max_builds_override,
        );
        Ok(Self {
            files,
            locks,
            dir,
            lease_path,
            _lease_file: lease_file,
            active_agents,
            total_cpus: config.total_cpus,
            jobs: budget.jobs,
            max_concurrent_builds: budget.build_slots,
        })
    }

    /// Acquires one heavy-build slot, polling every slot each round.
    pub fn acquire_build_slot(&self) -> Result<BuildSlotGuard<L::Guard>> {
        self.acquire_build_slot_with(std::thread::sleep)
    }

    /// Waits for any build slot, using the supplied delay operation between
    /// unsuccessful rounds. Idle sibling slots are never skipped.
    pub fn acquire_build_slot_with(
        &self,
        mut pause: impl FnMut(Duration),
    ) -> Result<BuildSlotGuard<L::Guard>> {
        let mut round = 0u32;
        loop {
            if let Some(guard) = self.try_acquire_build_slot()? {
                return Ok(guard);
            }
            pause(self.backoff(round));
            round = round.saturating_add(1);
        }
    }

    /// Tries every build slot once without blocking, obtaining an exclusive
    /// guard if any slot is available.
    pub fn try_acquire_build_slot(&self) -> Result<Option<BuildSlotGuard<L::Guard>>> {
        let slots = self.max_concurrent_builds.max(1);
        let start = hashed_start_slot(&self.lease_path, slots);
        for slot in (start..slots).chain(0..start) {
            let path = self.dir.join(format!("build-slot-{slot}.lock"));
            match self.locks.acquire(&path, LockAccess::Create, LockMode::Try) {
                Ok(LockState::Held(file)) => return Ok(Some(BuildSlotGuard { _file: file })),
                Ok(LockState::Busy) => {}
                Err(LockError::Acquire(error)) if error.kind() == ErrorKind::Interrupted => {}
                Ok(LockState::Missing) => bail!("could not create build slot {}", path.display()),
                Err(error) => return Err(error.at(&path)),
            }
        }
        Ok(None)
    }

    /// Exponential backoff, capped before adding deterministic per-lease jitter.
    fn backoff(&self, round: u32) -> Duration {
        let base = POLL_BACKOFF_MIN
            .saturating_mul(1 << round.min(8))
            .min(POLL_BACKOFF_MAX);
        let mut hasher = DefaultHasher::new();
        self.lease_path.hash(&mut hasher);
        round.hash(&mut hasher);
        let jitter_ms = hasher.finish() % (POLL_JITTER_MAX.as_millis() as u64 + 1);
        base + Duration::from_millis(jitter_ms)
    }
}

impl<F: FileSystem, L: LockPort> Drop for AgentBudget<F, L> {
    fn drop(&mut self) {
        let _ = self.files.remove_file(&self.lease_path);
    }
}

/// Exclusive build-slot guard released automatically on drop.
pub struct BuildSlotGuard<G = File> {
    _file: G,
}

fn hashed_start_slot(lease_path: &Path, slots: usize) -> usize {
    let mut hasher = DefaultHasher::new();
    lease_path.hash(&mut hasher);
    (hasher.finish() as usize) % slots
}

/// Count published leases, removing only stale leases that can be locked.
/// If a peer cannot be inspected, count it conservatively as active.
fn count_active_agents<F: FileSystem, L: LockPort>(
    files: &mut F,
    locks: &L,
    dir: &Path,
    own_lease: &Path,
) -> usize {
    let mut active = 1;
    let Ok(entries) = files.children(dir) else {
        return active;
    };
    for path in entries {
        if path == own_lease
            || !path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("agent-") && name.ends_with(".lock"))
        {
            continue;
        }
        match locks.acquire(&path, LockAccess::Existing, LockMode::Try) {
            Ok(LockState::Held(_guard)) => {
                let _ = files.remove_file(&path);
            }
            Ok(LockState::Missing) => {}
            Ok(LockState::Busy) | Err(_) => active += 1,
        }
    }
    active
}

fn parse_count(name: &str, value: &str) -> Result<usize> {
    value
        .trim()
        .parse()
        .ok()
        .filter(|&count| count >= 1)
        .with_context(|| format!("{name} is `{value}`, not a whole number above zero"))
}

/// The host capacity allocated to one verification invocation.
pub struct ResourceBudget {
    /// Number of parallel compilation and test jobs for this invocation.
    pub jobs: usize,
    /// Host-wide maximum number of concurrent heavy builds.
    pub build_slots: usize,
}

impl ResourceBudget {
    /// Computes the fair share of a host for the supplied active agent count.
    /// Explicit overrides are independent and always have a minimum of one.
    pub fn for_host(
        total_cpus: usize,
        active_agents: usize,
        override_jobs: Option<usize>,
        override_slots: Option<usize>,
    ) -> Self {
        let usable = total_cpus.saturating_sub(HEADROOM_CORES).max(MIN_JOBS);
        let share = usable / active_agents.max(1);
        Self {
            jobs: override_jobs.map_or_else(|| share.clamp(MIN_JOBS, usable), |jobs| jobs.max(1)),
            build_slots: override_slots
                .map_or_else(|| (total_cpus / 4).clamp(1, 4), |slots| slots.max(1)),
        }
    }
}
