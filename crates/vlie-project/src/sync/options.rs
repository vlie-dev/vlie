// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a sync is asked to do, and how it fails.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::environment::{EnvironmentImport, SyncEnvironment};
use super::redact::Redactor;

/// How long one build-tool invocation may run before the sync kills it and
/// fails with [`SyncError::Timeout`] (REQ-1130).
///
/// An hour per invocation, because the largest corpus builds model in about
/// fourteen minutes with their source generators, and a slow network or a
/// cold Gradle distribution download multiplies that; a lower value fails
/// real builds, a higher one leaves a hung build tool running longer.
pub const DEFAULT_BUILD_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// A build tool a sync runs: Gradle, Maven, or Bazel.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BuildTool {
    /// Gradle, through the build's wrapper or the `gradle` on `PATH`.
    Gradle,
    /// Maven, through an opted-in `mvnd`, the build's wrapper, or `mvn`.
    Maven,
    /// Bazel, through `bazel` or `bazelisk` on `PATH`.
    Bazel,
}

impl std::fmt::Display for BuildTool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Gradle => "Gradle",
            Self::Maven => "Maven",
            Self::Bazel => "Bazel",
        })
    }
}

/// Whether a sync captures the diagnostics the build's own javac reports
/// (REQ-6951).
///
/// The capture is an overlay on the compile a sync already runs for the
/// model's generated sources and class output: [`Self::Disabled`] builds no
/// capture plugin and starts no forked compiler for it, and the model is the
/// same.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMode {
    /// Capture what the sync's compile reports, as far as a JDK can build the
    /// plugin.
    #[default]
    Enabled,
    /// Run the sync's compile as the build defines it, with no capture.
    Disabled,
}

impl CaptureMode {
    /// The mode for a user's choice of whether to capture.
    pub fn from_enabled(enabled: bool) -> Self {
        if enabled {
            Self::Enabled
        } else {
            Self::Disabled
        }
    }
}

