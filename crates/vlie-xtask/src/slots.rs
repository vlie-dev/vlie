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
use std::fs::{self, File, TryLockError};
use std::hash::{Hash, Hasher};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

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

/// Active resource lease for one `xtask verify` invocation.
pub(crate) struct AgentBudget {
    dir: PathBuf,
    lease_path: PathBuf,
    _lease_file: File,
    /// Number of active agents holding leases (at least 1, including self).
    pub(crate) active_agents: usize,
    /// Host logical CPU count.
    pub(crate) total_cpus: usize,
    /// Fair-share job budget for Cargo and test runners.
    pub(crate) jobs: usize,
    /// Maximum heavy compile/link steps allowed concurrently on the host.
    pub(crate) max_concurrent_builds: usize,
}

impl AgentBudget {
    /// Acquire an agent lease in the default slots directory (`VLIE_AGENT_SLOTS_DIR`
    /// or `<temp_dir>/vlie-agent-slots`) and compute the fair-share budget.
    pub(crate) fn acquire(jobs_override: Option<usize>) -> Result<Self> {
        let dir = default_slots_dir();
        let total_cpus = std::thread::available_parallelism()
            .map(std::num::NonZeroUsize::get)
            .unwrap_or(4);
        let max_builds_override = count_variable("VLIE_MAX_CONCURRENT_BUILDS")?;
        let jobs_env = count_variable("VLIE_VERIFY_JOBS")?;
        Self::acquire_in(
            &dir,
            total_cpus,
            jobs_override.or(jobs_env),
            max_builds_override,
        )
    }

    /// Acquire an agent lease inside an explicit directory (used by tests).
    pub(crate) fn acquire_in(
        dir: &Path,
        total_cpus: usize,
        jobs_override: Option<usize>,
        max_builds_override: Option<usize>,
    ) -> Result<Self> {
        fs::create_dir_all(dir)
            .with_context(|| format!("creating agent slots directory {}", dir.display()))?;

        let lease_id = unique_lease_id();
        let lease_path = dir.join(format!("agent-{lease_id}.lock"));
        // Another run removes a lease it finds unlocked, so the file gets the
        // name of a lease only once it is locked.
        let unlocked = dir.join(format!("new-{lease_id}.lock"));
        let lease_file = open_lock(&unlocked)?;
        lease_file
            .lock()
            .with_context(|| format!("locking agent lease {}", unlocked.display()))?;
        fs::rename(&unlocked, &lease_path)
            .with_context(|| format!("creating agent lease {}", lease_path.display()))?;

        let active_agents = count_active_agents(dir, &lease_path);
        let jobs = compute_jobs(total_cpus, active_agents, jobs_override);
        let max_concurrent_builds = compute_build_slots(total_cpus, max_builds_override);

        Ok(Self {
            dir: dir.to_path_buf(),
            lease_path,
            _lease_file: lease_file,
            active_agents,
            total_cpus,
            jobs,
            max_concurrent_builds,
        })
    }

    /// Acquire one of `max_concurrent_builds` build-slot locks so parallel
    /// agents do not saturate linker RAM or thrash caches simultaneously.
    ///
    /// Polls every slot with non-blocking `try_lock`, starting at a slot hashed
    /// from this agent's unique lease path so agents spread across slots, and
    /// claims whichever slot frees up first. Blocking on one slot would stall
    /// behind its holder even while sibling slots sit idle.
    pub(crate) fn acquire_build_slot(&self) -> Result<BuildSlotGuard> {
        self.acquire_build_slot_with(std::thread::sleep)
    }

    /// [`Self::acquire_build_slot`] with the between-rounds wait injected, so
    /// tests can observe that a full poll round found every slot busy.
    ///
    /// `wait` runs only after a whole round of `try_lock` probes failed, with
    /// the jittered backoff for that round.
    fn acquire_build_slot_with(&self, mut wait: impl FnMut(Duration)) -> Result<BuildSlotGuard> {
        let slots = self.max_concurrent_builds.max(1);
        let start = hashed_start_slot(&self.lease_path, slots);
        let mut round = 0u32;
        loop {
            for offset in 0..slots {
                let slot = (start + offset) % slots;
                if let Some(file) = self.try_claim_slot(slot)? {
                    return Ok(BuildSlotGuard::new(file, slot));
                }
            }
            wait(self.backoff(round));
            round = round.saturating_add(1);
        }
    }

