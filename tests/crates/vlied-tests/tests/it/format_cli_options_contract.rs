// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API contract tests for `vlied_format` (`lib.rs`, `options.rs`,
//! `organize.rs`) covering `options_for`, `options_or_default`, `--changed-since`,
//! `--diff`, `--check`, `--stdin` (including `.kts` and invalid combinations),
//! `discover_targets`, `write_unified_diff_headers`, and `organize` panic /
//! cancellation / happy-path behavior.

use std::path::{Path, PathBuf};
use std::process::Command;

use vlie_core::Language;
use vlie_salsa::VlieDatabase;
use vlie_sync_dispatch::FormatConfigs;
use vlie_vfs::Vfs;
use vlied_format::organize::analyzed_file;
use vlied_format::{
    FmtError, FmtOptions, discover_targets, options_for, options_or_default, run_fmt,
    run_fmt_with_analysis, write_unified_diff_headers,
};

fn init_git_repo(dir: &Path) {
    let run = |args: &[&str]| {
        let st = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Vlie Test")
            .env("GIT_AUTHOR_EMAIL", "test@vlie.invalid")
            .env("GIT_COMMITTER_NAME", "Vlie Test")
            .env("GIT_COMMITTER_EMAIL", "test@vlie.invalid")
            .status()
            .expect("git");
        assert!(st.success(), "git {args:?} failed");
    };
    run(&["init", "-q"]);
    run(&["config", "user.email", "test@vlie.invalid"]);
    run(&["config", "user.name", "Vlie Test"]);
}

fn git_commit_all(dir: &Path, msg: &str) {
    for args in [&["add", "."][..], &["commit", "-q", "-m", msg][..]] {
        let st = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Vlie Test")
            .env("GIT_AUTHOR_EMAIL", "test@vlie.invalid")
            .env("GIT_COMMITTER_NAME", "Vlie Test")
            .env("GIT_COMMITTER_EMAIL", "test@vlie.invalid")
            .status()
            .expect("git");
        assert!(st.success(), "git {args:?} failed");
    }
}

#[test]
fn options_for_and_options_or_default_handle_valid_and_malformed_configs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let java_file = dir.path().join("A.java");
    std::fs::write(&java_file, "class A {}\n").unwrap();

    // 1. Valid `.vlie.toml` customizes indent_width and line_width.
    let toml_path = dir.path().join(".vlie.toml");
    std::fs::write(
        &toml_path,
        "[format.java]\nindent_width = 2\nline_width = 88\n",
    )
    .unwrap();
    let configs = FormatConfigs::new(Some(&toml_path)).expect("valid configs");
    let opts = options_for(&configs, &java_file, Language::Java).expect("options_for");
    assert_eq!(opts.indent_width, 2);
    assert_eq!(opts.line_width, 88);

    // 2. Malformed nearest `.vlie.toml` fails `options_for` with `FmtError::Config`,
    //    whereas `options_or_default` logs a warning and returns sensible defaults.
    let bad_dir = tempfile::tempdir().expect("bad tempdir");
    std::fs::write(bad_dir.path().join(".vlie.toml"), "[format\nbroken = ").unwrap();
    let bad_file = bad_dir.path().join("Broken.java");
    std::fs::write(&bad_file, "class Broken {}\n").unwrap();
    let auto_configs = FormatConfigs::new(None).expect("auto configs");

    let err = options_for(&auto_configs, &bad_file, Language::Java).unwrap_err();
    assert!(matches!(err, FmtError::Config(_)), "{err:?}");

    let fallback = options_or_default(&auto_configs, &bad_file, Language::Java);
    assert!(fallback.indent_width > 0);
    assert!(fallback.line_width > 0);
}