/// Why a sync wrote no model: each variant is something the user does
/// differently about, and its message says what (REQ-1128).
#[derive(Debug, Error)]
pub enum SyncError {
    /// The caller stopped the build sync before it published its model.
    #[error("the sync was cancelled")]
    Cancelled,
    /// Invalid workspace settings.
    #[error(transparent)]
    WorkspaceConfig(#[from] crate::config::ConfigError),
    /// The sync settings the caller gave are invalid; no file is at fault.
    #[error(transparent)]
    InvalidSettings(#[from] crate::config::InvalidSetting),
    /// An existing project model could not be loaded.
    #[error(transparent)]
    ProjectConfig(#[from] super::model_file::ProjectConfigError),
    /// The model the sync built breaks a rule the loader enforces, so none was
    /// written: it would load as no model at all.
    #[error("the sync built a project model that breaks a rule, so none was written: {0}")]
    InvalidModel(#[from] super::refinement::ModelViolation),
    /// The caller and the user trust list did not authorize this build root.
    #[error("this workspace isn't trusted, so its {build_tool} build won't run")]
    Untrusted {
        /// Name of the build tool that would have run.
        build_tool: &'static str,
    },
    /// Both sync attempts observed changes to build inputs.
    #[error(
        "the build files kept changing while the sync ran, so no model was written; \
         run `vlie sync` again once they stay as they are"
    )]
    BuildFilesChanged,
    /// The original failure and the error encountered while recording it.
    #[error("{failure}; the failure couldn't be recorded in .vlie/sync-run.json: {record_error}")]
    FailureUnrecorded {
        /// Why the sync failed.
        failure: String,
        /// Why the run record could not be written.
        record_error: std::io::Error,
    },
    /// The run record could not be written before the build started.
    #[error("the sync couldn't record its run in .vlie/sync-run.json, so it started no build: {0}")]
    RunUnrecorded(std::io::Error),
    /// An equal sync completed with this failure while the caller waited.
    #[error("{0}")]
    Repeated(String),
    /// The build has no Gradle wrapper and no `gradle` is on `PATH`
    /// (REQ-1141).
    #[error(
        "no Gradle wrapper or system Gradle found; run `gradle wrapper` in the project to add \
         a wrapper, or install Gradle"
    )]
    NoGradle,
    /// The build has no Maven wrapper and no `mvn` is on `PATH` (REQ-1141).
    #[error(
        "no Maven wrapper or system Maven found; install Maven and put `mvn` on PATH, or add \
         the Maven wrapper"
    )]
    NoMaven,
    /// No `bazel` or `bazelisk` executable is on `PATH`.
    #[error(
        "no Bazel executable found; install Bazel or Bazelisk and put `bazel` or `bazelisk` on PATH"
    )]
    NoBazel,
    /// The directory holds no supported build descriptor (REQ-8704).
    #[error(
        "no Maven, Gradle, or Bazel build found; run Vlie on the directory that holds the \
         project's build files"
    )]
    NoBuild,
    /// The build tool found no JVM to run on (REQ-1131).
    #[error("JVM not found. Install JDK 17+ or set JAVA_HOME")]
    NoJvm,
    /// Gradle wrote no model; the payload is the first relevant lines of
    /// what it reported (REQ-1142).
    #[error("Gradle failed: {0}")]
    GradleFailed(String),
    /// Maven couldn't describe the reactor; the payload is the first
    /// relevant lines of what it reported (REQ-1142).
    #[error("Maven failed: {0}")]
    MavenFailed(String),
    /// Bazel wrote no model; the payload is the first relevant lines of
    /// what it reported (REQ-1142).
    #[error("Bazel failed: {0}")]
    BazelFailed(String),
    /// A Bazel target pattern was rejected before Bazel ran (REQ-9521).
    #[error("invalid Bazel target pattern {pattern:?}: {reason}")]
    InvalidBazelTarget {
        /// The rejected target pattern.
        pattern: String,
        /// Why the pattern is invalid.
        reason: &'static str,
    },
    /// The build's wrapper isn't executable and the sync couldn't make it so
    /// (REQ-1139).
    #[error(
        "the wrapper {} is not executable and its executable bit couldn't be set ({reason}); \
         run `chmod +x` on it",
        path.display()
    )]
    WrapperNotExecutable {
        /// The wrapper script.
        path: PathBuf,
        /// Why setting its permissions failed.
        reason: std::io::Error,
    },
    /// The build tool couldn't download what the build needs (REQ-1140).
    #[error("{}", super::download::listed(.0))]
    Download(Vec<super::download::DownloadFailure>),
    /// The client's environment import gave no environment.
    #[error(transparent)]
    Environment(#[from] super::environment::EnvironmentError),
    /// A build-tool invocation ran past [`SyncOptions::timeout`] and was
    /// killed (REQ-1130).
    #[error("{tool} did not finish within {} s and was killed", after.as_secs())]
    Timeout {
        /// The build tool that was killed.
        tool: BuildTool,
        /// How long it ran.
        after: Duration,
    },
    /// The build tool's model output didn't parse.
    #[error("failed to parse build output: {0}")]
    ParseError(String),
    /// `.vlie/project.json` couldn't be written.
    #[error("failed to write project.json: {0}")]
    WriteError(String),
    /// A file or process operation failed.
    #[error("IO error: {0}")]
    IoError(#[from] std::io::Error),
}

impl SyncError {
    /// Whether workspace trust prevented the sync from starting.
    pub fn is_untrusted(&self) -> bool {
        matches!(self, Self::Untrusted { .. })
    }

    /// The user-facing statement of a workspace trust refusal. The caller
    /// appends the remedies it offers (REQ-0757).
    pub fn refusal_message(&self) -> Option<String> {
        self.is_untrusted().then(|| format!("vlie: {self}"))
    }

    /// Whether the error ends the whole sync, however best-effort the run
    /// that met it: a build tool killed for running past its timeout, whose
    /// next run would hang as long (REQ-1130), or no JVM to run one on
    /// (REQ-1131). A model a sync goes on to write without such a run would
    /// read as complete while missing what the run was for.
    pub(super) fn ends_sync(&self) -> bool {
        matches!(self, Self::Timeout { .. } | Self::NoJvm | Self::Cancelled)
    }
}

/// Facts about a build-tool sync that is about to start inside
/// [`ensure_model_current`](super::ensure_model_current).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SyncStart {
    /// Display name of the build tool (`"Gradle"`, `"Maven"` or `"Bazel"`).
    pub build_tool: &'static str,
    /// Whether the workspace had no prior `.vlie/project.json`.
    pub first_sync: bool,
}

/// The sink a sync hands each human-readable progress and warning line
/// to, in place of `tracing` (REQ-9515).
#[derive(Clone)]
struct SyncProgress(Arc<dyn Fn(&str) + Send + Sync>);

