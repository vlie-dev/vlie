// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use libtest_mimic::{Arguments, Failed};
use vlie_core::Language;
use vlie_gold::layer::{
    Selection, TreeDepth, TreeLayout, assert_sidecar, collect_fixtures, discover_fixtures,
    discover_projects, finish_check, finish_gold_check, fixture_language, sidecar, trial_name,
};
use vlie_gold::{fixture_trial, fixture_trial_with_limit};

fn simulate_mismatch() {
    std::panic::resume_unwind(Box::new(()));
}

#[test]
fn finish_gold_check_passes_when_neither_fixture_nor_gold_fails() {
    assert!(finish_gold_check(Vec::new(), || {}).is_ok());
}

#[test]
fn finish_gold_check_reports_a_fixture_problem_alone() {
    let problem = "J01001@1:1 is reported but not stated";
    let err = finish_gold_check(vec![problem.into()], || {})
        .expect_err("fixture problem alone must fail");
    let msg = err.message().unwrap_or_default();
    assert!(msg.starts_with(problem), "{msg}");
}

#[test]
fn finish_gold_check_reraises_a_gold_mismatch_alone() {
    let caught = std::panic::catch_unwind(|| {
        let _ = finish_gold_check(Vec::new(), simulate_mismatch);
    })
    .expect_err("gold mismatch alone must unwind unchanged");
    assert!(caught.is::<()>());

    if std::env::var_os("UPDATE_EXPECT").is_none() {
        let dir = tempfile::tempdir().unwrap();
        let tmp = dir.path().join("mismatch.gold");
        fs::write(&tmp, "expected text\n").unwrap();
        let real_caught = std::panic::catch_unwind(|| {
            let _ = finish_gold_check(Vec::new(), || {
                expect_test::expect_file![&tmp].assert_eq("actual text\n");
            });
        })
        .expect_err("ExpectFile mismatch must unwind");
        assert!(real_caught.is::<()>());
    }
}

#[test]
fn finish_check_reports_earlier_problems_beside_a_failure_a_panic_and_a_mismatch() {
    let earlier = || vec!["the judgements disagree".to_owned()];
    let message = |outcome: Result<(), Failed>| {
        let failed = outcome.expect_err("an earlier problem must fail the fixture");
        failed.message().unwrap_or_default().to_owned()
    };
    assert_eq!(
        message(finish_check(earlier(), || Ok(()))),
        "the judgements disagree"
    );
    assert_eq!(
        message(finish_check(earlier(), || Err("J01001@1:1".into()))),
        "the judgements disagree\nJ01001@1:1"
    );
    let panicked = message(finish_check(earlier(), || panic!("no type")));
    assert!(
        panicked.starts_with("the judgements disagree\nthe check panicked at "),
        "{panicked}"
    );
    assert!(panicked.ends_with(":\nno type"), "{panicked}");
    assert_eq!(
        message(finish_check(earlier(), || finish_gold_check(
            Vec::new(),
            simulate_mismatch
        ))),
        "the judgements disagree\nthe gold file differs as well; its diff is printed above"
    );
    assert_eq!(
        message(finish_check(Vec::new(), || Err("J01001@1:1".into()))),
        "J01001@1:1"
    );
}

/// Spawns this test binary for one exact test under a deterministic
/// `UPDATE_EXPECT` setting and asserts both success and that the exact test
/// actually ran (`1 passed`).
fn run_subprocess_case(test_name: &str, update_expect: Option<&str>) -> String {
    let exe = std::env::current_exe().unwrap();
    let mut cmd = Command::new(exe);
    cmd.args(["--exact", test_name, "--nocapture"])
        .env("VLIE_GOLD_TEST_SUBPROCESS", "1");
    match update_expect {
        Some(value) => cmd.env("UPDATE_EXPECT", value),
        None => cmd.env_remove("UPDATE_EXPECT"),
    };
    let output = cmd.output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "{test_name} failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("1 passed"),
        "{test_name} did not run any test:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    stdout
}

fn worker_panic_case() -> (u32, fn() -> Result<(), Failed>) {
    let line = line!() + 2;
    fn do_panic() -> Result<(), Failed> {
        panic!("no type for {}", "x")
    }
    (line, do_panic)
}