#[test]
fn changed_since_diff_check_and_stdin_cover_git_and_usage_paths() {
    // 1. `write_unified_diff_headers`: equal strings write nothing; different strings use custom headers.
    let mut empty_diff = String::new();
    write_unified_diff_headers(&mut empty_diff, "a/X.java", "b/X.java", "same\n", "same\n");
    assert!(empty_diff.is_empty());

    let mut custom_diff = String::new();
    write_unified_diff_headers(
        &mut custom_diff,
        "a/Old.java",
        "b/New.java",
        "int a=1;\n",
        "int a = 1;\n",
    );
    assert!(
        custom_diff.contains("--- a/Old.java\n+++ b/New.java\n"),
        "{custom_diff}"
    );

    // 2. Invalid flag combinations return `FmtError::Usage`.
    for opts in [
        FmtOptions {
            language: Some("java".into()),
            ..Default::default()
        },
        FmtOptions {
            stdin: true,
            paths: vec![PathBuf::from("A.java")],
            language: Some("java".into()),
            ..Default::default()
        },
        FmtOptions {
            stdin: true,
            changed_since: Some("HEAD".into()),
            language: Some("java".into()),
            ..Default::default()
        },
        FmtOptions {
            stdin: true,
            organize_imports: true,
            language: Some("java".into()),
            ..Default::default()
        },
        FmtOptions {
            stdin: true,
            language: Some("python".into()),
            ..Default::default()
        },
    ] {
        let err = run_fmt(&opts, std::io::empty()).unwrap_err();
        assert!(matches!(err, FmtError::Usage(_)), "{opts:?}: {err:?}");
    }

    // 3. `--stdin` with `kts`, `--diff` (changed & unchanged), and `--check` (clean -> exit 0).
    let kts_diff = run_fmt(
        &FmtOptions {
            stdin: true,
            diff: true,
            language: Some("kts".into()),
            ..Default::default()
        },
        "val x=1\n".as_bytes(),
    )
    .expect("kts diff");
    assert_eq!(kts_diff.exit_code, 0);
    assert_eq!(kts_diff.files_changed, vec![PathBuf::from("<stdin>")]);
    assert!(kts_diff.stdout.contains("--- <stdin>\n+++ <stdin>\n"));

    let kts_clean = run_fmt(
        &FmtOptions {
            stdin: true,
            diff: true,
            check: true,
            language: Some("kts".into()),
            ..Default::default()
        },
        "val x = 1\n".as_bytes(),
    )
    .expect("kts clean");
    assert_eq!(kts_clean.exit_code, 0);
    assert!(kts_clean.stdout.is_empty());
    assert!(kts_clean.files_changed.is_empty());

    // 4. `--changed-since` on a non-git directory returns `FmtError::Git`.
    let non_git = tempfile::tempdir().expect("non git");
    std::fs::write(non_git.path().join("A.java"), "class A{int x=1;}\n").unwrap();
    let non_git_err = run_fmt(
        &FmtOptions {
            paths: vec![non_git.path().to_path_buf()],
            changed_since: Some("HEAD".into()),
            ..Default::default()
        },
        std::io::empty(),
    )
    .unwrap_err();
    assert!(matches!(non_git_err, FmtError::Git(_)), "{non_git_err:?}");

    // 5. `--changed-since` inside a trusted git repo formats ONLY files modified since HEAD~1
    //    and leaves untouched files unformatted; bad git ref returns `FmtError::Git`.
    let git_dir = tempfile::tempdir().expect("git dir");
    init_git_repo(git_dir.path());
    let root = Vfs::canonical_path(git_dir.path());
    vlie_sync_dispatch::trust_workspace(&root).expect("trust git dir");
    struct RevokeOnDrop(PathBuf);
    impl Drop for RevokeOnDrop {
        fn drop(&mut self) {
            let _ = vlie_sync_dispatch::revoke_workspace(&self.0);
        }
    }
    let _revoke = RevokeOnDrop(root.clone());

    let untouched = root.join("Untouched.java");
    let modified = root.join("Modified.java");
    std::fs::write(&untouched, "class Untouched{int a=1;}\n").unwrap();
    std::fs::write(&modified, "class Modified{int b=1;}\n").unwrap();
    git_commit_all(&root, "initial");

    std::fs::write(&modified, "class Modified{int b=2;}\n").unwrap();
    git_commit_all(&root, "modify");

    let diff_out = run_fmt(
        &FmtOptions {
            paths: vec![root.clone()],
            changed_since: Some("HEAD~1".into()),
            diff: true,
            ..Default::default()
        },
        std::io::empty(),
    )
    .expect("changed-since diff");
    assert_eq!(diff_out.files_checked, 1);
    assert_eq!(diff_out.files_changed, vec![modified]);
    assert!(diff_out.stdout.contains("Modified.java"));
    assert!(!diff_out.stdout.contains("Untouched.java"));

    let bad_ref_err = run_fmt(
        &FmtOptions {
            paths: vec![root],
            changed_since: Some("refs/heads/does-not-exist".into()),
            ..Default::default()
        },
        std::io::empty(),
    )
    .unwrap_err();
    assert!(matches!(bad_ref_err, FmtError::Git(_)), "{bad_ref_err:?}");
}

