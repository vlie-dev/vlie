// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The order a diagnostics batch analyzes its files in, and what changes,
//! closes and the background budget do to a batch that runs.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::oneshot;
use vlie_analysis::{DriverEvent, Jobs};
use vlie_core::FileId;
use vlie_diagnostics::DiagnosticKind;
use vlie_ide_diagnostic_reports::Demand;
use vlie_lsp_delivery::{Analyzed, Batch, Delivery, Target};
use vlie_lsp_editor_state::working_set::ModuleWorkingSets;
use vlie_lsp_execution::{Lease, Resume, SnapshotAccess, SnapshotRequest, Snapshots};
use vlie_lsp_protocol::cancellation::revision_cancelled;
use vlie_lsp_protocol::uri_mapper::UriMapper;
use vlie_lsp_scheduling::priority::{Budget, PriorityLayer};
use vlie_lsp_scheduling::revisions::{Reruns, SnapshotVersion};
use vlie_lsp_scheduling::snapshots::SnapshotGuard;
use vlie_lsp_scheduling::superseding::CancelHandle;
use vlie_salsa::{AvailabilityLevel, VlieDatabase};

use crate::support::{Workspace, editor};

/// What a batch reported of its units, by their index in the plan.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Finished(usize),
    Cancelled(usize),
    Requeued(usize),
}

impl Outcome {
    fn of(event: &DriverEvent<'_>) -> Self {
        match event {
            DriverEvent::Finished(index, _) => Outcome::Finished(*index),
            DriverEvent::Cancelled(index) => Outcome::Cancelled(*index),
            DriverEvent::Requeued { cancelled } => Outcome::Requeued(*cancelled),
        }
    }
}

fn target(workspace: &Workspace, file: FileId, demand: Demand) -> Target {
    Target {
        file,
        views: workspace.vfs.ids_of(file),
        uri: vlie_lsp_protocol::uri::from_path(workspace.vfs.file_path(file)),
        version: (demand == Demand::Open).then_some(1),
        demand,
    }
}

/// A batch over the open `files`, one worker at a time.
fn open_batch(workspace: &Workspace, delivery: &Delivery, files: &[FileId]) -> Batch {
    let targets = files
        .iter()
        .map(|&file| target(workspace, file, Demand::Open))
        .collect();
    batch(delivery, targets, Jobs::Serial, None)
}

fn batch(delivery: &Delivery, targets: Vec<Target>, jobs: Jobs, budget: Option<Budget>) -> Batch {
    Batch::new(
        delivery,
        targets,
        jobs,
        budget,
        UriMapper::default(),
        ModuleWorkingSets::default(),
    )
}

/// Run `batch` on the one snapshot of `db`.
fn run(db: &VlieDatabase, batch: &Batch) -> (Option<Analyzed>, Vec<Outcome>) {
    let mut snapshots = Snapshots::new(db.clone(), &Lease::default());
    let first = batch.admitted(&mut snapshots).unwrap();
    let mut outcomes = Vec::new();
    let analyzed = batch.diagnostics_from(first, &mut snapshots, |_, _, event| {
        outcomes.push(Outcome::of(&event));
    });
    (analyzed, outcomes)
}

/// The document the user works in is analyzed first, then the other open
/// documents, then closed files, while the reports stay in target order.
#[test]
fn the_active_document_is_analyzed_first() {
    let mut workspace = Workspace::new();
    let [closed, open, active] =
        ["/w/A.java", "/w/b.kt", "/w/C.java"].map(|path| workspace.add(path, ""));
    let active_view = workspace.add_view(active, "/w/C.java", "");
    let targets = [
        (closed, Demand::PriorReport),
        (open, Demand::Open),
        (active, Demand::Open),
    ]
    .map(|(file, demand)| target(&workspace, file, demand));
    let order = |last_active| {
        let mut delivery = Delivery::default();
        delivery.last_active = last_active;
        let batch = batch(&delivery, targets.to_vec(), Jobs::Serial, None);
        let (analyzed, outcomes) = run(&workspace.db, &batch);
        let Analyzed { db, reports, .. } = analyzed.unwrap();
        let units: Vec<_> = reports
            .iter()
            .map(|report| report.unit.file_id(&db))
            .collect();
        assert_eq!(units, [closed, open, active, active_view]);
        outcomes
    };
    use Outcome::Finished;
    assert_eq!(
        order(Some(active)),
        [Finished(2), Finished(3), Finished(1), Finished(0)]
    );
    assert_eq!(
        order(None),
        [Finished(1), Finished(2), Finished(3), Finished(0)]
    );
    // A closed file is no more urgent for having been active last.
    assert_eq!(
        order(Some(closed)),
        [Finished(1), Finished(2), Finished(3), Finished(0)]
    );
}