fn run_no_update_assertions() {
    // Combine fixture problem + gold mismatch.
    let err = finish_gold_check(
        vec!["the fixture states no expectation".into()],
        simulate_mismatch,
    )
    .expect_err("combined problem and mismatch must fail");
    assert_eq!(
        err.message(),
        Some(
            "the fixture states no expectation\n\
             the gold file differs as well; its diff is printed above"
        )
    );

    // Unexpected panic details beside fixture problems.
    let err = finish_gold_check(vec!["stale verdict".into()], || {
        panic!("failed to write sidecar: permission denied")
    })
    .expect_err("unexpected panic must fail");
    let msg = err.message().unwrap_or_default();
    assert!(msg.contains("stale verdict"), "{msg}");
    assert!(
        msg.contains(&format!("the check panicked at {}:", file!())),
        "{msg}"
    );
    assert!(
        msg.ends_with(":\nfailed to write sidecar: permission denied"),
        "{msg}"
    );
    assert!(!msg.contains("the gold file differs as well"), "{msg}");

    let non_string = finish_gold_check(vec!["stale verdict".into()], || {
        std::panic::resume_unwind(Box::new(42_u32));
    })
    .expect_err("non-string panic must fail");
    assert!(
        non_string
            .message()
            .unwrap_or_default()
            .contains("the check panicked with no message")
    );

    // Missing, empty, truncated, invalid UTF-8, trailing, and CRLF gold files fail.
    let dir = tempfile::tempdir().unwrap();
    let whole = "## Source\nclass A {}\n\n## Diagnostics\n  (count: 0)\n";
    let failure = |gold: Option<&[u8]>, actual: &str| {
        let path = dir.path().join("A.java.gold");
        let _ = fs::remove_file(&path);
        if let Some(gold) = gold {
            fs::write(&path, gold).unwrap();
        }
        finish_check(vec!["checked".into()], || {
            assert_sidecar(&path, actual);
            Ok(())
        })
        .expect_err("`checked` always fails")
        .message()
        .unwrap_or_default()
        .to_owned()
    };
    assert_eq!(failure(Some(whole.as_bytes()), whole), "checked");
    for (gold, actual, reason) in [
        (None, whole, "is missing"),
        (None, "", "rendered empty"),
        (Some(&b""[..]), "", "rendered empty"),
        (Some(&b""[..]), whole, "the gold file differs"),
        (
            Some(&whole.as_bytes()[..20]),
            whole,
            "the gold file differs",
        ),
        (Some(&b"## Source\n\xff"[..]), whole, "isn't UTF-8"),
    ] {
        let message = failure(gold, actual);
        assert!(message.contains(reason), "{gold:?}: {message}");
    }
    let trailing = format!("{whole}\nleft over\n");
    assert!(failure(Some(trailing.as_bytes()), whole).contains("the gold file differs"));
    let crlf = whole.replace('\n', "\r\n");
    assert!(failure(Some(crlf.as_bytes()), whole).contains("differs in line endings"));
    assert!(failure(Some(whole.as_bytes()), &crlf).contains("differs in line endings"));
}

fn run_update_assertions() {
    let dir = tempfile::tempdir().unwrap();
    let gold = dir.path().join("A.java.gold");
    fs::write(&gold, "old\n").unwrap();

    // With a problem, UPDATE_EXPECT=1 must NOT write the gold file.
    let failed = finish_gold_check(vec!["no expectation".into()], || {
        assert_sidecar(&gold, "new\n");
    })
    .expect_err("problem must fail even under UPDATE_EXPECT=1");
    assert_eq!(fs::read_to_string(&gold).unwrap(), "old\n");
    let message = failed.message().unwrap_or_default();
    assert!(message.starts_with("no expectation\n"), "{message}");
    assert!(message.contains("the gold file is left"), "{message}");

    // Without a problem, UPDATE_EXPECT=1 writes mismatched and missing gold files.
    assert!(
        finish_gold_check(Vec::new(), || {
            assert_sidecar(&gold, "updated\n");
        })
        .is_ok()
    );
    assert_eq!(fs::read_to_string(&gold).unwrap(), "updated\n");

    let missing = dir.path().join("Missing.java.gold");
    assert_sidecar(&missing, "created\n");
    assert_eq!(fs::read_to_string(&missing).unwrap(), "created\n");
}

