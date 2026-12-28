// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a sync is asked to do, and how it fails.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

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
    /// Maven, through the build's wrapper or the `mvn` on `PATH`.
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
    /// An existing project model could not be loaded.
    #[error(transparent)]
    ProjectConfig(#[from] super::model_file::ProjectConfigError),
    /// The model the sync built breaks a rule the loader enforces, so none was
    /// written: it would load as no model at all.
    #[error("the sync built a project model that breaks a rule, so none was written: {0}")]
    InvalidModel(#[from] super::refinement::ModelViolation),
    /// The caller and the user trust list did not authorize this build root.
    #[error(
        "this workspace isn't trusted, so its {build_tool} build won't run; \
         run 'vlie sync --trust' to trust it, or pass '--no-sync' to use the last synced model"
    )]
    Untrusted {
        /// Name of the build tool that would have run.
        build_tool: &'static str,
    },
    /// Both sync attempts observed changes to build inputs.
    #[error("the build files kept changing while the sync ran, so no model was written")]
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
    #[error("no Maven, Gradle, or Bazel build found")]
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
    /// The build tool needed the network to resolve the build and couldn't
    /// reach it (REQ-1140).
    #[error("network required but unavailable: {detail}; {}", network_hint(*offline))]
    NetworkUnavailable {
        /// The line of the build tool's output that names the failure.
        detail: String,
        /// Whether the sync already ran offline, so only building the
        /// project once can fill the caches.
        offline: bool,
    },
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

    /// The user-facing message for a workspace trust refusal.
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

/// What a sync that couldn't reach the network suggests: an offline sync,
/// which resolves from the local caches, unless it ran offline already, and
/// building the project once with its own tool, which fills them.
fn network_hint(offline: bool) -> &'static str {
    if offline {
        "build the project once with its own build tool so its dependencies are cached"
    } else {
        "run `vlie sync --offline` to resolve from the local caches, or build the project once \
         with its own build tool so its dependencies are cached"
    }
}

/// Facts about a build-tool sync that is about to start inside
/// [`ensure_model_current`](super::ensure_model_current).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SyncStart {
    /// Display name of the build tool (`"Gradle"` or `"Maven"`).
    pub build_tool: &'static str,
    /// Whether the workspace had no prior `.vlie/project.json`.
    pub first_sync: bool,
}