impl std::fmt::Debug for SyncProgress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SyncProgress(..)")
    }
}

/// Hook notified immediately before [`ensure_model_current`](super::ensure_model_current)
/// launches a build tool.
#[derive(Clone)]
struct SyncStartHook(Arc<dyn Fn(SyncStart) + Send + Sync>);

impl std::fmt::Debug for SyncStartHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SyncStartHook(..)")
    }
}

/// What one `vlie sync` is asked to do.
#[derive(Clone, Debug)]
pub struct SyncOptions {
    /// Project root directory.
    pub project_dir: PathBuf,
    /// The build tool to sync with, in place of the one the directory's
    /// build files name.
    pub build_system: Option<BuildTool>,
    /// Skip network dependency downloads.
    pub offline: bool,
    /// Per-run build argument overrides.
    pub settings: crate::config::SyncSection,
    /// Show build system output.
    pub verbose: bool,
    /// Compile the whole Maven project, even one built since it last changed
    /// or with no annotation processor (ADR-0760).
    pub build: bool,
    /// Rebuild the model from the build tool alone, reusing nothing an
    /// earlier sync left: no earlier `.vlie/project.json`, which [`sync`]
    /// removes before it detects the build and of which only the working
    /// set carries over, no interrupted Gradle output, and no Maven skip of
    /// a module built since it last changed (REQ-8698).
    ///
    /// [`sync`]: super::sync
    pub resync: bool,
    /// How long one build-tool invocation may run before it is killed
    /// (REQ-1130).
    pub timeout: Duration,
    /// Whether the sync captures the diagnostics the build's javac reports
    /// while it compiles (REQ-6951).
    pub capture_mode: CaptureMode,
    /// The capture of the diagnostics the build's javac reports while the
    /// sync compiles (ADR-0592); `None` runs the compile uncaptured. A sync
    /// with [`CaptureMode::Enabled`] builds it itself when this is `None`.
    pub(super) capture: Option<super::capture::CaptureKit>,
    /// How caller trust and the per-user list authorize build roots.
    pub trust_policy: crate::TrustPolicy,
    /// Optional per-user configuration directory containing `trust.toml`.
    pub trust_config_dir: Option<PathBuf>,
    /// The user cache the model templates of a repository live in; `None` is
    /// [`vlie_common::user_cache_dir`].
    cache_root: Option<PathBuf>,
    init_script_root: Option<PathBuf>,
    /// The sink each progress and warning line goes to in place of
    /// `tracing`, such as stderr in `vlie sync`; `None` logs them through
    /// `tracing`.
    progress: Option<SyncProgress>,
    /// Hook notified right before an automatic sync launches a build tool.
    on_start: Option<SyncStartHook>,
    /// The sync stops once any of these is set.
    cancel: Vec<Arc<std::sync::atomic::AtomicBool>>,
    /// What the sync's lookups and build tools see of the client's
    /// environment.
    environment: SyncEnvironment,
    /// Hides the credentials the sync knows of in what its tools print.
    redactor: Redactor,
}

impl SyncOptions {
    /// The options of a plain sync of the build at `project_dir`.
    pub fn new(project_dir: PathBuf) -> Self {
        Self {
            project_dir,
            build_system: None,
            offline: false,
            settings: Default::default(),
            verbose: false,
            build: false,
            resync: false,
            timeout: DEFAULT_BUILD_TIMEOUT,
            capture_mode: CaptureMode::Enabled,
            capture: None,
            trust_policy: crate::TrustPolicy::UserList,
            trust_config_dir: None,
            cache_root: None,
            init_script_root: None,
            progress: None,
            on_start: None,
            cancel: Vec::new(),
            environment: SyncEnvironment::of_process(),
            redactor: Redactor::default(),
        }
    }