    /// Open build slot `slot` and try to lock it without blocking, returning
    /// the locked handle or `None` when another holder owns it.
    ///
    /// The handle of a busy slot is dropped before the next probe, so polling
    /// keeps at most one slot descriptor open whatever the slot count. Each
    /// open is an independent open file description, so the lock also
    /// excludes other callers in this process.
    fn try_claim_slot(&self, slot: usize) -> Result<Option<File>> {
        let path = self.dir.join(format!("build-slot-{slot}.lock"));
        let file = open_lock(&path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(err)) if err.kind() == ErrorKind::Interrupted => Ok(None),
            Err(TryLockError::Error(err)) => {
                Err(err).with_context(|| format!("locking build slot {}", path.display()))
            }
        }
    }

    /// Sleep before poll round `round`: exponential from [`POLL_BACKOFF_MIN`]
    /// up to [`POLL_BACKOFF_MAX`], plus deterministic per-lease jitter so
    /// agents waiting together do not wake in lockstep.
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

impl Drop for AgentBudget {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.lease_path);
    }
}

/// Exclusive build-slot guard released automatically on drop.
pub(crate) struct BuildSlotGuard {
    _file: File,
    #[cfg(test)]
    pub(crate) slot: usize,
}

impl BuildSlotGuard {
    fn new(
        file: File,
        #[cfg_attr(
            not(test),
            expect(unused_variables, reason = "slot index only inspected in tests")
        )]
        slot: usize,
    ) -> Self {
        Self {
            _file: file,
            #[cfg(test)]
            slot,
        }
    }
}

/// Deterministic slot index in `0..slots` where a lease starts probing, so
/// agents sharing one slots directory spread across slots.
fn hashed_start_slot(lease_path: &Path, slots: usize) -> usize {
    let mut hasher = DefaultHasher::new();
    lease_path.hash(&mut hasher);
    (hasher.finish() as usize) % slots
}

fn open_lock(path: &Path) -> Result<File> {
    File::options()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(path)
        .with_context(|| format!("opening {}", path.display()))
}

