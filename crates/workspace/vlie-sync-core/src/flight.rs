// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The builds one attempt of a sync reads its model from, between their
//! snapshot and the publication of the model.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::config::ProjectConfig;
use vlie_sync_inputs::inputs::BuildFiles;
use super::options::SyncError;
use super::run::{self, RunRecord, RunState, SyncLockGuard};

/// One build root a sync's model is read from, the outermost or a nested
/// one, from the snapshot of its build files until the model is published.
pub(super) struct BuildInFlight {
    pub(super) root: PathBuf,
    /// The lock on a nested root, which the sync holds beside the outermost
    /// root's so no direct sync of the nested build reads or removes its raw
    /// model meanwhile. The caller holds the outermost root's.
    pub(super) _lock: Option<SyncLockGuard>,
    /// The model that names the build files the walk alone doesn't find: the
    /// one published at this root when the sync began, or the one an
    /// attempt before this one built.
    pub(super) names_inputs: Option<ProjectConfig>,
    /// The build files as they were before the build tool started.
    pub(super) inputs: BuildFiles,
    /// The run's record at this root.
    pub(super) record: RunRecord,
    /// The raw model file a Gradle build leaves until the model is
    /// published.
    pub(super) raw_output: Option<PathBuf>,
    /// Where a nested build stands, for another parent that references it.
    pub(super) outcome: BuildOutcome,
}

/// Where a build an attempt reads stands.
pub(super) enum BuildOutcome {
    /// It is being built, or it is the outermost one.
    Running,
    /// It gave this model.
    Built(Box<ProjectConfig>),
    /// It failed with this message.
    Failed(String),
}

/// The builds one attempt of a sync reads its model from, the outermost
/// first. Nothing of the model is in `.vlie/project.json` yet, so a reader
/// that arrives while the sync runs still sees the last published model and
/// its hashes, and waits on `.vlie/sync.lock` (REQ-0678).
pub struct InFlight {
    /// When the attempt began, before any build file was read.
    pub(crate) started: SystemTime,
    /// Whether a build's model was recovered from an interrupted run, which
    /// began before `started`.
    pub(crate) recovered: bool,
    pub(crate) builds: Vec<BuildInFlight>,
}

impl InFlight {
    /// An attempt that begins now.
    #[must_use]
    pub fn starting() -> Self {
        Self {
            started: SystemTime::now(),
            recovered: false,
            builds: Vec::new(),
        }
    }

    /// An earlier visit to a build that more than one parent references.
    pub(super) fn visited(&self, root: &Path) -> Option<&BuildInFlight> {
        self.builds
            .iter()
            .find(|build| vlie_project_model::trust::same_canonical_root(&build.root, root))
    }

    /// Whether the model describes the build files as they are: each build's
    /// files are still what its tool began with, by their digests, and every
    /// file of `after`, the files the finished model names, that no build's
    /// snapshot held is older than the attempt. A recovered model began
    /// before the attempt, so nothing vouches for such a file beside it.
    pub(super) fn inputs_held(&self, after: &BuildFiles) -> bool {
        let unchanged = self.builds.iter().all(|build| {
            BuildFiles::read(&build.root, build.names_inputs.as_ref()) == build.inputs
        });
        let snapshots = self.builds.iter().map(|build| &build.inputs);
        unchanged
            && if self.recovered {
                after.held_by(snapshots)
            } else {
                after.unheld_older_than(snapshots, self.started)
            }
    }

    /// The model is published: each raw model goes, the outermost root's
    /// record says so, and a nested root, which got no model of its own,
    /// keeps no record.
    ///
    /// The model on disk is the result, and the record only tells a sync
    /// that waited for this one that it may take it. A record that can't be
    /// rewritten is therefore removed, so the waiting sync runs its own
    /// build; one that can't be removed either stays `running`, which no
    /// sync takes for a result and, with the raw models gone, no sync
    /// recovers from.
    pub(super) fn settle_published(self) {
        for (index, build) in self.builds.iter().enumerate() {
            if let Some(raw_output) = &build.raw_output {
                crate::raw_files::remove_raw_files(raw_output);
            }
            let published = build.record.in_state(RunState::Published);
            if index > 0 || run::write_run(&build.root, &published).is_err() {
                run::remove_run(&build.root);
            }
        }
    }

    /// The model is discarded: no raw model of the attempt may stand in for
    /// a build run.
    pub(super) fn discard(&self) {
        for raw_output in self.builds.iter().filter_map(|b| b.raw_output.as_ref()) {
            crate::raw_files::remove_raw_files(raw_output);
        }
    }

    /// Record that the sync failed with `err` on the build files the
    /// outermost build began with, and return the error the sync ends with:
    /// `err`, or one that also says the record couldn't be written. A model
    /// that broke a rule is discarded with its raw models, which a later
    /// sync would otherwise recover into the same model. An error that says
    /// nothing of the build files is recorded nowhere, and the run's record
    /// stays `running`, as an interrupted one's does.
    pub(super) fn record_failure(self, err: SyncError) -> SyncError {
        if !tells_of_build_files(&err) {
            return err;
        }
        let Some(outermost) = self.builds.first() else {
            return err;
        };
        if matches!(err, SyncError::InvalidModel(_)) {
            self.discard();
        }
        let failed = outermost.record.in_state(RunState::Failed {
            error: err.to_string(),
        });
        match run::write_run(&outermost.root, &failed) {
            Ok(()) => err,
            Err(record_error) => SyncError::FailureUnrecorded {
                failure: err.to_string(),
                record_error,
            },
        }
    }
}

/// Whether a sync of the same build files would fail with `err` again, so a
/// record of it answers for one. A refusal, a cancellation, a root without a
/// build, a missing tool or JVM and a wrapper that may not be run all end
/// while the build files stay as they are: the user trusts the root, asks
/// again, installs the tool or changes the wrapper's mode.
fn tells_of_build_files(err: &SyncError) -> bool {
    !matches!(
        err,
        SyncError::Untrusted { .. }
            | SyncError::Cancelled
            | SyncError::NoBuild
            | SyncError::NoGradle
            | SyncError::NoMaven
            | SyncError::NoBazel
            | SyncError::NoJvm
            | SyncError::WrapperNotExecutable { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-0678: installing a missing tool changes no build file, so its
    /// absence isn't recorded as a failure of them.
    #[test]
    fn only_a_failure_of_the_build_is_recorded() {
        for err in [
            SyncError::Untrusted {
                build_tool: "Maven",
            },
            SyncError::Cancelled,
            SyncError::NoBuild,
            SyncError::NoGradle,
            SyncError::NoMaven,
            SyncError::NoBazel,
            SyncError::NoJvm,
            SyncError::WrapperNotExecutable {
                path: "gradlew".into(),
                reason: std::io::ErrorKind::PermissionDenied.into(),
            },
        ] {
            assert!(!tells_of_build_files(&err), "{err:?}");
        }
        assert!(tells_of_build_files(&SyncError::GradleFailed("x".into())));
        assert!(tells_of_build_files(&SyncError::ParseError("x".into())));
    }
}