    pub(super) fn configured(&self, root: &std::path::Path) -> Result<Self, SyncError> {
        let mut options = self.clone();
        let mut settings = crate::config::load_sync_from(root)?;
        settings.timeout_secs = self.settings.timeout_secs.or(settings.timeout_secs);
        settings.offline = self.settings.offline.or(settings.offline);
        settings.maven.daemon = self.settings.maven.daemon.or(settings.maven.daemon);
        if !self.settings.maven.profiles.is_empty() {
            settings
                .maven
                .profiles
                .clone_from(&self.settings.maven.profiles);
        }
        settings
            .maven
            .properties
            .extend(self.settings.maven.properties.clone());
        settings
            .gradle
            .properties
            .extend(self.settings.gradle.properties.clone());
        if !self.settings.gradle.init_scripts.is_empty() {
            settings
                .gradle
                .init_scripts
                .clone_from(&self.settings.gradle.init_scripts);
        }
        if !self.settings.bazel.targets.is_empty() {
            settings
                .bazel
                .targets
                .clone_from(&self.settings.bazel.targets);
        }
        if !self.settings.environment.is_empty() {
            settings.environment.clone_from(&self.settings.environment);
        }
        settings.validate()?;
        options.environment = self.environment.allowed(&settings.environment);
        options.redactor = Redactor::of(
            &options.environment,
            &settings.environment,
            settings
                .maven
                .properties
                .iter()
                .chain(&settings.gradle.properties),
            root,
        );
        options.offline = self
            .settings
            .offline
            .unwrap_or(self.offline || settings.offline.unwrap_or(false));
        options.timeout = if let Some(seconds) = self.settings.timeout_secs {
            Duration::from_secs(seconds)
        } else if self.timeout == DEFAULT_BUILD_TIMEOUT {
            settings
                .timeout_secs
                .map(Duration::from_secs)
                .unwrap_or(self.timeout)
        } else {
            self.timeout
        };
        if options.offline || settings.offline.is_some() {
            settings.offline = Some(options.offline);
        }
        options.init_script_root = Some(root.canonicalize().unwrap_or_else(|_| root.to_path_buf()));
        options.settings = settings;
        Ok(options)
    }

    pub(super) fn init_script_path(&self, script: &std::path::Path) -> PathBuf {
        self.init_script_root
            .as_deref()
            .unwrap_or(&self.project_dir)
            .join(script)
    }

    /// The digest of every setting that can change the model, with the
    /// property values their `Debug` form leaves out; `None` for the default
    /// settings.
    pub(super) fn settings_digest(&self) -> Option<String> {
        if self.settings == Default::default() && self.timeout == DEFAULT_BUILD_TIMEOUT {
            return None;
        }
        // Only an init script path that isn't Unicode doesn't serialize, and
        // the settings are refused for it before a build runs.
        let settings =
            serde_json::to_vec(&self.settings).unwrap_or_else(|error| error.to_string().into());
        let mut digest = blake3::Hasher::new();
        digest.update(&settings);
        digest.update(&self.timeout.as_nanos().to_le_bytes());
        Some(digest.finalize().to_hex().to_string())
    }

    /// Keep the model templates under `dir` instead of the user cache.
    pub fn with_cache_root(mut self, dir: PathBuf) -> Self {
        self.cache_root = Some(dir);
        self
    }

    pub(super) fn cache_root(&self) -> PathBuf {
        self.cache_root
            .clone()
            .unwrap_or_else(vlie_common::user_cache_dir)
    }

    /// Run the sync in `environment` in place of this process's.
    pub fn with_environment(mut self, environment: SyncEnvironment) -> Self {
        self.environment = environment;
        self
    }

    /// Add what `import` names to the sync's environment.
    ///
    /// # Errors
    ///
    /// [`SyncError::Environment`] when the file or the shell gives none.
    pub fn import_environment(mut self, import: &EnvironmentImport) -> Result<Self, SyncError> {
        if *import != EnvironmentImport::default() {
            self.environment = self.environment.import(import, &self.project_dir)?;
        }
        Ok(self)
    }

    pub(super) fn sync_environment(&self) -> &SyncEnvironment {
        &self.environment
    }

    pub(super) fn redactor(&self) -> &Redactor {
        &self.redactor
    }

    /// Stop the sync when its caller sets `cancel`, or a flag an earlier call
    /// gave.
    pub fn cancellable(mut self, cancel: Arc<std::sync::atomic::AtomicBool>) -> Self {
        self.cancel.push(cancel);
        self
    }

    pub(super) fn cleanup_options(&self) -> Self {
        let mut options = self.clone();
        options.cancel.clear();
        options.settings = Default::default();
        options
    }

    pub(super) fn check_cancelled(&self) -> Result<(), SyncError> {
        if self
            .cancel
            .iter()
            .any(|flag| flag.load(std::sync::atomic::Ordering::SeqCst))
        {
            return Err(SyncError::Cancelled);
        }
        Ok(())
    }