fn run_worker_assertions() {
    let (_, do_panic) = worker_panic_case();
    let args = Arguments::from_iter(["prog", "--format=terse", "--test-threads=1"]);
    let conclusion = libtest_mimic::run(
        &args,
        vec![
            fixture_trial("passes".to_owned(), || Ok(())),
            fixture_trial("panics".to_owned(), do_panic),
            // A gold mismatch after an earlier panic on the same worker must
            // not inherit that panic's recorded location.
            fixture_trial("mismatch".to_owned(), || {
                std::panic::resume_unwind(Box::new(()))
            }),
            // Unwinds past the panic hook report no stale file/line place.
            fixture_trial("cancelled".to_owned(), || {
                std::panic::resume_unwind(Box::new("cancelled"))
            }),
            fixture_trial("non_string".to_owned(), || {
                std::panic::resume_unwind(Box::new(42_u32))
            }),
            // A healthy trial still runs cleanly on the same thread after panics/unwinds.
            fixture_trial("recovered".to_owned(), || Ok(())),
        ],
    );
    assert_eq!((conclusion.num_passed, conclusion.num_failed), (2, 4));
}

#[test]
fn an_update_writes_no_gold_for_a_fixture_with_a_problem() {
    if std::env::var_os("VLIE_GOLD_TEST_SUBPROCESS").is_some() {
        run_update_assertions();
        return;
    }
    run_subprocess_case(
        "layer_and_worker::an_update_writes_no_gold_for_a_fixture_with_a_problem",
        Some("1"),
    );
}

#[test]
fn a_missing_empty_or_malformed_gold_fails() {
    if std::env::var_os("VLIE_GOLD_TEST_SUBPROCESS").is_some() {
        run_no_update_assertions();
        return;
    }
    run_subprocess_case(
        "layer_and_worker::a_missing_empty_or_malformed_gold_fails",
        None,
    );
}

#[test]
fn a_panic_is_reported_with_its_message_and_place() {
    if std::env::var_os("VLIE_GOLD_TEST_SUBPROCESS").is_some() {
        run_worker_assertions();
        return;
    }
    let stdout = run_subprocess_case(
        "layer_and_worker::a_panic_is_reported_with_its_message_and_place",
        None,
    );
    let (panic_line, _) = worker_panic_case();
    let expected_place = format!("the fixture panicked at {}:{panic_line}:", file!());
    let lines: Vec<&str> = stdout.lines().collect();
    let place_idx = lines
        .iter()
        .position(|line| line.contains(&expected_place))
        .unwrap_or_else(|| panic!("missing {expected_place:?} in:\n{stdout}"));
    assert!(
        lines[place_idx].trim_end().ends_with(':'),
        "expected trailing colon on panic location line: {:?}",
        lines[place_idx]
    );
    assert_eq!(
        lines.get(place_idx + 1).map(|line| line.trim()),
        Some("no type for x"),
        "{stdout}"
    );
    assert!(
        stdout.contains("the gold file differs; its diff is printed above"),
        "{stdout}"
    );
    assert!(
        stdout.contains("the fixture panicked: cancelled"),
        "{stdout}"
    );
    assert!(
        stdout.contains("the fixture panicked with no message"),
        "{stdout}"
    );
}

#[test]
fn a_timed_out_fixture_cannot_block_the_next_trial() {
    if std::env::var_os("VLIE_GOLD_TEST_SUBPROCESS").is_some() {
        let (release, blocked) = mpsc::channel();
        let args = Arguments::from_iter(["prog", "--format=terse", "--test-threads=1"]);
        // Keep the first job blocked until its replacement worker has returned.
        let conclusion = libtest_mimic::run(
            &args,
            vec![
                fixture_trial_with_limit("hung".to_owned(), Duration::ZERO, move || {
                    blocked.recv().unwrap();
                    Ok(())
                }),
                fixture_trial("recovered".to_owned(), || Ok(())),
            ],
        );
        release.send(()).unwrap();
        assert_eq!((conclusion.num_passed, conclusion.num_failed), (1, 1));
        return;
    }
    let stdout = run_subprocess_case(
        "layer_and_worker::a_timed_out_fixture_cannot_block_the_next_trial",
        None,
    );
    assert!(
        stdout.contains("the fixture ran past its limit of 0ns"),
        "{stdout}"
    );
}

