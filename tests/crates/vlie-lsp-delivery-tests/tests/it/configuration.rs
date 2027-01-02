// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Configuration faults with no build file to show them on, and how often
//! the user is told of each.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use salsa::Setter;
use smol_str::SmolStr;
use vlie_diagnostics::DiagnosticKind::{IncompleteClasspath, MissingPlatformLibrary};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_lsp_delivery::Delivery;
use vlie_lsp_delivery::configuration::{ConfigurationNotices, descriptorless_configuration};
use vlie_lsp_delivery::descriptors::descriptor_reports;
use vlie_lsp_editor_state::working_set::ModuleWorkingSets;
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::diagnostics::Rendering;
use vlie_salsa::{
    AvailabilityLevel, Baseline, ClasspathCompleteness, ClasspathInput, CompilerOptions, JarEntry,
    ModuleAssignments, VlieDatabase,
};
use vlie_test_mocks::lsp::Wire;

use crate::support::{Workspace, sent, with_baseline};

/// The text of each `window/showMessage` that showing `found` sends, each
/// of which is a warning.
async fn shown(
    delivery: &mut Delivery,
    client: &Client,
    wire: &mut Wire,
    found: Vec<Diagnostic>,
) -> Vec<String> {
    delivery.show_configuration_notices(client, ConfigurationNotices(found));
    sent(client, wire)
        .await
        .iter()
        .filter(|message| message["method"] == "window/showMessage")
        .map(|message| {
            assert_eq!(message["params"]["type"], 2);
            message["params"]["message"].as_str().unwrap().to_owned()
        })
        .collect()
}

/// An in-memory workspace rooted at `root` whose classpath has no JDK, with an
/// optional workspace build descriptor.
fn loaded(root: &Path, descriptor: Option<PathBuf>) -> (VlieDatabase, ClasspathInput) {
    let mut db = VlieDatabase::new();
    let id = vlie_core::FileId::new(1);
    let path = root.join("A.java");
    vlie_salsa::apply_vfs_changes(
        &mut db,
        &[vlie_salsa::VfsChange::create(
            id,
            "class A {}".into(),
            vlie_core::Language::Java,
            vlie_core::logical_path(&path),
            salsa::Durability::MEDIUM,
        )],
    );
    let ws = vlie_salsa::Workspace::new(&db, Arc::from([id]));
    db.set_workspace_handle(ws);
    let mut descriptors = std::collections::BTreeMap::new();
    let mut by_file = std::collections::BTreeMap::new();
    if let Some(desc) = descriptor {
        let module = SmolStr::new("app");
        by_file.insert(id, module.clone());
        descriptors.insert(module, desc);
    }
    let opts = CompilerOptions::builder(
        Default::default(),
        Default::default(),
        Arc::default(),
        descriptors,
        Default::default(),
    )
    .new(&db);
    db.set_compiler_options(opts);
    let assignments = ModuleAssignments::builder(by_file, Default::default())
        .workspace_roots([vlie_core::logical_path(root)].into_iter().collect())
        .new(&db);
    db.set_module_assignments(assignments);
    let completeness = ClasspathCompleteness::new(&db, [id].into_iter().collect());
    db.set_classpath_completeness(completeness);
    let bare = ClasspathInput::new(&db, Vec::new().into());
    db.set_classpath(bare);
    db.set_availability(AvailabilityLevel::FullSemantic);
    (db, bare)
}