/// Each unit belongs to the target one of whose views it is, also behind a
/// target the database holds no view of.
#[test]
fn a_plan_maps_each_unit_to_its_target() {
    let mut workspace = Workspace::new();
    let missing = workspace.name("/w/Missing.java");
    let [viewed, single] = ["/w/A.java", "/w/B.java"].map(|path| workspace.add(path, ""));
    workspace.add_view(viewed, "/w/A.java", "");
    let files = [missing, viewed, missing, single, missing];
    let batch = open_batch(&workspace, &Delivery::default(), &files);
    let (analyzed, _) = run(&workspace.db, &batch);
    let plan = analyzed.unwrap().plan;
    assert_eq!(plan.ranges, [0..0, 0..2, 2..2, 2..3, 3..3]);
    let owners: Vec<_> = (0..3).map(|unit| plan.owner(unit)).collect();
    assert_eq!(owners, [1, 1, 3]);
}

/// A batch with nothing to analyze still ends on a snapshot, which the
/// build files of a push are reported on.
#[test]
fn an_empty_batch_ends_on_its_snapshot() {
    let workspace = Workspace::new();
    let batch = open_batch(&workspace, &Delivery::default(), &[]);
    let (analyzed, outcomes) = run(&workspace.db, &batch);
    assert!(analyzed.unwrap().reports.is_empty());
    assert_eq!(outcomes, []);
}

/// A batch reports what the startup level of its first snapshot supports:
/// a type error needs the index, which the lower level has no part of.
#[test]
fn a_batch_reports_what_the_startup_level_supports() {
    for (level, expected) in [
        (AvailabilityLevel::OpenFilesParsed, [0, 0]),
        (AvailabilityLevel::FullSemantic, [1, 1]),
    ] {
        let mut db = VlieDatabase::new();
        db.set_availability(level);
        let mut workspace = Workspace::over(db);
        let files = [
            workspace.add("/w/A.java", "class A { int n = true; }"),
            workspace.add("/w/b.kt", "val n: Int = true"),
        ];
        let batch = open_batch(&workspace, &Delivery::default(), &files);
        let (analyzed, _) = run(&workspace.db, &batch);
        let found: Vec<_> = analyzed
            .unwrap()
            .reports
            .iter()
            .map(|report| report.diagnostics.len())
            .collect();
        assert_eq!(found, expected, "{level:?}");
    }
}

/// Run a batch over `files` on a thread of its own, hold it behind its
/// first unit until `change` has written to the database, and then answer
/// its asks for a newer snapshot at the version `change` returns.
async fn interrupted(
    workspace: &mut Workspace,
    delivery: &mut Delivery,
    files: &[FileId],
    change: impl FnOnce(&mut Workspace, &mut Delivery) -> SnapshotVersion,
) -> (Option<Analyzed>, Vec<Outcome>) {
    let (client, _wire, mut asks) = editor::<SnapshotRequest>();
    let identity = Arc::new(());
    let lease = Lease::default().resuming(Resume::new(
        client,
        identity.clone(),
        Reruns::AFTER_INTERNAL,
        SnapshotVersion::new(0, 0, 0, 0),
    ));
    let batch = open_batch(workspace, delivery, files);
    let mut snapshots = Snapshots::new(workspace.db.clone(), &lease);
    let (reached, first_unit) = std::sync::mpsc::channel();
    let (finish, mut finished) = oneshot::channel();
    let worker = std::thread::spawn(move || {
        let mut outcomes = Vec::new();
        let first = batch.admitted(&mut snapshots).unwrap();
        let analyzed = batch.diagnostics_from(first, &mut snapshots, |db, _, event| {
            outcomes.push(Outcome::of(&event));
            if outcomes.len() == 1 {
                reached.send(()).unwrap();
                while !revision_cancelled(db) {
                    std::thread::yield_now();
                }
            }
        });
        let _ = finish.send((analyzed, outcomes));
    });
    first_unit.recv().unwrap();
    let version = change(workspace, delivery);
    let mut guard = SnapshotGuard::default();
    let ran = loop {
        tokio::select! {
            ran = &mut finished => break ran.unwrap(),
            Some(ask) = asks.recv() => ask.deliver(&identity, SnapshotAccess {
                db: &workspace.db,
                guard: &mut guard,
                version,
            }),
        }
    };
    worker.join().unwrap();
    ran
}