#[test]
fn selection_and_layer_path_helpers_cover_all_branches() {
    let all = Selection::all();
    assert!(all.holds("anything"));
    assert!(all.unknown(&BTreeSet::new()).is_empty());

    let selected: Selection = ["a", "b"].into_iter().map(str::to_owned).collect();
    assert!(selected.holds("a"));
    assert!(!selected.holds("c"));
    let known = BTreeSet::from(["a".to_string()]);
    assert_eq!(selected.unknown(&known), vec!["b"]);

    assert_eq!(fixture_language(Path::new("A.java")), Some(Language::Java));
    assert_eq!(fixture_language(Path::new("A.kt")), Some(Language::Kotlin));
    assert_eq!(
        fixture_language(Path::new("A.kts")),
        Some(Language::KotlinScript)
    );
    assert_eq!(fixture_language(Path::new("A.txt")), None);
    assert_eq!(
        sidecar(Path::new("/a/B.java"), ".gold"),
        PathBuf::from("/a/B.java.gold")
    );

    let root = vlie_gold::layer::workspace_root();
    assert_eq!(
        trial_name(&root.join("tests/diagnostics/java/01-syntax/A.java")),
        "tests/diagnostics/java/01-syntax/A.java"
    );

    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("B.kt"), "class B\n").unwrap();
    fs::write(dir.path().join("A.java"), "class A {}\n").unwrap();
    fs::write(dir.path().join("ignore.txt"), "x").unwrap();
    let collected = collect_fixtures(dir.path());
    assert_eq!(
        collected,
        vec![dir.path().join("A.java"), dir.path().join("B.kt")]
    );
}

#[test]
fn discover_fixtures_accepts_valid_diagnostics_and_layer_trees() {
    let diag = tempfile::tempdir().unwrap();
    let write = |base: &Path, rel: &str, text: &str| {
        let p = base.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    };
    write(diag.path(), "README.md", "docs\n");
    write(diag.path(), "java/01-syntax/A.java", "class A {}\n");
    write(diag.path(), "java/01-syntax/A.java.gold", "## Source\n");
    write(
        diag.path(),
        "java/33-compilation/MissingKotlinStdlib.kt",
        "class M\n",
    );
    write(
        diag.path(),
        "java/33-compilation/MissingKotlinStdlib.kt.gold",
        "## Source\n",
    );
    write(diag.path(), "kotlin/01-syntax/B.kt", "class B\n");
    write(diag.path(), "kotlin/01-syntax/B.kt.gold", "## Source\n");
    write(diag.path(), "kotlin/01-syntax/S.kts", "val x = 1\n");
    write(diag.path(), "kotlin/01-syntax/S.kts.gold", "## Source\n");

    let found = discover_fixtures(
        diag.path(),
        TreeLayout {
            depth: TreeDepth::Grouped,
            sidecar_suffixes: &[".gold"],
            cross_language_exceptions: &["java/33-compilation/MissingKotlinStdlib.kt"],
        },
    )
    .expect("valid diagnostics tree");
    assert_eq!(found.len(), 4);

    let layers = tempfile::tempdir().unwrap();
    write(layers.path(), "java/A.java", "class A {}\n");
    write(layers.path(), "java/A.java.items.gold", "## Source\n");
    write(layers.path(), "java/A.java.hir.gold", "## Source\n");
    write(layers.path(), "kotlin/B.kt", "class B\n");
    write(layers.path(), "kotlin/B.kt.items.gold", "## Source\n");
    let found = discover_fixtures(
        layers.path(),
        TreeLayout {
            depth: TreeDepth::Flat,
            sidecar_suffixes: &[".items.gold", ".hir.gold"],
            cross_language_exceptions: &[],
        },
    )
    .expect("valid shared layer tree");
    assert_eq!(found.len(), 2);

    write(
        layers.path(),
        "java/collector_headers/C.java",
        "class C {}\n",
    );
    write(
        layers.path(),
        "java/collector_headers/C.java.items.gold",
        "## Source\n",
    );
    write(layers.path(), "kotlin/declaration_views/D.kt", "class D\n");
    write(
        layers.path(),
        "kotlin/declaration_views/D.kt.hir.gold",
        "## Source\n",
    );
    let layout = TreeLayout {
        depth: TreeDepth::FlatOrGrouped,
        sidecar_suffixes: &[".items.gold", ".hir.gold"],
        cross_language_exceptions: &[],
    };
    let found = discover_fixtures(layers.path(), layout).expect("valid grouped items tree");
    assert_eq!(found.len(), 4);
    write(
        layers.path(),
        "java/collector_headers/nested/E.java",
        "class E {}\n",
    );
    write(
        layers.path(),
        "kotlin/declaration_views/Orphan.kt.items.gold",
        "## Source\n",
    );
    let errors = discover_fixtures(layers.path(), layout).expect_err("invalid grouped items tree");
    assert_eq!(errors.len(), 2);
    assert!(errors.iter().any(|error| error.contains("misplaced file")));
    assert!(
        errors
            .iter()
            .any(|error| error.contains("orphaned sidecar"))
    );
}