/// REQ-7514: a workspace without a JDK warns the user once while the fault
/// lasts and again when it returns. With a build file, the fault is a
/// diagnostic on that file, and the user isn't warned apart from it.
#[tokio::test]
async fn a_missing_platform_warns_once_until_the_fault_clears() {
    let root = Path::new("/virtual/delivery-config-missing-platform");
    let (mut db, bare) = loaded(root, None);
    let jdk = JarEntry::jdk_companion("rt.jar".into(), [1; 16]);
    let installed = ClasspathInput::new(&db, vec![jdk].into());
    let (client, mut wire) = Wire::capture();
    let mut delivery = Delivery::default();
    for (case, classpath, count) in [
        ("first", bare, 1),
        ("unchanged", bare, 0),
        ("cleared", installed, 0),
        ("returned", bare, 1),
    ] {
        db.set_classpath(classpath);
        let found = descriptorless_configuration(&db);
        let mut messages = shown(&mut delivery, &client, &mut wire, found).await;
        // The root has unknown dependencies as well.
        messages.retain(|text| text.starts_with("J33062: "));
        assert_eq!(messages.len(), count, "{case}: {messages:?}");
    }

    let (db, _) = loaded(root, Some(root.join("pom.xml")));
    assert_eq!(descriptorless_configuration(&db), []);
    let on_pom = descriptor_reports(
        &db,
        Rendering::default(),
        &BTreeSet::new(),
        &ModuleWorkingSets::default(),
    )
    .into_reports()
    .any(|(path, report)| {
        path.ends_with("pom.xml")
            && report
                .sources
                .iter()
                .any(|found| found.kind == MissingPlatformLibrary)
    });
    assert!(on_pom);
}

/// What `kind` says of `args`, the root or label and a detail.
fn fault(kind: DiagnosticKind, [root, detail]: [&str; 2]) -> Diagnostic {
    Diagnostic::of_compilation(kind, [root, detail].map(SmolStr::new))
}

/// A fault is one of a root, so more files with unknown dependencies don't
/// warn again, while another root does. What the platform lacks is part of
/// the fault, so a library that goes missing as well warns again.
#[tokio::test]
async fn a_fault_warns_again_only_when_it_is_another() {
    let (client, mut wire) = Wire::capture();
    let mut delivery = Delivery::default();
    let mut count = async |found: &[(DiagnosticKind, [&str; 2])]| {
        let found = found
            .iter()
            .map(|&(kind, args)| fault(kind, args))
            .collect();
        shown(&mut delivery, &client, &mut wire, found).await.len()
    };
    let one = (IncompleteClasspath, ["/one", "1"]);
    let jdk = (MissingPlatformLibrary, ["default", "JDK"]);
    assert_eq!(count(&[one, one, jdk]).await, 2, "reported twice at once");
    let more = (IncompleteClasspath, ["/one", "7"]);
    assert_eq!(count(&[more, jdk]).await, 0);
    let two = (IncompleteClasspath, ["/two", "7"]);
    assert_eq!(count(&[more, two, jdk]).await, 1);
    let both = (MissingPlatformLibrary, ["default", "JDK and Kotlin stdlib"]);
    assert_eq!(count(&[more, two, both]).await, 1);
    // The fault of the first root cleared for a while.
    assert_eq!(count(&[two, both]).await, 0);
    assert_eq!(count(&[more, two, both]).await, 1);
}

/// A workspace over `roots`, each with one Java file of unknown
/// dependencies, that has no JDK.
fn unsynced(roots: &[&str]) -> Workspace {
    let mut workspace = Workspace::new();
    let files: BTreeSet<_> = roots
        .iter()
        .map(|root| workspace.add(&format!("{root}/A.java"), "class A {}"))
        .collect();
    let db = &mut workspace.db;
    let input = vlie_salsa::Workspace::new(db, files.iter().copied().collect());
    db.set_workspace_handle(input);
    let assignments = ModuleAssignments::new(db, Default::default(), Default::default());
    assignments
        .set_workspace_roots(db)
        .to(roots.iter().map(|root| (*root).into()).collect());
    db.set_module_assignments(assignments);
    let completeness = ClasspathCompleteness::new(db, files);
    db.set_classpath_completeness(completeness);
    let classpath = ClasspathInput::new(db, Vec::new().into());
    db.set_classpath(classpath);
    workspace
}

/// The kind and the root or label of each fault found in `db`.
fn faults(db: &VlieDatabase) -> Vec<(DiagnosticKind, SmolStr)> {
    descriptorless_configuration(db)
        .into_iter()
        .map(|found| (found.kind, found.args[0].clone()))
        .collect()
}

