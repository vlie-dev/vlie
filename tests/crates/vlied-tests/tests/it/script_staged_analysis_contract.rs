// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::atomic::AtomicBool;

use serde_json::Map;
use vlie_runtime::evaluation::{EvalMode, Verify};
use vlie_script::{Arguments, Attached, Script};

use vlied_script_commands::script::{ScriptWorkspace, analysis::CheckAnalysis};

fn configured_workspace() -> (tempfile::TempDir, ScriptWorkspace) {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("dep")).unwrap();
    for (path, text) in [
        (
            "A.java",
            "import static dep.Statics.value;\nclass A{Helper field;int x=value;}\n",
        ),
        (
            "B.kt",
            "import dep.First as Alias\nclass B{val field:Later?=null;val alias:Alias?=null}\n",
        ),
        (
            "dep/Statics.java",
            "package dep; public class Statics { public static int value; }",
        ),
        ("dep/Helper.java", "package dep; public class Helper {}"),
        ("dep/First.kt", "package dep\nclass First"),
        ("dep/Later.kt", "package dep\nclass Later"),
    ] {
        std::fs::write(root.path().join(path), text).unwrap();
    }
    let config = root.path().join("explicit.toml");
    std::fs::write(&config, "[format.java]\nindent_width=2\nstatic_imports=\"first\"\n[format.kotlin]\nindent_width=3\nalias_imports=\"last\"\n").unwrap();
    let workspace = ScriptWorkspace::open(
        root.path(),
        Some(&config),
        &[],
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    (root, workspace)
}

fn shared_java_workspace() -> (tempfile::TempDir, ScriptWorkspace) {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("src/p")).unwrap();
    std::fs::create_dir_all(root.path().join("src/q")).unwrap();
    std::fs::create_dir(root.path().join(".vlie")).unwrap();
    std::fs::write(
        root.path().join("src/p/Single.java"),
        "package p; public class Single {}\n",
    )
    .unwrap();
    std::fs::write(
        root.path().join("src/q/Use.java"),
        "package q; class Use { Single field; }\n",
    )
    .unwrap();
    let model = serde_json::json!({"version":3, "model_features":vlie_sync_dispatch::MODEL_FEATURES,
        "build_files":{}, "module_edges_complete":true,
        "modules":[{"id":"app", "path":".", "source_roots":[{"path":"src","kind":"source","language":"java"}],
            "compilations":[
                {"name":"main","target_platform":"jvm","source_roots":["src"],"scopes":["main"],"classpath":[]},
                {"name":"alt","target_platform":"jvm","source_roots":["src"],"scopes":["alt"],"classpath":[]}
            ]}]
    });
    std::fs::write(root.path().join(".vlie/project.json"), model.to_string()).unwrap();
    let workspace =
        ScriptWorkspace::open(root.path(), None, &[], &AtomicBool::new(false), |_| {}).unwrap();
    (root, workspace)
}

#[test]
fn script_fix_collapses_equal_edits_from_independent_compilation_views() {
    let _cache = crate::engine_test_cache();
    use vlie_script::Analysis;
    let (_root, workspace) = shared_java_workspace();
    let revision = workspace.revision();
    let file = revision
        .vfs
        .lookup(
            &workspace
                .check_settings()
                .project_root
                .join("src/q/Use.java"),
        )
        .unwrap();
    let ids = revision.vfs.ids_of(file);
    assert_eq!(ids.len(), 2);
    assert_ne!(
        vlie_salsa::declaring_file(&revision.db, ids[0]),
        vlie_salsa::declaring_file(&revision.db, ids[1])
    );
    let staged = CheckAnalysis::staged(
        workspace.check_settings().clone(),
        revision.vfs,
        revision.layout,
        revision.config,
    );
    let absent =
        staged.transaction_code_action(&vlie_salsa::VlieDatabase::default(), "add-import:p.Single");
    let error = absent.unwrap_err();
    assert!(matches!(
        error,
        vlie_script::TransactionHostError::NoWorkspace
    ));
    assert_eq!(error.to_string(), "no workspace");
    let tx = staged
        .transaction_code_action(&revision.db, "add-import:p.Single")
        .expect("equal edits of one physical source are one offered fix");
    assert_eq!(tx.file_edits.len(), 1);
    assert_eq!(tx.file_edits[0].file, file);
    let diagnostics = staged
        .diagnostics(&revision.db, &[file], vlie_script::CodeActionMode::Include)
        .unwrap();
    assert!(
        diagnostics.iter().any(|finding| finding["codeActions"]
            .as_array()
            .is_some_and(|fixes| fixes.iter().any(|fix| fix["id"] == "add-import:p.Single"))),
        "{diagnostics:?}"
    );
    let sf = revision.db.lookup_file(file).unwrap();
    assert!(
        vlie_ide_edit::transaction::apply(sf.content(&revision.db), &tx.file_edits[0].edits)
            .contains("import p.Single;")
    );
}