/// SPC-0262: an internal change that cancels a batch starts it again on
/// the new revision, all of it, so no report of the old one is delivered.
#[tokio::test]
async fn an_interrupted_batch_resumes_on_the_new_revision() {
    let mut workspace = Workspace::new();
    let mut delivery = Delivery::default();
    let java = workspace.add("/w/A.java", "class A {}");
    let kotlin = workspace.add("/w/b.kt", "val n: Int = 1");
    let (analyzed, outcomes) = interrupted(
        &mut workspace,
        &mut delivery,
        &[java, kotlin],
        |workspace, _| {
            workspace.edit(java, "class A { int n = true; }");
            SnapshotVersion::new(1, 0, 0, 1)
        },
    )
    .await;
    assert_eq!(
        outcomes,
        [
            Outcome::Finished(0),
            Outcome::Cancelled(1),
            Outcome::Requeued(1),
            Outcome::Finished(0),
            Outcome::Finished(1),
        ]
    );
    let Analyzed { db, reports, .. } = analyzed.unwrap();
    assert_eq!(
        reports[0].unit.content(&db).as_ref(),
        "class A { int n = true; }"
    );
    let found: Vec<_> = reports
        .iter()
        .map(|report| report.diagnostics.len())
        .collect();
    assert_eq!(found, [1, 0]);
}

/// SPC-0262: an edit drops the batch it cancels, because its own debounce
/// does the work again, and a reload does, because the batch holds file ids
/// of the old file table.
#[tokio::test]
async fn an_edit_or_a_reload_ends_the_batch_it_cancels() {
    for (change, version) in [
        ("edit", SnapshotVersion::new(0, 0, 0, 1)),
        ("reload", SnapshotVersion::new(1, 1, 0, 1)),
    ] {
        let mut workspace = Workspace::new();
        let mut delivery = Delivery::default();
        let files = ["/w/A.java", "/w/b.kt"].map(|path| workspace.add(path, ""));
        let (analyzed, outcomes) =
            interrupted(&mut workspace, &mut delivery, &files, |workspace, _| {
                workspace.edit(files[0], "\n");
                version
            })
            .await;
        assert!(analyzed.is_none(), "{change}");
        assert_eq!(
            outcomes,
            [
                Outcome::Finished(0),
                Outcome::Cancelled(1),
                Outcome::Requeued(1),
            ],
            "{change}"
        );
    }
}

/// REQ-9907: a close that takes a file out of what delivery analyzes ends
/// a batch planned before it between two rounds, though the change would
/// have let the batch go on.
#[tokio::test]
async fn a_withdrawn_file_ends_an_interrupted_batch() {
    let mut workspace = Workspace::new();
    let mut delivery = Delivery::default();
    let files = ["/w/A.java", "/w/b.kt"].map(|path| workspace.add(path, ""));
    let (analyzed, outcomes) = interrupted(
        &mut workspace,
        &mut delivery,
        &files,
        |workspace, delivery| {
            workspace.edit(files[0], "\n");
            delivery.withdraw();
            SnapshotVersion::new(1, 0, 0, 1)
        },
    )
    .await;
    assert!(analyzed.is_none());
    assert_eq!(outcomes.last(), Some(&Outcome::Requeued(1)));
}

/// REQ-9907: a batch that waited to start is refused once a close withdrew
/// a file, and so is the batch over its uncached targets. One planned after
/// the close runs.
#[test]
fn a_batch_planned_before_a_close_never_starts() {
    let workspace = Workspace::new();
    let mut delivery = Delivery::default();
    let waiting = open_batch(&workspace, &delivery, &[]);
    let partition = waiting.with_targets(Vec::new());
    let admitted = |batch: &Batch| {
        let mut snapshots = Snapshots::new(workspace.db.clone(), &Lease::default());
        batch.admitted(&mut snapshots).is_some()
    };
    assert!(admitted(&waiting));
    delivery.withdraw();
    let planned = open_batch(&workspace, &delivery, &[]);
    for (case, batch, expected) in [
        ("waiting", &waiting, false),
        ("its partition", &partition, false),
        (
            "its later partition",
            &waiting.with_targets(Vec::new()),
            false,
        ),
        ("planned after", &planned, true),
    ] {
        assert_eq!(admitted(batch), expected, "{case}");
    }
}