/// A root whose module has a build file shows its fault there, and the
/// other roots still have theirs to tell.
#[test]
fn a_fault_with_a_build_file_is_left_to_it() {
    let mut workspace = unsynced(&["/one", "/two"]);
    let options = CompilerOptions::new(
        &workspace.db,
        Default::default(),
        Default::default(),
        Default::default(),
        [("first".into(), PathBuf::from("/one/pom.xml"))].into(),
        Arc::from([]),
    );
    workspace.db.set_compiler_options(options);
    assert_eq!(
        faults(&workspace.db),
        [
            (IncompleteClasspath, "/two".into()),
            (MissingPlatformLibrary, "default".into()),
        ]
    );
}

/// A baseline of the folder at `root` that records each of `recorded` as
/// the command line does for a folder without a build file, on its
/// `.vlie/project.json`.
fn recorded(root: &str, recorded: &[Diagnostic]) -> Baseline {
    let root = Path::new(root);
    let mut baseline = Baseline::new(root, root);
    for diagnostic in recorded {
        baseline.record(
            Path::new(".vlie/project.json"),
            diagnostic.code().to_owned(),
            &diagnostic.message(),
        );
    }
    baseline
}

/// REQ-1269: a folder's baseline hides the faults it records, and only
/// those of its own folder. A fault of a workspace of several folders is
/// about none of them, so the first folder's baseline decides.
#[test]
fn a_baseline_hides_the_faults_of_its_folder() {
    // The command line checks one folder, which the message names.
    let incomplete = |root| fault(IncompleteClasspath, [root, "9"]);
    let platform = |root| fault(MissingPlatformLibrary, [root, "JDK"]);
    let all = [
        (IncompleteClasspath, SmolStr::new("/one")),
        (IncompleteClasspath, SmolStr::new("/two")),
        (MissingPlatformLibrary, SmolStr::new("default")),
    ];
    for (case, one, two, hidden) in [
        ("no baseline records any", vec![], vec![], vec![]),
        ("a root's own", vec![incomplete("/one")], vec![], vec![0]),
        (
            "another root's",
            vec![],
            vec![incomplete("/two"), platform("/two")],
            vec![1],
        ),
        ("the workspace's", vec![platform("/one")], vec![], vec![2]),
        (
            "all",
            vec![incomplete("/one"), platform("/one")],
            vec![incomplete("/two")],
            vec![0, 1, 2],
        ),
    ] {
        let mut workspace = unsynced(&["/one", "/two"]);
        let configs = [("/one", one), ("/two", two)]
            .map(|(root, faults)| {
                let config = with_baseline(&mut workspace.db, recorded(root, &faults));
                (root.into(), config)
            })
            .into();
        workspace.db.set_diagnostics_configs(configs);
        let expected: Vec<_> = all
            .iter()
            .enumerate()
            .filter(|(index, _)| !hidden.contains(index))
            .map(|(_, fault)| fault.clone())
            .collect();
        assert_eq!(faults(&workspace.db), expected, "{case}");
    }
}

/// Without a configuration there is no baseline. A workspace of several
/// folders then has no root to take for its label, and its fault is told.
#[test]
fn faults_without_a_configured_folder_are_told() {
    for (roots, label) in [(&["/one"][..], "/one"), (&["/one", "/two"], "default")] {
        let workspace = unsynced(roots);
        let expected: Vec<_> = roots
            .iter()
            .map(|root| (IncompleteClasspath, SmolStr::new(root)))
            .chain([(MissingPlatformLibrary, label.into())])
            .collect();
        assert_eq!(faults(&workspace.db), expected, "{label}");
    }
}

/// Configuration notices with zero or one argument never panic out-of-bounds
/// during active-fault deduplication and still show once until cleared.
#[tokio::test]
async fn zero_and_single_argument_configuration_notices_deduplicate_without_panicking() {
    let (client, mut wire) = Wire::capture();
    let mut delivery = Delivery::default();
    let zero_args = Diagnostic::of_compilation(IncompleteClasspath, std::iter::empty::<SmolStr>());
    let one_arg = Diagnostic::of_compilation(MissingPlatformLibrary, [SmolStr::new("/only-root")]);
    assert_eq!(
        shown(
            &mut delivery,
            &client,
            &mut wire,
            vec![zero_args.clone(), one_arg.clone()]
        )
        .await
        .len(),
        2
    );
    assert_eq!(
        shown(&mut delivery, &client, &mut wire, vec![zero_args, one_arg])
            .await
            .len(),
        0
    );
}
