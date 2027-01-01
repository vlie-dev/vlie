// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A sync's hold on one build root: the exclusive lock on `.vlie/sync.lock`
//! and the record of the run in `.vlie/sync-run.json`.
//!
//! The record is what one sync leaves for the next at the same root: the
//! build files the run began with, which decide whether an interrupted run's
//! raw model can stand in for a build run; its failure, which answers later
//! checks while those files stay as they were; and its request, which lets a
//! sync that waited for it take its result (REQ-0678).

use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::config::ProjectConfig;
use super::options::{SyncError, SyncOptions};

const SYNC_LOCK_FILE: &str = ".vlie/sync.lock";

/// The record of the last sync run at a build root, relative to the root.
pub const RUN_RECORD_FILE: &str = ".vlie/sync-run.json";

static RUN_ID_SEQUENCE: AtomicU64 = AtomicU64::new(0);
static WAIT_SEQUENCE: AtomicU64 = AtomicU64::new(0);
static WAITERS: parking_lot::Mutex<BTreeMap<PathBuf, VecDeque<u64>>> =
    parking_lot::Mutex::new(BTreeMap::new());

/// The order in which syncs in this process arrived at the same build root.
/// The OS file lock still serializes syncs in different processes. Queueing
/// locally prevents a later request from overtaking a waiter and replacing
/// the run record the earlier waiter could use.
struct Waiter {
    path: PathBuf,
    id: u64,
}

impl Waiter {
    fn new(path: PathBuf) -> Self {
        let id = WAIT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        WAITERS
            .lock()
            .entry(path.clone())
            .or_default()
            .push_back(id);
        Self { path, id }
    }

    fn is_first(&self) -> bool {
        WAITERS
            .lock()
            .get(&self.path)
            .and_then(|queue| queue.front())
            == Some(&self.id)
    }
}

impl Drop for Waiter {
    fn drop(&mut self) {
        let mut waiters = WAITERS.lock();
        if let Some(queue) = waiters.get_mut(&self.path) {
            queue.retain(|id| *id != self.id);
            if queue.is_empty() {
                waiters.remove(&self.path);
            }
        }
    }
}

/// How long a sync that waits for a lock sleeps before it looks at the lock
/// and at its caller's cancellation again.
const LOCK_POLL: Duration = Duration::from_millis(20);

/// The exclusive lock a sync holds on a build root, released on drop.
#[derive(Debug)]
pub struct SyncLockGuard(File);

impl Drop for SyncLockGuard {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// The lock file of one build root, open but not locked.
struct LockFile {
    file: File,
    path: PathBuf,
}

impl LockFile {
    fn open(root: &Path) -> Result<Self, SyncError> {
        let path = root.join(SYNC_LOCK_FILE);
        let open = || {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(&path)
        };
        match open() {
            Ok(file) => Ok(Self { file, path }),
            Err(error) => Err(lock_error(&path, &error)),
        }
    }

    /// The canonical lock file is the key for all local callers, including
    /// aliases of the build root.
    fn queue_key(&self) -> PathBuf {
        self.path
            .canonicalize()
            .unwrap_or_else(|_| self.path.clone())
    }

    /// The lock, or this file again while another sync holds it.
    fn try_lock(self) -> Result<Result<SyncLockGuard, Self>, SyncError> {
        match self.file.try_lock() {
            Ok(()) => Ok(Ok(SyncLockGuard(self.file))),
            Err(TryLockError::WouldBlock) => Ok(Err(self)),
            Err(TryLockError::Error(error)) => Err(lock_error(&self.path, &error)),
        }
    }
}

/// `error` with the lock file it is about.
fn lock_error(path: &Path, error: &std::io::Error) -> SyncError {
    std::io::Error::new(
        error.kind(),
        format!("can't lock {}: {error}", path.display()),
    )
    .into()
}

/// Take the exclusive lock on the build root `root`, waiting for a sync that
/// holds it, or stop with [`SyncError::Cancelled`] once the caller of
/// `options` cancels.
pub fn await_sync_lock(root: &Path, options: &SyncOptions) -> Result<SyncLockGuard, SyncError> {
    options.check_cancelled()?;
    let mut lock = LockFile::open(root)?;
    let waiter = Waiter::new(lock.queue_key());
    loop {
        options.check_cancelled()?;
        if waiter.is_first() {
            match lock.try_lock()? {
                Ok(guard) => return Ok(guard),
                Err(held) => lock = held,
            }
        }
        std::thread::sleep(LOCK_POLL);
    }
}

/// Try to take the exclusive lock on the build root `root` without blocking.
/// Returns `Ok(None)` when another sync currently holds `.vlie/sync.lock`.
pub fn try_acquire_sync_lock(root: &Path) -> Result<Option<SyncLockGuard>, SyncError> {
    let lock = LockFile::open(root)?;
    let waiters = WAITERS.lock();
    if waiters.contains_key(&lock.queue_key()) {
        return Ok(None);
    }
    Ok(lock.try_lock()?.ok())
}

/// What a sync was asked for, as far as it decides the model: two syncs of
/// one root with equal requests over the same build files produce the same
/// model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRequest {
    /// The tool the sync runs, `gradle`, `maven` or `bazel`.
    build_system: String,
    /// Whether the sync compiles the whole project (`--build`).
    build: bool,
    /// Whether the sync runs offline (`--offline`).
    offline: bool,
    #[serde(default)]
    settings_digest: Option<String>,
    /// The feature level this run was expected to record.
    #[serde(default)]
    model_features: u32,
    /// What tells the environment the sync ran in from another one.
    #[serde(default)]
    environment_digest: Option<String>,
    /// Whether the sync discards the previous model before rebuilding it.
    #[serde(default)]
    resync: bool,
    /// Whether the sync captures the build's javac diagnostics: a capture
    /// is part of what an equal request produces.
    #[serde(default)]
    capture: super::CaptureMode,
}

