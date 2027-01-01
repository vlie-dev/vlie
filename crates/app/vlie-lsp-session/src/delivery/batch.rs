// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The diagnostics batch push and workspace pulls run: the files it
//! reports on, the units it analyzes in which order, and the workers the
//! background budget lets it run (REQ-1300, REQ-8796). A batch a change
//! cancels goes on inside its run on the newer snapshots the executor
//! grants, so the stages whose dependencies remain valid come back as
//! memo hits (REQ-9887).

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gen_lsp_types::Uri;
use vlie_analysis::{DriverEvent, Jobs, Resumed, Schedule, UnitReport};
use vlie_core::FileId;
use vlie_ide_diagnostic_reports::Demand;
use vlie_salsa::{SourceFile, VlieDatabase};

use crate::diagnostics::{
    Descriptors, FileReport, Rendering, descriptor_reports_in, file_diagnostics_from_reports,
};
use crate::executor::Snapshots;
use crate::server::{ModuleWorkingSets, ServerState, UriMapper};
use vlie_lsp_scheduling::priority::{Budget, Workers};

/// One file a batch reports on, with the views it analyzes.
#[derive(Clone)]
pub struct Target {
    pub file: FileId,
    pub views: Vec<FileId>,
    pub uri: Uri,
    pub version: Option<i32>,
    /// Why the file receives full-CST diagnostics (REQ-1837).
    pub demand: Demand,
}

/// Main-loop inputs captured for one snapshot job.
pub struct Batch {
    pub targets: Vec<Target>,
    active: Option<FileId>,
    /// The workers the configuration asks for, which the batch runs as
    /// far as `budget` has permits free (REQ-1300).
    jobs: Jobs,
    budget: Option<Budget>,
    pub rendering: Rendering,
    uris: UriMapper,
    stale: Arc<BTreeSet<PathBuf>>,
    working_sets: ModuleWorkingSets,
    admission: Admission,
}

/// Whether what delivery admitted when a batch was planned is still
/// admitted: no close has taken a file out of delivery since (REQ-9907).
#[derive(Clone)]
struct Admission {
    withdrawals: Arc<AtomicU64>,
    planned: u64,
}

impl Admission {
    fn holds(&self) -> bool {
        self.withdrawals.load(Ordering::Acquire) == self.planned
    }
}

/// Each target owns one contiguous range of units, in physical-view order.
pub struct Plan {
    units: Vec<SourceFile>,
    pub ranges: Vec<Range<usize>>,
    schedule: Schedule,
}

impl Plan {
    /// The target that owns the unit at `index`.
    pub fn owner(&self, index: usize) -> usize {
        self.ranges.partition_point(|range| range.end <= index)
    }
}

/// A batch that ran to the end: its plan, and the reports of the round that
/// finished clean, with the snapshot that round ran on.
pub struct Analyzed {
    pub db: VlieDatabase,
    pub plan: Plan,
    pub reports: Vec<UnitReport>,
}

/// The session's job limit follows its initialization option, VLIE_JOBS,
/// project configuration, then machine parallelism (SPC-0130).
pub fn analysis_jobs(state: &ServerState) -> Jobs {
    vlie_analysis::resolve_jobs(
        state.requested_jobs,
        state.project_config().and_then(|c| c.analysis.jobs),
    )
    .0
}

impl Batch {
    pub fn new(state: &ServerState, targets: Vec<Target>) -> Self {
        Self {
            targets,
            active: state.delivery.last_active,
            jobs: analysis_jobs(state),
            budget: state.background.clone(),
            rendering: state.delivery.rendering,
            uris: state.uri_mapper(),
            stale: state.delivery.stale.clone(),
            working_sets: state.workspace.working_sets.module_selection(),
            admission: Admission {
                withdrawals: state.delivery.withdrawals.clone(),
                planned: state.delivery.withdrawals.load(Ordering::Acquire),
            },
        }
    }

    pub fn with_targets(&self, targets: Vec<Target>) -> Self {
        Self {
            targets,
            active: self.active,
            jobs: self.jobs,
            budget: self.budget.clone(),
            rendering: self.rendering,
            uris: self.uris.clone(),
            stale: self.stale.clone(),
            working_sets: self.working_sets.clone(),
            admission: self.admission.clone(),
        }
    }