/// Count currently locked `agent-*.lock` files (including `own_lease`),
/// opportunistically unlinking unlocked stale files left behind by killed
/// processes.
fn count_active_agents(dir: &Path, own_lease: &Path) -> usize {
    let mut active = 1usize; // self
    let Ok(entries) = fs::read_dir(dir) else {
        return active;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path == own_lease {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("agent-") || !name.ends_with(".lock") {
            continue;
        }
        let Ok(file) = File::options().read(true).write(true).open(&path) else {
            continue;
        };
        match file.try_lock() {
            Ok(()) => {
                // No live process holds this lease; remove the stale lockfile.
                let _ = fs::remove_file(&path);
            }
            Err(_) => {
                active += 1;
            }
        }
    }
    active
}

/// Build a lease identifier that stays unique across isolated Docker container
/// PID namespaces sharing one bind-mounted `VLIE_AGENT_SLOTS_DIR`.
fn unique_lease_id() -> String {
    let host = std::env::var("HOSTNAME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| fs::read_to_string("/etc/hostname").ok())
        .unwrap_or_else(|| "host".to_owned());
    let clean_host: String = host
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(32)
        .collect();
    let host_part = if clean_host.is_empty() {
        "host"
    } else {
        clean_host.as_str()
    };
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let seq = LEASE_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{host_part}-{pid}-{nanos}-{seq}")
}

/// The count the environment variable `name` sets, if any.
fn count_variable(name: &str) -> Result<Option<usize>> {
    std::env::var_os(name)
        .map(|value| parse_count(name, &value.to_string_lossy()))
        .transpose()
}

/// The count `value` of the environment variable `name`.
fn parse_count(name: &str, value: &str) -> Result<usize> {
    value
        .trim()
        .parse()
        .ok()
        .filter(|&count| count >= 1)
        .with_context(|| format!("{name} is `{value}`, not a whole number above zero"))
}

fn default_slots_dir() -> PathBuf {
    std::env::var_os("VLIE_AGENT_SLOTS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("vlie-agent-slots"))
}

/// Compute fair-share job count for `active_agents` sharing `total_cpus`.
pub(crate) fn compute_jobs(
    total_cpus: usize,
    active_agents: usize,
    override_jobs: Option<usize>,
) -> usize {
    if let Some(jobs) = override_jobs {
        return jobs.max(1);
    }
    let usable = total_cpus.saturating_sub(HEADROOM_CORES).max(MIN_JOBS);
    let share = usable / active_agents.max(1);
    share.clamp(MIN_JOBS, usable)
}

/// Compute concurrent heavy build slots for `total_cpus` (4 on a 16-core /
/// 64 GiB workstation, allowing up to 4 agents to build without queuing while
/// bounding linker RAM spikes at 6–8+ agents).
pub(crate) fn compute_build_slots(total_cpus: usize, override_slots: Option<usize>) -> usize {
    if let Some(slots) = override_slots {
        return slots.max(1);
    }
    (total_cpus / 4).clamp(1, 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vlie-slots-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn budget_scales_fairly_across_parallel_agents_on_16_cores() {
        assert_eq!(compute_jobs(16, 1, None), 14);
        assert_eq!(compute_jobs(16, 2, None), 7);
        assert_eq!(compute_jobs(16, 4, None), 3);
        assert_eq!(compute_jobs(16, 8, None), 2);
        assert_eq!(compute_jobs(16, 16, None), 2);
        assert_eq!(compute_jobs(16, 4, Some(6)), 6);
        assert_eq!(compute_build_slots(16, None), 4);
        assert_eq!(compute_build_slots(8, None), 2);
        assert_eq!(compute_build_slots(4, None), 1);
        assert_eq!(compute_build_slots(32, None), 4);
    }

    #[test]
    fn counts_live_peer_leases_and_cleans_stale_files() {
        let dir = scratch("peers");
        // Unlocked stale file from a dead agent.
        let stale = dir.join("agent-999999.lock");
        fs::write(&stale, "").unwrap();

        // Locked peer lease representing a running sibling agent.
        let peer_path = dir.join("agent-888888.lock");
        let peer = File::create(&peer_path).unwrap();
        peer.lock().unwrap();

        let budget = AgentBudget::acquire_in(&dir, 16, None, None).unwrap();
        assert_eq!(budget.active_agents, 2);
        assert_eq!(budget.jobs, 7);
        assert!(!stale.exists(), "stale unlocked lease should be removed");

        drop(budget);
        drop(peer);
        let _ = fs::remove_dir_all(&dir);
    }

    /// A lease that another run takes for a dead one is unlinked, and later
    /// runs then count too few agents.
    #[test]
    fn a_lease_taken_during_a_count_stays_visible() {
        const AGENTS: usize = 16;
        let dir = tempfile::tempdir().unwrap();
        for _ in 0..20 {
            let start = std::sync::Barrier::new(AGENTS);
            std::thread::scope(|scope| {
                let agents: Vec<_> = (0..AGENTS)
                    .map(|_| {
                        scope.spawn(|| {
                            start.wait();
                            AgentBudget::acquire_in(dir.path(), 16, None, None).unwrap()
                        })
                    })
                    .collect();
                let held: Vec<_> = agents.into_iter().map(|a| a.join().unwrap()).collect();
                let next = AgentBudget::acquire_in(dir.path(), 16, None, None).unwrap();
                assert_eq!(next.active_agents, held.len() + 1);
            });
        }
    }

    #[test]
    fn a_count_that_is_no_positive_number_is_an_error() {
        assert_eq!(parse_count("VLIE_VERIFY_JOBS", " 6 ").unwrap(), 6);
        for value in ["", "0", "-1", "four", "4 jobs"] {
            let error = parse_count("VLIE_VERIFY_JOBS", value).unwrap_err();
            assert!(error.to_string().contains("VLIE_VERIFY_JOBS"), "{error}");
        }
    }

    #[test]
    fn multiple_budgets_in_same_process_get_distinct_leases() {
        let dir = scratch("multi-lease");
        let b1 = AgentBudget::acquire_in(&dir, 16, None, None).unwrap();
        let b2 = AgentBudget::acquire_in(&dir, 16, None, None).unwrap();
        assert_ne!(b1.lease_path, b2.lease_path);
        assert_eq!(b2.active_agents, 2);
        drop(b2);
        drop(b1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn waiting_build_can_take_either_slot_when_it_opens() {
        use std::sync::mpsc::{RecvTimeoutError, sync_channel};

        let dir = scratch("waiting-build");
        let budget = AgentBudget::acquire_in(&dir, 16, None, Some(2)).unwrap();
        for index in 0..2 {
            let mut held = vec![
                budget.acquire_build_slot().unwrap(),
                budget.acquire_build_slot().unwrap(),
            ];
            std::thread::scope(|scope| {
                // One result from the waiter. Keep the guard alive until we inspect it.
                let (tx, rx) = sync_channel(1);
                let budget = &budget;
                scope.spawn(move || tx.send(budget.acquire_build_slot().unwrap()).unwrap());
                assert!(matches!(
                    rx.recv_timeout(Duration::from_millis(100)),
                    Err(RecvTimeoutError::Timeout)
                ));
                let released = held.remove(index);
                let slot = released.slot;
                drop(released);
                let result = rx.recv_timeout(Duration::from_secs(2));
                // Unblock a waiter stuck on the other slot before joining it.
                drop(held);
                assert_eq!(result.expect("waiter missed the available slot").slot, slot);
            });
        }
        drop(budget);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn build_slot_guard_acquires_distinct_slots() {
        let dir = scratch("build-slots");
        let budget = AgentBudget::acquire_in(&dir, 16, None, Some(2)).unwrap();
        let g1 = budget.acquire_build_slot().unwrap();
        let g2 = budget.acquire_build_slot().unwrap();
        assert_ne!(g1.slot, g2.slot);
        drop(g1);
        drop(g2);
        drop(budget);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn waiter_claims_any_slot_that_frees_up_first() {
        let dir = scratch("hol-blocking");
        let budget = AgentBudget::acquire_in(&dir, 16, None, Some(3)).unwrap();
        let hashed = hashed_start_slot(&budget.lease_path, 3);
        let mut held: Vec<Option<BuildSlotGuard>> = (0..3)
            .map(|_| Some(budget.acquire_build_slot().unwrap()))
            .collect();
        let freed = (hashed + 1) % 3;
        let freed_idx = held
            .iter()
            .position(|g| g.as_ref().is_some_and(|g| g.slot == freed))
            .unwrap();

        let mut freed_guard = held[freed_idx].take();

        // Capacity 1 holds the single result, so the waiter finishes even
        // after the receiver timed out and stopped listening.
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let budget_ref = &budget;
        let acquired = std::thread::scope(|scope| {
            scope.spawn(move || {
                let mut backoffs = 0usize;
                // The wait runs only after a full round found every slot busy,
                // so the non-hashed slot frees up while the waiter is waiting.
                let guard = budget_ref
                    .acquire_build_slot_with(|_| {
                        backoffs += 1;
                        drop(freed_guard.take());
                    })
                    .unwrap();
                let _ = tx.send((guard.slot, backoffs));
            });
            let acquired = rx.recv_timeout(Duration::from_secs(2));
            // Release everything so a regression fails instead of hanging.
            held.clear();
            acquired
        });
        let (slot, backoffs) = acquired.expect("waiter must claim a slot within the timeout");
        assert!(
            backoffs >= 1,
            "waiter must first see every slot busy and back off"
        );
        assert_eq!(
            slot, freed,
            "waiter must claim the freed non-hashed slot while the hashed slot stays held"
        );
        drop(budget);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Polling opens one slot file at a time, so a slot count far above the
    /// process descriptor limit still acquires a free slot.
    #[cfg(unix)]
    #[test]
    fn acquires_build_slot_under_low_descriptor_limit() {
        const CHILD_ENV: &str = "VLIE_SLOTS_FD_LIMIT_CHILD";
        const TEST_NAME: &str = "slots::tests::acquires_build_slot_under_low_descriptor_limit";
        const DESCRIPTOR_LIMIT: usize = 16;
        const SLOTS: usize = 4 * DESCRIPTOR_LIMIT;

        if let Some(dir) = std::env::var_os(CHILD_ENV) {
            let dir = PathBuf::from(dir);
            let budget = AgentBudget::acquire_in(&dir, 16, None, Some(SLOTS)).unwrap();
            let guard = budget.acquire_build_slot().unwrap();
            assert!(guard.slot < SLOTS);
            fs::write(dir.join("acquired"), guard.slot.to_string()).unwrap();
            return;
        }

        let dir = scratch("fd-limit");
        let exe = std::env::current_exe().unwrap();
        let output = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!(
                "ulimit -n {DESCRIPTOR_LIMIT} && exec \"$0\" \"$@\""
            ))
            .arg(&exe)
            .args([TEST_NAME, "--exact", "--test-threads=1", "--quiet"])
            .env(CHILD_ENV, &dir)
            .output()
            .unwrap();
        // The marker proves the child ran this test rather than matching none.
        let marker = dir.join("acquired");
        let acquired = marker.exists();
        let _ = fs::remove_dir_all(&dir);
        assert!(
            output.status.success(),
            "child under ulimit -n {DESCRIPTOR_LIMIT} failed: {}\n{}{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            acquired,
            "child under ulimit -n {DESCRIPTOR_LIMIT} acquired no slot"
        );
    }
}
