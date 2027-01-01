// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use vlie::cli::{
    EvaluationOptions, OutputFormat, ScriptWorkspace as Target, TransactionMode, TransactionVerify,
    TransformOptions,
};
use vlie_ide_edit::transaction::RefactoringTransaction;
use vlie_script::{RunOutput, Script, ScriptError};
use vlie_vfs::Vfs;
use vlie_workspace_writes::write::WriteError;
use vlied::script_cli::*;

#[test]
fn transform_diff_refuses_a_created_source_destination() {
    let _cache = crate::engine_test_cache();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("New.java");
    let mut tx = RefactoringTransaction::new("Create file");
    tx.creates.push((
        vlie_core::logical_path(&path).to_string(),
        "class New {}".to_owned(),
    ));
    let options = TransformOptions {
        apply: false,
        diff: Some(path.clone()),
    };
    let error = finish_transform(
        &root,
        &vlie_salsa::VlieDatabase::new(),
        &Vfs::new(),
        &tx,
        &options,
        false,
    )
    .unwrap_err();
    assert!(error.to_string().contains("is a source file"), "{error}");
    assert!(!path.exists());
}

#[test]
fn writer_refusals_name_the_cli_override_and_preserve_sources() {
    let _cache = crate::engine_test_cache();
    for error in [
        WriteError::DirtyFiles {
            paths: vec!["pass allow_dirty/A.java".into()],
        },
        WriteError::NotVersionControlled {
            workspace_root: ".".into(),
        },
        WriteError::UntrustedWorkspace {
            workspace_root: ".".into(),
        },
    ] {
        let message = writer_error(&error).to_string();
        assert!(message.contains("--allow-dirty"), "{message}");
        if matches!(error, WriteError::DirtyFiles { .. }) {
            assert!(message.contains("pass allow_dirty/A.java"), "{message}");
        }
    }
    let error = WriteError::UnsavedQuery {
        source: std::io::Error::other("the daemon did not answer in time"),
    };
    let message = writer_error(&error).to_string();
    assert!(
        message.contains("cannot check for unsaved editor changes"),
        "{message}"
    );
    assert!(
        message.contains("the daemon did not answer in time"),
        "{message}"
    );
}

fn test_eval_options(mode: TransactionMode, allow_dirty: bool) -> EvaluationOptions {
    EvaluationOptions {
        mode,
        verify: TransactionVerify::ParseOk,
        allow_dirty,
        max_output_bytes: 262_144,
    }
}

#[test]
fn configure_refuses_invalid_flag_and_trust_combinations() {
    let _cache = crate::engine_test_cache();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let base_target = Target {
        root: root.to_path_buf(),
        no_sync: true,
        base: None,
    };
    let apply_transform = TransformOptions {
        apply: true,
        diff: None,
    };
    let diff_transform = TransformOptions {
        apply: false,
        diff: Some(root.join("out.diff")),
    };

    // 1. --apply / --diff cannot be combined with a staging --mode.
    for transform in [&apply_transform, &diff_transform] {
        let options = Options {
            config: None,
            quiet: true,
            format: OutputFormat::Text,
            stderr_terminal: false,
            evaluation: test_eval_options(TransactionMode::DryRun, false),
            transform: Some(transform),
            editor: None,
        };
        assert_eq!(
            configure(Script::text("t", "1"), root, &base_target, options).unwrap_err(),
            2
        );
    }

    // 2. --allow-dirty requires --apply or --mode commit.
    let options = Options {
        config: None,
        quiet: true,
        format: OutputFormat::Text,
        stderr_terminal: false,
        evaluation: test_eval_options(TransactionMode::ReadOnly, true),
        transform: None,
        editor: None,
    };
    assert_eq!(
        configure(Script::text("t", "1"), root, &base_target, options).unwrap_err(),
        2
    );

    // 3. --base cannot be combined with a non-read-only --mode.
    let with_base = Target {
        root: root.to_path_buf(),
        no_sync: true,
        base: Some("HEAD".into()),
    };
    let options = Options {
        config: None,
        quiet: true,
        format: OutputFormat::Text,
        stderr_terminal: false,
        evaluation: test_eval_options(TransactionMode::DryRun, false),
        transform: None,
        editor: None,
    };
    assert_eq!(
        configure(Script::text("t", "1"), root, &with_base, options).unwrap_err(),
        2
    );

    // 4. --mode commit refuses an untrusted workspace.
    let options = Options {
        config: None,
        quiet: true,
        format: OutputFormat::Text,
        stderr_terminal: false,
        evaluation: test_eval_options(TransactionMode::Commit, false),
        transform: None,
        editor: None,
    };
    assert_eq!(
        configure(Script::text("t", "1"), root, &base_target, options).unwrap_err(),
        2
    );

    // Valid read-only configuration succeeds.
    let options = Options {
        config: None,
        quiet: true,
        format: OutputFormat::Text,
        stderr_terminal: false,
        evaluation: test_eval_options(TransactionMode::ReadOnly, false),
        transform: None,
        editor: None,
    };
    assert!(configure(Script::text("t", "1"), root, &base_target, options).is_ok());
}

#[test]
fn report_output_maps_target_miss_to_exit_3_and_enforces_output_cap() {
    let _cache = crate::engine_test_cache();
    let base_options = Options {
        config: None,
        quiet: true,
        format: OutputFormat::Text,
        stderr_terminal: false,
        evaluation: EvaluationOptions {
            mode: TransactionMode::ReadOnly,
            verify: TransactionVerify::ParseOk,
            allow_dirty: false,
            max_output_bytes: 256,
        },
        transform: None,
        editor: None,
    };

    let target_miss = || RunOutput {
        log: String::new(),
        result: Err(ScriptError::Target {
            name: "target".into(),
            reason: "not found".into(),
        }),
    };
    assert_eq!(
        report_output(target_miss(), None, base_options),
        TARGET_MISS
    );
    let json_options = Options {
        format: OutputFormat::Json,
        ..base_options
    };
    assert_eq!(
        report_output(target_miss(), None, json_options),
        TARGET_MISS
    );

    let oversized = RunOutput {
        log: String::new(),
        result: Ok(vlie_script::RunResult {
            text: "x".repeat(256),
            ..vlie_script::RunResult::default()
        }),
    };
    assert_eq!(report_output(oversized, None, base_options), 2);
}

#[test]
fn script_file_reports_unresolvable_workspace_root() {
    let _cache = crate::engine_test_cache();
    use std::io::Read as _;

    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("check.star");
    std::fs::write(&script, "1\n").unwrap();
    let missing_root = dir.path().join("missing-workspace");

    let (mut reader, writer) = std::io::pipe().unwrap();
    let result = {
        let _entered = vlie_lsp_protocol::logging::Scope::new(writer)
            .context()
            .enter();
        script_file(&missing_root, Path::new("check.star"), dir.path())
    };
    assert_eq!(result.unwrap_err(), 2);
    let mut stderr = String::new();
    reader.read_to_string(&mut stderr).unwrap();
    assert!(
        stderr.contains("cannot resolve workspace directory"),
        "{stderr}"
    );
}