    pub(super) fn plan(&self, db: &VlieDatabase) -> Plan {
        let mut units = Vec::new();
        let mut ranges = Vec::with_capacity(self.targets.len());
        let mut priority = Vec::new();
        let mut active = Vec::new();
        for target in &self.targets {
            let start = units.len();
            units.extend(target.views.iter().filter_map(|&id| db.lookup_file(id)));
            let range = start..units.len();
            if target.demand == Demand::Open {
                if Some(target.file) == self.active {
                    active.extend_from_slice(&units[range.clone()]);
                } else {
                    priority.extend_from_slice(&units[range.clone()]);
                }
            }
            ranges.push(range);
        }
        active.extend(priority);
        Plan {
            units,
            ranges,
            schedule: Schedule::PriorityFirst(active),
        }
    }

    /// Every unit of the batch analyzed on the run's `snapshots`, at the
    /// startup level the database had reached when the run started, with
    /// `events` seeing each unit's outcome, with the snapshot of its round
    /// and the plan, as the driver delivers it; `None` when the snapshots
    /// gave out before a round finished clean, or when a close withdrew a
    /// file from delivery before a round started, a start that waited
    /// included: the plan would analyze that file again, so the batch ends,
    /// and the close publishes the other documents anew.
    ///
    /// The plan is made on the first snapshot, and every round runs it: a
    /// round's snapshot comes only under the run's rerun rules and from the
    /// same storage, so its input handles remain valid.
    ///
    /// The batch runs on the permit of the request or job that calls it,
    /// which backs a round's snapshot, and each worker clones a handle of
    /// its own, so it runs only the workers the background budget has
    /// permits free for now, and returns them when it ends or unwinds: the
    /// handles a batch holds never outnumber the permits, and background
    /// work never holds more handles than the budget (REQ-1300, REQ-8796).
    pub(super) fn diagnostics(
        &self,
        snapshots: &mut Snapshots,
        events: impl FnMut(&VlieDatabase, &Plan, DriverEvent<'_>),
    ) -> Option<Analyzed> {
        let first = self.admitted(snapshots)?;
        self.diagnostics_from(first, snapshots, events)
    }

    /// The next of `snapshots`, or `None` once they give out or a close has
    /// withdrawn a file from delivery since the batch was planned. A snapshot
    /// is granted after the handlers before it have run, so the check after
    /// it sees every close its revision holds.
    pub fn admitted(&self, snapshots: &mut Snapshots) -> Option<VlieDatabase> {
        snapshots.next_snapshot().filter(|_| self.admission.holds())
    }

    /// Run the diagnostics batch starting from an already
    /// [admitted](Self::admitted) `first` snapshot so callers that
    /// partition cached and uncached targets reuse it.
    pub fn diagnostics_from(
        &self,
        first: VlieDatabase,
        snapshots: &mut Snapshots,
        mut events: impl FnMut(&VlieDatabase, &Plan, DriverEvent<'_>),
    ) -> Option<Analyzed> {
        let plan = self.plan(&first);
        // Only the stages the startup level supports: a type stage run before
        // the index and classpath load reports names it can't see yet.
        let level = first.availability();
        let wanted = self.jobs.threads().min(plan.units.len());
        let workers = self
            .budget
            .as_ref()
            .map_or_else(Workers::serial, |budget| budget.workers(wanted));
        let mut first = Some(first);
        let resumed = vlie_analysis::diagnostics_resuming(
            || first.take().or_else(|| self.admitted(snapshots)),
            &plan.units,
            &plan.schedule,
            workers.jobs(),
            level,
            |db, event| events(db, &plan, event),
        );
        drop(workers);
        let Resumed { db, reports } = resumed.ok()?;
        Some(Analyzed { db, plan, reports })
    }

    /// What goes on build files, on `db` (REQ-9997, REQ-1132).
    pub fn descriptors(&self, db: &VlieDatabase) -> Descriptors {
        descriptor_reports_in(db, self.rendering, &self.stale, &self.working_sets)
    }

    pub fn render(&self, db: &VlieDatabase, reports: &[UnitReport]) -> FileReport {
        file_diagnostics_from_reports(db, reports, self.rendering, &self.uris)
    }
}