impl SyncRequest {
    /// Whether `other` runs the same build: the same tool with the same
    /// settings and goals, so a failure of one answers for the other. What
    /// becomes of the previous model and of the diagnostics makes no build
    /// fail.
    pub fn same_build(&self, other: &Self) -> bool {
        self.build_system == other.build_system
            && self.build == other.build
            && self.offline == other.offline
            && self.model_features == other.model_features
            && self.environment_digest == other.environment_digest
            && self.settings_digest == other.settings_digest
    }

    /// The request a sync with `build_system`'s tool under `options` makes.
    pub fn of(
        build_system: vlie_project_model::wrapper::BuildSystem,
        options: &SyncOptions,
    ) -> Self {
        let build_system = match build_system {
            vlie_project_model::wrapper::BuildSystem::Maven => "maven",
            vlie_project_model::wrapper::BuildSystem::Bazel => "bazel",
            vlie_project_model::wrapper::BuildSystem::Gradle
            | vlie_project_model::wrapper::BuildSystem::Unknown => "gradle",
        };
        Self {
            build_system: build_system.to_owned(),
            model_features: super::MODEL_FEATURES,
            build: options.build,
            offline: options.offline,
            environment_digest: Some(options.sync_environment().digest()),
            settings_digest: options.settings_digest(),
            resync: options.resync,
            capture: options.capture_mode,
        }
    }
}

/// Where a run stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RunState {
    /// The run started and has not ended: it runs now, under the lock, or it
    /// was interrupted.
    Running,
    /// The run wrote its model to `.vlie/project.json`.
    Published,
    /// The run failed with `error` and wrote no model.
    Failed {
        /// What the run failed with.
        error: String,
    },
}

/// The record of one sync run at a build root.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRecord {
    /// A name no other run shares.
    pub run: String,
    /// What the run was asked for.
    pub request: SyncRequest,
    /// The digest of each build file as the run found it before its build
    /// tool started.
    pub build_files: BTreeMap<String, String>,
    /// Whether an input couldn't be read then, so `build_files` doesn't
    /// tell what the run began on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unreadable_inputs: bool,
    /// Where the run stands.
    #[serde(flatten)]
    pub state: RunState,
}

impl RunRecord {
    /// The record of a run that starts now over `build_files`.
    pub fn starting(request: SyncRequest, build_files: BTreeMap<String, String>) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let seq = RUN_ID_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        Self {
            run: format!("{}-{nanos}-{seq}", std::process::id()),
            request,
            build_files,
            unreadable_inputs: false,
            state: RunState::Running,
        }
    }

    /// Whether the run began on the inputs there are now, whose digests are
    /// `build_files`. An input that couldn't be read, then or now, has none
    /// to compare.
    pub fn ran_on(&self, build_files: &BTreeMap<String, String>, unreadable_inputs: bool) -> bool {
        !unreadable_inputs && !self.unreadable_inputs && self.build_files == *build_files
    }

    /// Whether the run has ended, with a model or a failure.
    pub fn ended(&self) -> bool {
        self.state != RunState::Running
    }

    /// This record with the run in `state`.
    pub fn in_state(&self, state: RunState) -> Self {
        Self {
            state,
            ..self.clone()
        }
    }
}