/// A run that a newer one superseded takes no snapshot.
#[test]
fn a_superseded_run_is_not_admitted() {
    let workspace = Workspace::new();
    let batch = open_batch(&workspace, &Delivery::default(), &[]);
    let cancel = CancelHandle::untracked();
    let lease = Lease::new(Some(cancel.clone()), None);
    let mut snapshots = Snapshots::new(workspace.db, &lease);
    cancel.cancel_work();
    assert!(batch.admitted(&mut snapshots).is_none());
}

/// A batch over fewer files analyzes those under everything else the first
/// one captured: here its active document and its stale build files.
#[test]
fn a_partition_keeps_what_its_batch_captured() {
    let mut workspace = Workspace::new();
    let files = ["/w/A.java", "/w/B.java", "/w/C.java"].map(|path| workspace.add(path, ""));
    let mut delivery = Delivery::default();
    delivery.last_active = Some(files[2]);
    delivery.stale = Arc::new([PathBuf::from("/w/pom.xml")].into());
    let whole = open_batch(&workspace, &delivery, &files);
    delivery.last_active = None;
    delivery.stale = Arc::default();
    let targets = [files[0], files[2]].map(|file| target(&workspace, file, Demand::Open));
    let partition = whole.with_targets(targets.into());
    let (analyzed, outcomes) = run(&workspace.db, &partition);
    assert_eq!(outcomes, [Outcome::Finished(1), Outcome::Finished(0)]);
    let build_files: Vec<_> = partition
        .descriptors(&analyzed.unwrap().db)
        .into_reports()
        .map(|(path, report)| (path, report.sources[0].kind))
        .collect();
    assert_eq!(
        build_files,
        [(
            PathBuf::from("/w/pom.xml"),
            DiagnosticKind::ProjectModelStale
        )]
    );
}

/// The budget of a scheduler with `slots` background permits.
fn budget(slots: usize) -> Budget {
    let scheduler = vlie_runtime::scheduler::Scheduler::new(4, slots).unwrap();
    PriorityLayer::shared(&scheduler).budget()
}

/// SPC-0260: a batch holds one permit for each worker beside its own
/// thread, never more workers than units or than it was configured for, and
/// gives them back when it ends.
#[test]
fn a_batch_holds_permits_for_its_workers_while_it_runs() {
    let mut workspace = Workspace::new();
    let files: Vec<_> = (0..3)
        .map(|n| workspace.add(&format!("/w/A{n}.java"), ""))
        .collect();
    for (case, jobs, units, expected) in [
        ("as many as units", Jobs::pool(4), 3, 2),
        ("as configured", Jobs::pool(2), 3, 1),
        ("one unit", Jobs::pool(4), 1, 0),
        ("serial", Jobs::Serial, 3, 0),
    ] {
        let budget = budget(6);
        let targets = files[..units]
            .iter()
            .map(|&file| target(&workspace, file, Demand::Open))
            .collect();
        let batch = batch(&Delivery::default(), targets, jobs, Some(budget.clone()));
        let mut snapshots = Snapshots::new(workspace.db.clone(), &Lease::default());
        let first = batch.admitted(&mut snapshots).unwrap();
        let mut held = Vec::new();
        batch
            .diagnostics_from(first, &mut snapshots, |_, _, _| held.push(budget.taken()))
            .unwrap();
        assert_eq!(held, vec![expected; units], "{case}");
        assert_eq!(budget.taken(), 0, "{case}");
    }
}

/// A batch whose caller panics gives its permits back, or each such panic
/// would leave less of the budget for the session.
#[test]
fn an_unwinding_batch_returns_its_permits() {
    let mut workspace = Workspace::new();
    let targets: Vec<_> = ["/w/A.java", "/w/B.java"]
        .map(|path| workspace.add(path, ""))
        .map(|file| target(&workspace, file, Demand::Open))
        .into();
    let budget = budget(6);
    let batch = batch(
        &Delivery::default(),
        targets,
        Jobs::pool(2),
        Some(budget.clone()),
    );
    let mut snapshots = Snapshots::new(workspace.db, &Lease::default());
    let first = batch.admitted(&mut snapshots).unwrap();
    let mut held = 0;
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        batch.diagnostics_from(first, &mut snapshots, |_, _, _| {
            held = budget.taken();
            std::panic::resume_unwind(Box::new("rendering failed"));
        })
    }));
    assert!(unwound.is_err());
    assert_eq!(held, 1);
    assert_eq!(budget.taken(), 0);
}
