// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_salsa::CallCancellation;
use vlie_salsa::Db as _;
use vlied_check::CheckError;
use vlied_script_commands::overlay::staged::*;

#[test]
fn staged_snapshot_applies_edits_creates_uncoalesced_create_edit_deletes_and_renames() {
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
    // Regression: uncoalesced Edit immediately following Create on the same path must not be dropped.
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
    // Regression: chained rename (`K1.kt -> Renamed.kt -> FinalRenamed.kt`)
    // must not leave the intermediate `Renamed.kt` behind.
    let final_renamed = root.join("FinalRenamed.kt");
    changes.push(vlie_script::StagedChange::Edit {
        path: renamed.clone(),
        new_path: final_renamed.clone(),
        text: Arc::from("class FinalRenamed"),
    });
    // Regression: Create followed by Delete on a new path must leave no ghost file.
    let ephemeral = root.join("Ephemeral.java");
    changes.push(vlie_script::StagedChange::Create {
        path: ephemeral.clone(),
        text: Arc::from("class Ephemeral {}"),
    });
    changes.push(vlie_script::StagedChange::Delete(ephemeral.clone()));
    // Regression: Create followed by Rename on a new path must leave only destination.
    let born = root.join("Born.java");
    let moved_born = root.join("MovedBorn.java");
    changes.push(vlie_script::StagedChange::Create {
        path: born.clone(),
        text: Arc::from("class Born {}"),
    });
    changes.push(vlie_script::StagedChange::Edit {
        path: born.clone(),
        new_path: moved_born.clone(),
        text: Arc::from("class MovedBorn {}"),
    });
    // Regression: Edit followed by Delete on an existing file deletes it cleanly.
    let edited_then_deleted = root.join("J2.java");
    changes.push(vlie_script::StagedChange::Delete(
        edited_then_deleted.clone(),
    ));

    let (loaded, _) = vlied_check::load(root, None, Some(1), None, &mut |_| {}).unwrap();
    let cancellation = Arc::<CallCancellation>::default();
    let staged = build_staged_snapshot(
        &loaded.db,
        &loaded.vfs,
        &loaded.layout,
        root,
        &changes,
        &cancellation,
    )
    .unwrap();
    let db = staged.db.database();
    let source = db
        .lookup_file(staged.vfs.lookup(&new_path).unwrap())
        .unwrap();
    assert_eq!(source.content(db).as_ref(), "class New { int x = 1; }");
    // 16 base files - 1 deleted (J2) - 1 renamed away (K1) + 1 final_renamed + 1 new + 1 moved_born = 17.
    assert_eq!(db.workspace().unwrap().files(db).len(), 17);
    let recreated_source = db
        .lookup_file(staged.vfs.lookup(&recreated).unwrap())
        .unwrap();
    assert_eq!(recreated_source.content(db).as_ref(), "class Recreated {}");
    let final_renamed_source = db
        .lookup_file(staged.vfs.lookup(&final_renamed).unwrap())
        .unwrap();
    assert_eq!(
        final_renamed_source.content(db).as_ref(),
        "class FinalRenamed"
    );
    let moved_born_source = db
        .lookup_file(staged.vfs.lookup(&moved_born).unwrap())
        .unwrap();
    assert_eq!(moved_born_source.content(db).as_ref(), "class MovedBorn {}");
    for absent in [&old_name, &renamed, &ephemeral, &born, &edited_then_deleted] {
        assert!(
            !db.workspace()
                .unwrap()
                .files(db)
                .iter()
                .any(|&id| staged.vfs.file_path(id) == absent.as_path()),
            "deleted or renamed-away path must be absent from staged workspace: {}",
            absent.display()
        );
    }
    assert!(loaded.vfs.lookup(&new_path).is_none());
    assert!(loaded.vfs.lookup(&final_renamed).is_none());
    assert!(loaded.vfs.lookup(&moved_born).is_none());
}

#[test]
fn staged_overlay_fixes_use_the_explicit_format_configuration() {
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