    /// Hand each progress and warning line the sync reports to `sink` in
    /// place of `tracing` (REQ-9515, REQ-3983), such as stderr in the
    /// `vlie sync` command, so a command that also logs `tracing` to stderr
    /// shows each line once.
    pub fn with_progress(mut self, sink: impl Fn(&str) + Send + Sync + 'static) -> Self {
        self.progress = Some(SyncProgress(Arc::new(sink)));
        self
    }

    /// Notify `hook` immediately before [`ensure_model_current`](super::ensure_model_current)
    /// launches a build tool. Not called when the model is current, skipped,
    /// untrusted, reused from a template, or answered from a cached failure.
    pub fn with_on_start(mut self, hook: impl Fn(SyncStart) + Send + Sync + 'static) -> Self {
        self.on_start = Some(SyncStartHook(Arc::new(hook)));
        self
    }

    /// Notify the start hook, if any, that a build-tool sync is starting.
    pub(crate) fn notify_start(&self, start: SyncStart) {
        if let Some(hook) = &self.on_start {
            (hook.0)(start);
        }
    }

    /// Set how the caller's trust interacts with the per-user list.
    pub fn with_trust_policy(mut self, policy: crate::TrustPolicy) -> Self {
        self.trust_policy = policy;
        self
    }

    /// Override the per-user directory holding `trust.toml`.
    pub fn with_trust_config_dir(mut self, dir: PathBuf) -> Self {
        self.trust_config_dir = Some(dir);
        self
    }

    /// Hand an informational progress line to the progress sink, or log it
    /// through `tracing` when there is none.
    pub(crate) fn report_info(&self, message: &str) {
        let message = &*self.redactor.redact(message);
        match &self.progress {
            Some(sink) => (sink.0)(message),
            None => tracing::info!("{message}"),
        }
    }

    /// Hand a warning line to the progress sink, or log it through
    /// `tracing` when there is none.
    pub(crate) fn report_warn(&self, message: &str) {
        let message = &*self.redactor.redact(message);
        match &self.progress {
            Some(sink) => (sink.0)(message),
            None => tracing::warn!("{message}"),
        }
    }

    /// Compile the whole Maven project whatever its compile records and its
    /// processors say.
    pub fn build(mut self) -> Self {
        self.build = true;
        self
    }

    /// Resolve from the build tools' local caches only.
    pub fn offline(mut self) -> Self {
        self.offline = true;
        self.settings.offline = Some(true);
        self
    }

    /// Rebuild the model from the build tool alone, reusing nothing an
    /// earlier sync left.
    pub fn resync(mut self) -> Self {
        self.resync = true;
        self
    }

    /// Kill a build-tool invocation that runs longer than `timeout`.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Sync with `tool` whatever the build files name.
    pub fn build_system(mut self, tool: BuildTool) -> Self {
        self.build_system = Some(tool);
        self
    }

    /// Sync with `tool` when given, else with the tool the build files name.
    pub fn with_build_system(mut self, tool: Option<BuildTool>) -> Self {
        self.build_system = tool;
        self
    }

    /// Limit Bazel sync to `targets` (Bazel target patterns, replacing
    /// configured `[sync.bazel].targets`) (REQ-9521).
    pub fn with_bazel_targets(mut self, targets: Vec<String>) -> Self {
        self.settings.bazel.targets = targets;
        self
    }

    /// Resolve offline when `condition` holds.
    pub fn offline_if(mut self, condition: bool) -> Self {
        self.offline = condition;
        self.settings.offline = condition.then_some(true);
        self
    }

    /// Override workspace offline mode for one run when explicitly selected.
    pub fn with_offline_override(mut self, offline: Option<bool>) -> Self {
        self.settings.offline = offline;
        if let Some(offline) = offline {
            self.offline = offline;
        }
        self
    }

    /// Show the build tool's output when `condition` holds.
    pub fn verbose_if(mut self, condition: bool) -> Self {
        self.verbose = condition;
        self
    }

    /// Capture the build's javac diagnostics, or not.
    pub fn capture_mode(mut self, mode: CaptureMode) -> Self {
        self.capture_mode = mode;
        self
    }

    /// Rebuild from scratch when `condition` holds.
    pub fn resync_if(mut self, condition: bool) -> Self {
        self.resync = condition;
        self
    }
}

#[cfg(test)]
mod tests;