/// The record of the last run at `root`, `None` where no run left one or the
/// file doesn't parse.
pub fn load_run(root: &Path) -> Option<RunRecord> {
    let contents = fs::read_to_string(root.join(RUN_RECORD_FILE)).ok()?;
    serde_json::from_str(&contents).ok()
}

/// Write `record` as the record of the last run at `root`, atomically.
pub fn write_run(root: &Path, record: &RunRecord) -> std::io::Result<()> {
    let path = root.join(RUN_RECORD_FILE);
    vlie_runtime::fs::write_atomic(&path, |file| {
        serde_json::to_writer_pretty(file, record).map_err(std::io::Error::other)
    })
}

/// Remove the record of the last run at `root`.
pub fn remove_run(root: &Path) {
    let _ = fs::remove_file(root.join(RUN_RECORD_FILE));
}

/// The result of a sync that ended at `root` while this one waited for the
/// lock, when it stands for this one: it made the request `request`, and the
/// build files are still the ones its result is for. `seen` is the last run
/// this sync found on arrival and `published` the model on disk now.
///
/// A sync that arrives after the last run ended waited for none, so it runs
/// its own build: asking again is how a user refreshes a model whose build
/// files didn't change.
pub fn ended_while_waiting(
    root: &Path,
    seen: Option<&RunRecord>,
    request: &SyncRequest,
    published: Option<&ProjectConfig>,
) -> Option<Result<ProjectConfig, SyncError>> {
    let last = load_run(root)?;
    let ended_since_arrival =
        last.ended() && seen.is_none_or(|seen| seen.run != last.run || !seen.ended());
    if !ended_since_arrival || last.request != *request {
        return None;
    }
    let current = vlie_sync_inputs::hashes::collect_build_file_states(root, published);
    match &last.state {
        RunState::Running => None,
        RunState::Published => published
            .filter(|model| {
                vlie_sync_inputs::freshness::compare(root, model, &current) == vlie_sync_inputs::Freshness::Current
            })
            .cloned()
            .map(Ok),
        RunState::Failed { error } => last
            .ran_on(
                &vlie_sync_inputs::hashes::digests(&current),
                vlie_sync_inputs::hashes::holds_unreadable(&current),
            )
            .then(|| Err(SyncError::Repeated(error.clone()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CaptureMode;
    use std::path::PathBuf;

    /// REQ-6951: a sync that captures and one that doesn't make different
    /// requests, so neither takes the other's result, and a record written
    /// before the choice existed reads as one that captures.
    #[test]
    fn the_capture_mode_is_part_of_the_request() {
        let on = SyncOptions::new(PathBuf::from("/p"));
        let off = on.clone().capture_mode(CaptureMode::Disabled);
        let build = vlie_project_model::wrapper::BuildSystem::Maven;
        assert_ne!(SyncRequest::of(build, &on), SyncRequest::of(build, &off));
        let old: SyncRequest =
            serde_json::from_str(r#"{"build_system":"maven","build":false,"offline":false}"#)
                .unwrap();
        assert_eq!(
            old,
            SyncRequest {
                environment_digest: None,
                model_features: 0,
                ..SyncRequest::of(build, &on)
            }
        );
    }

    #[test]
    fn older_feature_levels_do_not_reuse_failed_syncs() {
        let options = SyncOptions::new(PathBuf::from("/p"));
        let current = SyncRequest::of(vlie_project_model::wrapper::BuildSystem::Maven, &options);
        let mut request = current.clone();
        assert!(request.same_build(&current));
        request.model_features = super::super::MODEL_FEATURES - 1;
        assert!(!request.same_build(&current));
    }

    #[test]
    fn an_old_model_cannot_stand_for_a_concurrent_sync() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let options = SyncOptions::new(root.to_path_buf());
        let request = SyncRequest::of(vlie_project_model::wrapper::BuildSystem::Maven, &options);
        let hashes = vlie_sync_inputs::collect_build_file_hashes(root, None);
        let mut model: ProjectConfig = serde_json::from_value(serde_json::json!({
            "version": super::super::PROJECT_CONFIG_VERSION,
            "modules": [],
            "build_files": hashes,
            "model_features": super::super::MODEL_FEATURES,
        }))
        .unwrap();
        let record = RunRecord::starting(request.clone(), hashes).in_state(RunState::Published);
        write_run(root, &record).unwrap();
        assert!(ended_while_waiting(root, None, &request, Some(&model)).is_some());
        model.model_features -= 1;
        assert!(ended_while_waiting(root, None, &request, Some(&model)).is_none());
    }

    /// REQ-0678: a recorded failure doesn't answer for a sync that waited
    /// once an input can't be read, or couldn't be when the run began.
    #[cfg(unix)]
    #[test]
    fn a_failure_does_not_answer_beside_an_unreadable_input() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join(".vlie")).unwrap();
        fs::write(root.join("pom.xml"), "<project/>").unwrap();
        let options = SyncOptions::new(root.to_path_buf());
        let request = SyncRequest::of(vlie_project_model::wrapper::BuildSystem::Maven, &options);
        let hashes = vlie_sync_inputs::collect_build_file_hashes(root, None);
        let mut record = RunRecord::starting(request.clone(), hashes).in_state(RunState::Failed {
            error: "broken".to_owned(),
        });
        write_run(root, &record).unwrap();
        assert!(ended_while_waiting(root, None, &request, None).is_some());

        let unreadable = root.join("other.gradle");
        std::os::unix::fs::symlink(&unreadable, &unreadable).unwrap();
        assert!(ended_while_waiting(root, None, &request, None).is_none());

        fs::remove_file(unreadable).unwrap();
        record.unreadable_inputs = true;
        write_run(root, &record).unwrap();
        assert!(ended_while_waiting(root, None, &request, None).is_none());
    }

    /// REQ-1145: syncs in different environments make different requests,
    /// so neither takes the other's result or cached failure.
    #[test]
    fn the_environment_is_part_of_the_request() {
        let options = |token: &str| {
            SyncOptions::new(PathBuf::from("/p")).with_environment(
                [(
                    std::ffi::OsString::from("HTTPS_PROXY"),
                    std::ffi::OsString::from(token),
                )]
                .into_iter()
                .collect(),
            )
        };
        let build = vlie_project_model::wrapper::BuildSystem::Maven;
        assert_ne!(
            SyncRequest::of(build, &options("http://one:1")),
            SyncRequest::of(build, &options("http://two:2"))
        );
    }

    /// REQ-0678: a recorded failure answers for a sync that runs the same
    /// build, whatever it does with the model and the diagnostics.
    #[test]
    fn a_failure_answers_for_the_same_tool_goals_and_settings() {
        use vlie_project_model::wrapper::BuildSystem;

        let options = SyncOptions::new(PathBuf::from("/p"));
        let failed = SyncRequest::of(BuildSystem::Gradle, &options);
        let uncaptured = options.clone().capture_mode(CaptureMode::Disabled);
        assert!(failed.same_build(&SyncRequest::of(BuildSystem::Gradle, &uncaptured)));
        assert!(!failed.same_build(&SyncRequest::of(BuildSystem::Maven, &options)));
        assert!(!failed.same_build(&SyncRequest::of(
            BuildSystem::Gradle,
            &options.clone().offline()
        )));
        let mut whole = options;
        whole.build = true;
        assert!(!failed.same_build(&SyncRequest::of(BuildSystem::Gradle, &whole)));
    }

    #[test]
    fn a_lock_that_cannot_be_opened_names_its_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".vlie"), "").unwrap();
        let options = SyncOptions::new(dir.path().to_path_buf());
        let lock = dir.path().join(SYNC_LOCK_FILE);
        for error in [
            await_sync_lock(dir.path(), &options).unwrap_err(),
            try_acquire_sync_lock(dir.path()).unwrap_err(),
        ] {
            let text = error.to_string();
            assert!(text.contains(&lock.display().to_string()), "{text}");
        }
    }

    #[test]
    fn local_waiters_keep_arrival_order_and_leave_when_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let key = LockFile::open(dir.path()).unwrap().queue_key();
        let first = Waiter::new(key.clone());
        let second = Waiter::new(key.clone());
        let third = Waiter::new(key);
        assert!(first.is_first());
        assert!(!second.is_first());
        assert!(!third.is_first());
        assert!(try_acquire_sync_lock(dir.path()).unwrap().is_none());
        drop(second);
        assert!(first.is_first());
        assert!(!third.is_first());
        drop(first);
        assert!(third.is_first());
        drop(third);
        assert!(try_acquire_sync_lock(dir.path()).unwrap().is_some());
    }

    #[test]
    fn a_held_lock_is_waited_for_or_reported_as_held() {
        let dir = tempfile::tempdir().unwrap();
        let options = SyncOptions::new(dir.path().to_path_buf());
        let held = await_sync_lock(dir.path(), &options).unwrap();
        assert!(try_acquire_sync_lock(dir.path()).unwrap().is_none());
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| await_sync_lock(dir.path(), &options));
            std::thread::sleep(LOCK_POLL * 2);
            assert!(!waiting.is_finished());
            drop(held);
            waiting.join().unwrap().unwrap();
        });
        assert!(try_acquire_sync_lock(dir.path()).unwrap().is_some());
    }
}