#[test]
fn discover_targets_and_organize_cover_errors_panics_and_happy_path() {
    let dir = tempfile::tempdir().expect("tempdir");

    // 1. `discover_targets`: unsupported file extension, missing file, and invalid glob return errors.
    let txt = dir.path().join("notes.txt");
    std::fs::write(&txt, "hello").unwrap();
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let mut warnings = Vec::new();
    let mut roots = Vec::new();

    let ext_err =
        discover_targets(&[txt], &mut db, &mut vfs, &mut warnings, &mut roots).unwrap_err();
    assert!(matches!(ext_err, FmtError::Usage(_)));

    let missing_err = discover_targets(
        &[dir.path().join("Missing.java")],
        &mut db,
        &mut vfs,
        &mut warnings,
        &mut roots,
    )
    .unwrap_err();
    assert!(matches!(missing_err, FmtError::Io { .. }));

    let bad_glob_err = discover_targets(
        &[dir.path().join("[unclosed.java")],
        &mut db,
        &mut vfs,
        &mut warnings,
        &mut roots,
    )
    .unwrap_err();
    assert!(matches!(bad_glob_err, FmtError::Usage(_)));

    // 2. `analyzed_file` fast-path hits an already-indexed canonical path and distinguishes languages.
    let java_file = dir.path().join("Indexed.java");
    std::fs::write(&java_file, "class Indexed {}\n").unwrap();
    let found = discover_targets(
        std::slice::from_ref(&java_file),
        &mut db,
        &mut vfs,
        &mut warnings,
        &mut roots,
    )
    .expect("discover Indexed.java");
    assert_eq!(found.len(), 1);
    let mut twins = None;
    let first = analyzed_file(
        &mut db,
        &mut vfs,
        &mut twins,
        &java_file,
        Language::Java,
        "class Indexed {}\n",
    );
    assert!(
        twins.is_none(),
        "indexed fast path must not allocate twin index"
    );
    // Same text as Kotlin must not collide with the Java twin.
    let kt_copy = dir.path().join("SameText.kt");
    let kt_sf = analyzed_file(
        &mut db,
        &mut vfs,
        &mut twins,
        &kt_copy,
        Language::Kotlin,
        "class Indexed {}\n",
    );
    assert!(
        first != kt_sf,
        "Java and Kotlin files must never share a twin"
    );

    // 3. `organize_imports` catches analysis panics and leaves file untouched, while still
    //    organizing imports cleanly on the happy path.
    let dup_imports = dir.path().join("DupImports.java");
    let raw = "import java.util.Set;\nimport java.util.List;\nimport java.util.Set;\n\nclass DupImports {\n    List<String> a;\n    Set<String> b;\n}\n";
    std::fs::write(&dup_imports, raw).unwrap();

    let panicked_out = run_fmt_with_analysis(
        &FmtOptions {
            paths: vec![dup_imports.clone()],
            organize_imports: true,
            ..Default::default()
        },
        std::io::empty(),
        |_, _| panic!("synthetic organizer panic"),
    )
    .expect("panic during organize_imports must be caught and file skipped");
    assert!(panicked_out.files_changed.is_empty());
    assert_eq!(std::fs::read_to_string(&dup_imports).unwrap(), raw);

    let happy_out = run_fmt(
        &FmtOptions {
            paths: vec![dup_imports.clone()],
            organize_imports: true,
            ..Default::default()
        },
        std::io::empty(),
    )
    .expect("happy organize_imports");
    assert_eq!(happy_out.files_changed, vec![dup_imports.clone()]);
    let organized = std::fs::read_to_string(&dup_imports).unwrap();
    assert_eq!(organized.matches("import java.util.Set;").count(), 1);
    assert!(
        organized.find("import java.util.List;").unwrap()
            < organized.find("import java.util.Set;").unwrap(),
        "imports must be sorted alphabetically: {organized}"
    );

    // 4. Glob scoping excludes `.gitignore`d files, `.vlie.toml` daemon warnings
    //    surface in `outcome.warnings`, non-UTF-8 source fails cleanly with Io/Decode,
    //    and an unsaved buffer callback error surfaces as `FmtError::Write`.
    let scope_dir = tempfile::tempdir().expect("scope dir");
    std::fs::create_dir_all(scope_dir.path().join("src")).unwrap();
    std::fs::create_dir_all(scope_dir.path().join("ignored")).unwrap();
    std::fs::write(scope_dir.path().join(".gitignore"), "ignored/\n").unwrap();
    std::fs::write(
        scope_dir.path().join(".vlie.toml"),
        "[daemon]\nidle_timeout_secs = 10\n",
    )
    .unwrap();
    let src_file = scope_dir.path().join("src/A.java");
    let ignored_file = scope_dir.path().join("ignored/Skip.java");
    std::fs::write(&src_file, "class A{int x;}\n").unwrap();
    std::fs::write(&ignored_file, "class Skip{int y;}\n").unwrap();

    let glob_pattern = scope_dir.path().join("**/*.java");
    let scoped_out = run_fmt(
        &FmtOptions {
            paths: vec![glob_pattern],
            check: true,
            ..Default::default()
        },
        std::io::empty(),
    )
    .expect("glob fmt");
    assert_eq!(scoped_out.files_checked, 1);
    assert_eq!(scoped_out.exit_code, 1);
    assert!(
        !scoped_out.warnings.is_empty(),
        "workspace [daemon] section must surface warning in FmtOutcome.warnings"
    );

    // Non-UTF-8 bytes in a workspace without an alternate encoding produce a clean error.
    let bad_utf8 = scope_dir.path().join("src/BadUtf8.java");
    std::fs::write(&bad_utf8, b"class BadUtf8 { // \xff\xfe\n}\n").unwrap();
    let enc_err = run_fmt(
        &FmtOptions {
            paths: vec![bad_utf8],
            ..Default::default()
        },
        std::io::empty(),
    )
    .unwrap_err();
    assert!(matches!(enc_err, FmtError::Io { .. }), "{enc_err:?}");

    // Per-target write error when the unsaved-buffers port fails.
    let port_err = vlied_format::run_fmt_with_buffers(
        &FmtOptions {
            paths: vec![src_file],
            ..Default::default()
        },
        std::io::empty(),
        |_| Err(std::io::Error::other("editor query unavailable")),
    )
    .unwrap_err();
    assert!(matches!(port_err, FmtError::Write(_)), "{port_err:?}");
}