#[test]
fn discover_fixtures_reports_misplaced_orphaned_and_unreadable_entries() {
    let tree = tempfile::tempdir().unwrap();
    let write = |rel: &str, text: &str| {
        let p = tree.path().join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    };
    write("java/01-syntax/Good.java", "class Good {}\n");
    write("java/01-syntax/Good.java.gold", "## Source\n");
    write("java/01-syntax/Orphan.java.gold", "## Source\n");
    write("java/01-syntax/WrongLang.kt", "class Wrong\n");
    write("kotlin/01-syntax/WrongLang.java", "class Wrong {}\n");
    write("java/OutsideGroup.java", "class Out {}\n");
    write("java/01-syntax/nested/TooDeep.java", "class Deep {}\n");
    write("java/01-syntax/notes.txt", "stray\n");
    write("scala/01-syntax/Other.java", "class Other {}\n");

    let errors = discover_fixtures(
        tree.path(),
        TreeLayout {
            depth: TreeDepth::Grouped,
            sidecar_suffixes: &[".gold"],
            cross_language_exceptions: &[],
        },
    )
    .expect_err("invalid tree must fail");
    let joined = errors.join("\n");
    for expected in [
        "orphaned sidecar `java/01-syntax/Orphan.java.gold`",
        "misplaced fixture `java/01-syntax/WrongLang.kt`",
        "misplaced fixture `kotlin/01-syntax/WrongLang.java`",
        "misplaced file `java/OutsideGroup.java`",
        "misplaced file `java/01-syntax/nested/TooDeep.java`",
        "unexpected file `java/01-syntax/notes.txt`",
        "unknown language directory `scala`",
    ] {
        assert!(
            joined.contains(expected),
            "missing {expected:?} in:\n{joined}"
        );
    }

    let missing = discover_fixtures(
        &tree.path().join("does-not-exist"),
        TreeLayout {
            depth: TreeDepth::Grouped,
            sidecar_suffixes: &[".gold"],
            cross_language_exceptions: &[],
        },
    )
    .expect_err("missing root must fail");
    assert!(missing[0].contains("cannot read directory"), "{missing:?}");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let locked_root = tempfile::tempdir().unwrap();
        let locked = locked_root.path().join("java/01-syntax");
        fs::create_dir_all(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        // Root (uid 0) bypasses 0o000 permissions, so only assert when read_dir fails.
        let actually_unreadable = fs::read_dir(&locked).is_err();
        let result = discover_fixtures(
            locked_root.path(),
            TreeLayout {
                depth: TreeDepth::Grouped,
                sidecar_suffixes: &[".gold"],
                cross_language_exceptions: &[],
            },
        );
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        if actually_unreadable {
            let errs = result.expect_err("unreadable directory must fail");
            assert!(
                errs[0].contains("cannot read directory")
                    && errs[0].contains(&locked.display().to_string()),
                "{errs:?}"
            );
        }
    }
}

#[test]
fn discover_projects_finds_every_directory_and_rejects_misplaced_files() {
    let valid = tempfile::tempdir().unwrap();
    let write = |base: &Path, rel: &str, text: &str| {
        let p = base.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    };
    write(valid.path(), "alpha/A.java", "class A {}\n");
    write(valid.path(), "alpha/project.gold", "## Source\n");
    write(valid.path(), "beta/B.kt", "class B\n");
    write(valid.path(), "beta/project.gold", "## Source\n");
    let found = discover_projects(valid.path()).expect("valid projects");
    assert_eq!(
        found,
        vec![valid.path().join("alpha"), valid.path().join("beta")]
    );

    let invalid = tempfile::tempdir().unwrap();
    write(invalid.path(), "stray.txt", "oops\n");
    write(invalid.path(), "empty/project.gold", "## Source\n");
    write(invalid.path(), "bad/A.java", "class A {}\n");
    write(invalid.path(), "bad/notes.txt", "stray\n");
    let errors = discover_projects(invalid.path()).expect_err("invalid projects must fail");
    let joined = errors.join("\n");
    assert!(joined.contains("stray.txt"), "{joined}");
    assert!(joined.contains("contains no Java or Kotlin"), "{joined}");
    assert!(joined.contains("notes.txt"), "{joined}");
}