#[test]
fn script_fix_refuses_a_physical_file_with_any_incomplete_view() {
    let _cache = crate::engine_test_cache();
    use vlie_salsa::Db;
    use vlie_script::{Analysis, TransactionHostError};
    let (_root, workspace) = shared_java_workspace();
    let revision = workspace.revision();
    let path = workspace
        .check_settings()
        .project_root
        .join("src/q/Use.java");
    let file = revision.vfs.lookup(&path).unwrap();
    let ids = revision.vfs.ids_of(file);
    assert_eq!(ids.len(), 2);
    let capped = revision.db.lookup_file(ids[1]).unwrap();
    revision.db.full_parse_observations().record(
        ids[1],
        capped.content_hash(&revision.db),
        std::time::Duration::from_secs(6),
    );
    let report = vlie_analysis::compute_file_diagnostics(
        &revision.db,
        capped,
        vlie_salsa::AvailabilityLevel::FullSemantic,
    );
    assert!(report.capped && !report.partial);
    let staged = CheckAnalysis::staged(
        workspace.check_settings().clone(),
        revision.vfs,
        revision.layout,
        revision.config,
    );
    let result = staged.transaction_code_action(&revision.db, "add-import:p.Single");
    assert!(
        matches!(result, Err(TransactionHostError::FixNotFound(_))),
        "{result:?}"
    );
    let diagnostics = staged
        .diagnostics(&revision.db, &[file], vlie_script::CodeActionMode::Include)
        .unwrap();
    assert!(!diagnostics.is_empty());
    assert!(
        diagnostics
            .iter()
            .all(|finding| finding["codeActions"].as_array().is_some_and(Vec::is_empty)),
        "{diagnostics:?}"
    );
}

#[test]
fn script_format_uses_explicit_language_settings() {
    let _cache = crate::engine_test_cache();
    let (_root, workspace) = configured_workspace();
    let script = Script::text("inline", "tx.format(['A.java', 'B.kt'])")
        .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let result = workspace
        .run(
            &script,
            Arguments::Json(&Map::new()),
            None,
            Attached::Nothing,
            &AtomicBool::new(false),
        )
        .result
        .unwrap();
    let diff = result.transaction_report.unwrap().diff;
    assert!(diff.contains("+  Helper field;"), "{diff}");
    assert!(diff.contains("+   val field: Later? = null"), "{diff}");
}

#[test]
fn staged_analysis_keeps_explicit_language_settings() {
    let _cache = crate::engine_test_cache();
    use vlie_core::{AliasImports, StaticImports};
    use vlie_script::Analysis;

    let (_root, workspace) = configured_workspace();
    let revision = workspace.revision();
    let staged = CheckAnalysis::staged(
        workspace.check_settings().clone(),
        revision.vfs,
        revision.layout,
        revision.config,
    );
    let java = staged
        .vfs()
        .lookup(&staged.settings().project_root.join("A.java"))
        .unwrap();
    let kotlin = staged
        .vfs()
        .lookup(&staged.settings().project_root.join("B.kt"))
        .unwrap();
    let java = staged.format_options(&revision.db, java);
    let kotlin = staged.format_options(&revision.db, kotlin);
    assert_eq!(java.indent_width, 2);
    assert_eq!(java.imports.static_imports, StaticImports::First);
    assert_eq!(kotlin.indent_width, 3);
    assert_eq!(kotlin.imports.alias_imports, AliasImports::Last);
}
