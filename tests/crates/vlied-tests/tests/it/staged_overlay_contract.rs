// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_salsa::CallCancellation;
use vlie_salsa::Db as _;
use vlied_check::CheckError;
use vlied_script_commands::overlay::{MEMBERSHIP_LOOKUPS, staged::*};

#[test]
fn staged_file_membership_work_is_linear_for_existing_edits() {
    let _cache = crate::engine_test_cache();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let mut changes = Vec::new();
    for index in 0..16 {
        let (path, before, after) = if index % 2 == 0 {
            (
                root.join(format!("J{index}.java")),
                format!("class J{index} {{}}"),
                format!("class J{index} {{ int x = 1; }}"),
            )
        } else {
            (
                root.join(format!("K{index}.kt")),
                format!("class K{index}"),
                format!("class K{index} {{ val x = 1 }}"),
            )
        };
        std::fs::write(&path, before).unwrap();
        changes.push(vlie_script::StagedChange::Edit {
            path: path.clone(),
            new_path: path,
            text: Arc::from(after),
        });
    }
    let new_path = root.join("New.java");
    changes.push(vlie_script::StagedChange::Create {
        path: new_path.clone(),
        text: Arc::from("class New {}"),
    });
    changes.push(vlie_script::StagedChange::Edit {
        path: new_path.clone(),
        new_path: new_path.clone(),
        text: Arc::from("class New { int x = 1; }"),
    });
    let recreated = root.join("J0.java");
    changes.push(vlie_script::StagedChange::Delete(recreated.clone()));
    changes.push(vlie_script::StagedChange::Create {
        path: recreated.clone(),
        text: Arc::from("class Recreated {}"),
    });
    let renamed = root.join("Renamed.kt");
    let old_name = root.join("K1.kt");
    changes.push(vlie_script::StagedChange::Edit {
        path: old_name.clone(),
        new_path: renamed.clone(),
        text: Arc::from("class Renamed"),
    });
    let (loaded, _) = vlied_check::load(root, None, Some(1), None, &mut |_| {}).unwrap();
    let mut draft = vlie_salsa::AnalysisDraft::from_workspace(&loaded.db);
    let mut vfs = loaded.vfs.clone();
    MEMBERSHIP_LOOKUPS.with(|count| count.set(0));
    let (records, touched) =
        apply_staged_changes(&mut draft, &mut vfs, &loaded.layout, &changes).unwrap();
    let db = draft.database();
    // A rename records both the removal and the new physical path.
    assert_eq!(records.len(), changes.len() + 1);
    assert_eq!(touched.len(), 18);
    let source = db.lookup_file(vfs.lookup(&new_path).unwrap()).unwrap();
    assert_eq!(source.content(db).as_ref(), "class New { int x = 1; }");
    assert_eq!(db.workspace().unwrap().files(db).len(), 17);
    let recreated_source = db.lookup_file(vfs.lookup(&recreated).unwrap()).unwrap();
    assert_eq!(recreated_source.content(db).as_ref(), "class Recreated {}");
    let renamed_source = db.lookup_file(vfs.lookup(&renamed).unwrap()).unwrap();
    assert_eq!(renamed_source.content(db).as_ref(), "class Renamed");
    assert!(
        !db.workspace()
            .unwrap()
            .files(db)
            .iter()
            .any(|&id| vfs.file_path(id) == old_name)
    );
    assert!(MEMBERSHIP_LOOKUPS.with(std::cell::Cell::get) <= 2 * changes.len());
    assert!(loaded.vfs.lookup(&new_path).is_none());
    assert!(loaded.vfs.lookup(&renamed).is_none());
}