/// The sink a sync hands each human-readable progress and warning line
/// to, besides `tracing` (REQ-9515).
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
    pub capture: Option<super::capture::CaptureKit>,
    /// How caller trust and the per-user list authorize build roots.
    pub trust_policy: crate::TrustPolicy,
    /// Optional per-user configuration directory containing `trust.toml`.
    pub trust_config_dir: Option<PathBuf>,
    /// The user cache the model templates of a repository live in; `None` is
    /// [`vlie_common::user_cache_dir`].
    cache_root: Option<PathBuf>,
    init_script_root: Option<PathBuf>,
    /// The sink each progress and warning line goes to besides `tracing`,
    /// such as stderr in `vlie sync`; `None` logs them through `tracing` only.
    progress: Option<SyncProgress>,
    /// Hook notified right before an automatic sync launches a build tool.
    on_start: Option<SyncStartHook>,
    cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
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
            cancel: None,
        }
    }

    pub(super) fn configured(&self, root: &std::path::Path) -> Result<Self, SyncError> {
        let mut options = self.clone();
        let mut settings = crate::config::load_sync_from(root)?;
        settings.timeout_secs = self.settings.timeout_secs.or(settings.timeout_secs);
        settings.offline = self.settings.offline.or(settings.offline);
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
        settings.validate()?;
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

    pub(super) fn settings_digest(&self) -> Option<String> {
        if self.settings == Default::default() && self.timeout == DEFAULT_BUILD_TIMEOUT {
            return None;
        }
        Some(
            blake3::hash(format!("{:?} {:?}", self.settings, self.timeout).as_bytes())
                .to_hex()
                .to_string(),
        )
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

    /// Stop the sync when its caller sets `cancel`.
    pub fn cancellable(mut self, cancel: Arc<std::sync::atomic::AtomicBool>) -> Self {
        self.cancel = Some(cancel);
        self
    }

    pub(super) fn cleanup_options(&self) -> Self {
        let mut options = self.clone();
        options.cancel = None;
        options.settings = Default::default();
        options
    }

    pub(super) fn check_cancelled(&self) -> Result<(), SyncError> {
        if self
            .cancel
            .as_ref()
            .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::SeqCst))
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
        match &self.progress {
            Some(sink) => (sink.0)(message),
            None => tracing::info!("{message}"),
        }
    }

    /// Hand a warning line to the progress sink, or log it through
    /// `tracing` when there is none.
    pub(crate) fn report_warn(&self, message: &str) {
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

    /// Show the build tool's output.
    pub fn verbose(mut self) -> Self {
        self.verbose = true;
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
mod tests {
    use super::*;

    #[test]
    fn sync_options_builder() {
        let options = SyncOptions::new(PathBuf::from("/test"))
            .verbose_if(true)
            .offline_if(true)
            .resync_if(true)
            .timeout(Duration::from_secs(5))
            .with_build_system(Some(BuildTool::Gradle));

        assert!(options.verbose);
        assert!(options.offline);
        assert!(options.resync);
        assert_eq!(options.timeout, Duration::from_secs(5));
        assert_eq!(options.build_system, Some(BuildTool::Gradle));
    }

    #[test]
    fn configured_sync_options_are_overridden_for_one_run() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(".vlie.toml"),
            "[sync]\noffline = true\ntimeout_secs = 42\n",
        )
        .unwrap();
        let mut options = SyncOptions::new(dir.path().to_path_buf());
        let configured = options.configured(dir.path()).unwrap();
        assert!(configured.offline);
        assert_eq!(configured.timeout, Duration::from_secs(42));
        options.settings.offline = Some(false);
        options.settings.timeout_secs = Some(5);
        let overridden = options.configured(dir.path()).unwrap();
        assert!(!overridden.offline);
        assert_eq!(overridden.timeout, Duration::from_secs(5));
        assert!(
            SyncOptions::new(dir.path().to_path_buf())
                .configured(dir.path())
                .unwrap()
                .offline
        );
    }

    #[test]
    fn configured_sync_options_merge_lists_and_properties_without_changing_trust_root() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("nested");
        std::fs::create_dir(&nested).unwrap();
        std::fs::write(
            dir.path().join(".vlie.toml"),
            r#"
            [sync]
            offline = true
            [sync.maven]
            profiles = ["configured"]
            properties = { shared = "config", keep = "maven" }
            [sync.gradle]
            properties = { shared = "config", keep = "gradle" }
            init_scripts = ["configured.gradle"]
            [sync.bazel]
            targets = ["//configured/..."]
        "#,
        )
        .unwrap();
        let mut options = SyncOptions::new(dir.path().to_path_buf())
            .offline_if(false)
            .with_trust_policy(crate::TrustPolicy::ClientTrusted)
            .with_bazel_targets(vec!["//override/...".into()]);
        options.settings.maven.profiles = vec!["override".into()];
        options
            .settings
            .maven
            .properties
            .insert("shared".into(), "override".into());
        options
            .settings
            .gradle
            .properties
            .insert("shared".into(), "override".into());
        options.settings.gradle.init_scripts = vec!["override.gradle".into()];
        let configured = options.configured(&nested).unwrap();
        assert_eq!(configured.project_dir, dir.path());
        assert!(super::super::ensure_workspace_trusted(&nested, &configured, "Gradle").is_ok());
        assert!(configured.offline);
        assert_eq!(configured.settings.offline, Some(true));
        assert_eq!(configured.settings.maven.profiles, ["override"]);
        assert_eq!(configured.settings.maven.properties["shared"], "override");
        assert_eq!(configured.settings.maven.properties["keep"], "maven");
        assert_eq!(configured.settings.gradle.properties["shared"], "override");
        assert_eq!(configured.settings.gradle.properties["keep"], "gradle");
        assert_eq!(
            configured.settings.gradle.init_scripts,
            [PathBuf::from("override.gradle")]
        );
        assert_eq!(configured.settings.bazel.targets, ["//override/..."]);
        assert_eq!(
            configured.init_script_path(std::path::Path::new("override.gradle")),
            nested.canonicalize().unwrap().join("override.gradle")
        );
        assert_eq!(configured.cleanup_options().settings, Default::default());
        std::fs::write(dir.path().join(".vlie.toml"), "[sync]\noffline = false").unwrap();
        options.offline = true;
        let configured = options.configured(&nested).unwrap();
        assert!(configured.offline);
        assert_eq!(configured.settings.offline, Some(true));
    }

    #[test]
    fn sync_options_defaults() {
        let options = SyncOptions::new(PathBuf::from("/test"));
        assert!(!options.verbose);
        assert!(!options.offline);
        assert!(!options.resync);
        assert_eq!(options.timeout, DEFAULT_BUILD_TIMEOUT);
        assert!(options.build_system.is_none());
        assert_eq!(options.capture_mode, CaptureMode::Enabled);
    }

    /// REQ-6951: capture is on unless the caller turns it off.
    #[test]
    fn capture_mode_follows_the_callers_choice() {
        assert_eq!(CaptureMode::from_enabled(true), CaptureMode::Enabled);
        assert_eq!(CaptureMode::from_enabled(false), CaptureMode::Disabled);
        let options = SyncOptions::new(PathBuf::from("/test")).capture_mode(CaptureMode::Disabled);
        assert_eq!(options.capture_mode, CaptureMode::Disabled);
    }

    /// REQ-9515: each progress and warning line reaches the sink, in the
    /// order the sync reported them.
    #[test]
    fn sync_options_progress_sink_receives_info_and_warnings_in_order() {
        let lines = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let sink = Arc::clone(&lines);
        let options = SyncOptions::new(PathBuf::from("."))
            .with_progress(move |line| sink.lock().push(line.to_owned()));
        options.report_info("Maven run: help:effective-pom, 1.2 s");
        options.report_warn("Warning: partial sync");
        assert_eq!(
            *lines.lock(),
            vec![
                "Maven run: help:effective-pom, 1.2 s".to_string(),
                "Warning: partial sync".to_string(),
            ]
        );
    }

    /// REQ-0678: the start hook receives the build tool and first-sync flag.
    #[test]
    fn sync_options_on_start_hook_receives_start_event() {
        let events = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let options = SyncOptions::new(PathBuf::from("."))
            .with_on_start(move |start| sink.lock().push(start));
        options.notify_start(SyncStart {
            build_tool: "Gradle",
            first_sync: false,
        });
        options.notify_start(SyncStart {
            build_tool: "Maven",
            first_sync: true,
        });
        assert_eq!(
            *events.lock(),
            vec![
                SyncStart {
                    build_tool: "Gradle",
                    first_sync: false,
                },
                SyncStart {
                    build_tool: "Maven",
                    first_sync: true,
                },
            ]
        );
    }

    /// REQ-1141: a sync that finds no build tool says how to get one.
    #[test]
    fn a_missing_build_tool_says_how_to_get_one() {
        assert!(SyncError::NoGradle.to_string().contains("`gradle wrapper`"));
        assert!(SyncError::NoMaven.to_string().contains("install Maven"));
    }

    /// REQ-1140: a sync that couldn't reach the network suggests an offline
    /// sync, unless it was one, and building the project once.
    #[test]
    fn a_network_failure_suggests_an_offline_sync_or_a_build() {
        let online = SyncError::NetworkUnavailable {
            detail: "java.net.UnknownHostException: repo.example".into(),
            offline: false,
        }
        .to_string();
        assert!(online.starts_with("network required but unavailable: java.net."));
        assert!(online.contains("`vlie sync --offline`"), "{online}");
        assert!(online.contains("build the project once"), "{online}");
        let offline = SyncError::NetworkUnavailable {
            detail: "No cached version of a:b:1 available for offline mode.".into(),
            offline: true,
        }
        .to_string();
        assert!(!offline.contains("--offline"), "{offline}");
        assert!(offline.contains("build the project once"), "{offline}");
    }

    /// REQ-1130: a timeout names the tool and how long it ran.
    #[test]
    fn a_timeout_names_the_tool_and_its_duration() {
        let message = SyncError::Timeout {
            tool: BuildTool::Maven,
            after: Duration::from_secs(90),
        }
        .to_string();
        assert_eq!(message, "Maven did not finish within 90 s and was killed");
    }
}