#[test]
fn staged_overlay_fixes_use_the_explicit_format_configuration() {
    let _cache = crate::engine_test_cache();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let source = "import static p.Single.VALUE;\n\nclass A { Single s; int n = VALUE; }\n";
    std::fs::create_dir(root.join("p")).unwrap();
    std::fs::write(
        root.join("p/Single.java"),
        "package p; public class Single { public static final int VALUE = 1; }",
    )
    .unwrap();
    let path = root.join("A.java");
    std::fs::write(&path, "class A {}").unwrap();
    std::fs::write(
        root.join(".vlie.toml"),
        "[format.java]\nstatic_imports = \"last\"\n",
    )
    .unwrap();
    let explicit = root.join("explicit.toml");
    std::fs::write(&explicit, "[format.java]\nstatic_imports = \"first\"\n").unwrap();
    std::fs::create_dir(root.join(".vlie")).unwrap();
    let model = serde_json::json!({"version": 2,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES, "build_files": {},
        "modules": [{"id": ":app", "path": ".", "source_roots": [
            {"path": ".", "kind": "source", "language": "java"}],
            "dependencies": []}]});
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    let (loaded, _) = vlied_check::load(root, Some(&explicit), Some(1), None, &mut |_| {}).unwrap();
    let cancellation = Arc::<CallCancellation>::default();
    let staged = build_staged_snapshot(
        &loaded.db,
        &loaded.vfs,
        &loaded.layout,
        root,
        &[vlie_script::StagedChange::Create {
            path: root.join("Staged.java"),
            text: Arc::from("class Staged {}"),
        }],
        &cancellation,
    )
    .unwrap();
    let settings = vlied_script_commands::script::CheckSettings {
        project_root: root.to_path_buf(),
        config_path: Some(explicit.clone()),
        formats: vlie_sync_dispatch::FormatConfigs::new(Some(&explicit)).unwrap(),
        jobs: loaded.jobs,
        is_base: false,
        editor: None,
        unsaved_paths: Arc::from([]),
    };
    let outcome = check_staged_overlays(
        staged.db.database(),
        &staged.vfs,
        &loaded.layout,
        &settings,
        &[(path.clone(), Arc::from(source))],
        Some(&|path| path == "A.java"),
        &cancellation,
    )
    .unwrap();
    let edit = outcome
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic["file"] == "A.java")
        .flat_map(|diagnostic| diagnostic["codeActions"].as_array().into_iter().flatten())
        .find(|fix| fix["title"] == "Import 'p.Single'")
        .unwrap_or_else(|| panic!("{:?}", outcome.diagnostics));
    assert!(
        edit["edit"].to_string().contains(r"\n\nimport p.Single;"),
        "{edit}"
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), "class A {}");
    assert!(!root.join("Staged.java").exists());
}

/// A query that panicked on another thread stays a panic, and counts as a
/// cancellation only when the call was cancelled.
#[test]
fn a_propagated_panic_is_raised_again() {
    let _cache = crate::engine_test_cache();
    let propagate = || -> Result<(), CheckError> {
        std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
    };
    let call = Arc::<CallCancellation>::default();
    let raised = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_cancellable(&call, propagate)
    }));
    assert!(raised.is_err_and(|payload| payload.is::<salsa::Cancelled>()));
    call.cancel();
    assert!(run_cancellable(&call, propagate).is_err());
}

/// Proposed source inputs are independent even while a reader holds the owner,
/// and are discarded on both unwinding and cancellation.
#[test]
fn a_staged_draft_leaves_a_live_workspace_reader_unchanged_on_every_exit() {
    let _cache = crate::engine_test_cache();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let path = root.join("A.java");
    let saved = "class A {}";
    let proposed = "class A { int n = 1; }";
    std::fs::write(&path, saved).unwrap();
    let (loaded, _) = vlied_check::load(&root, None, Some(1), None, &mut |_| {}).unwrap();
    let file = loaded.vfs.lookup(&path).unwrap();
    let live = loaded.db.clone();
    let created = vlied_script_commands::overlay::CreatedFiles::default();
    let changes = [vlie_script::StagedChange::Edit {
        path: path.clone(),
        new_path: path.clone(),
        text: Arc::from(proposed),
    }];
    for unwind in [true, false] {
        let stop = Arc::<CallCancellation>::default();
        let entered = std::cell::Cell::new(false);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            with_staged_turn(
                &vlied_script_commands::script::gate::Gated::of(&loaded),
                &root,
                &changes,
                &stop,
                &created,
                |staged| {
                    let draft = staged.db.database();
                    assert_eq!(
                        draft.lookup_file(file).unwrap().content(draft).as_ref(),
                        proposed
                    );
                    assert_eq!(
                        live.lookup_file(file).unwrap().content(&live).as_ref(),
                        saved
                    );
                    entered.set(true);
                    if unwind {
                        panic!("abort staged draft");
                    }
                    stop.cancel();
                },
            )
        }));
        assert!(entered.get());
        if unwind {
            let error = result.unwrap_err();
            assert_eq!(
                error.downcast_ref::<&str>().copied(),
                Some("abort staged draft")
            );
        } else {
            assert!(result.unwrap().is_err());
        }
        salsa::Database::unwind_if_revision_cancelled(&live);
        assert_eq!(
            live.lookup_file(file).unwrap().content(&live).as_ref(),
            saved
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
    }
}
