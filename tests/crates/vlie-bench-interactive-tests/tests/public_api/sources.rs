// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which source files a run measures, and what it records when it lacks them.

use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};

use vlie_bench_interactive::lsp::sources::{
    Documents, Gaps, LARGEST_DOCUMENT_LINES, language_id, source_files, source_files_with,
};
use vlie_bench_interactive::lsp::{SHORT_DOCUMENT_LINES, measured_file};

fn sources(files: &[(usize, &str)]) -> Vec<(usize, PathBuf)> {
    files
        .iter()
        .map(|&(lines, name)| (lines, PathBuf::from(name)))
        .collect()
}

#[test]
fn a_file_is_opened_under_its_language() {
    for (file, language) in [
        ("A.kt", "kotlin"),
        ("A.java", "java"),
        ("a.kt/A.java", "java"),
        ("kt", "java"),
    ] {
        assert_eq!(language_id(Path::new(file)), language, "{file}");
    }
}

#[test]
fn the_largest_file_within_the_limit_is_chosen() {
    for (files, chosen) in [
        (&[(10, "a"), (5000, "b"), (20, "c")][..], Some("b")),
        (&[(10, "a"), (5001, "b"), (4999, "c")], Some("c")),
        (&[(5000, "b"), (5000, "a")], Some("b")),
        (&[(5001, "a")], None),
        (&[], None),
    ] {
        let sources = sources(files);
        let mut gaps = Gaps::default();
        assert_eq!(
            Documents::choose("p", &sources, &mut gaps).map(|d| d.measured),
            chosen.map(Path::new),
            "{files:?}"
        );
    }
}

/// A session measures a file of up to 5,000 lines, formats one of up to 1,000
/// (REQ-3902), and asks for tokens near 1,000.
#[test]
fn a_session_chooses_a_document_for_each_request() {
    assert_eq!((LARGEST_DOCUMENT_LINES, SHORT_DOCUMENT_LINES), (5000, 1000));
    let all = sources(&[
        (5001, "huge"),
        (5000, "large"),
        (1001, "near"),
        (1000, "short"),
    ]);
    let mut gaps = Gaps::default();
    let documents = Documents::choose("p (java)", &all, &mut gaps).unwrap();
    assert_eq!(documents.measured, Path::new("large"));
    assert_eq!(documents.short, Some(Path::new("short")));
    assert_eq!(documents.tokens, Some(Path::new("short")));
    assert!(gaps.without_tokens.is_empty() && gaps.failures.is_empty());

    let none = sources(&[(5001, "huge")]);
    assert!(Documents::choose("p (kt)", &none, &mut gaps).is_none());
    assert!(gaps.without_tokens.is_empty() && gaps.failures.is_empty());

    let small = sources(&[(2000, "only")]);
    let documents = Documents::choose("p (kt)", &small, &mut gaps).unwrap();
    assert_eq!((documents.short, documents.tokens), (None, None));
    assert_eq!(gaps.without_tokens, ["p (kt)"]);
}

#[test]
fn formatting_takes_the_short_document_only_past_a_thousand_lines() {
    for (short, lines, chosen) in [
        (Some("short"), 1000, Some("measured")),
        (Some("short"), 1001, Some("short")),
        (None, 1001, None),
        (None, 1, Some("measured")),
    ] {
        let documents = Documents {
            measured: Path::new("measured"),
            short: short.map(Path::new),
            tokens: None,
        };
        assert_eq!(
            documents.formatting_file(lines),
            chosen.map(Path::new),
            "{short:?}, {lines} lines"
        );
    }
}

/// A project is measured when it is there, and under the gate also needs its
/// model.
#[test]
fn a_project_without_its_directory_or_model_is_a_gap() {
    for (gate, present, modeled, gap) in [
        (false, true, false, None),
        (true, true, true, None),
        (
            true,
            true,
            false,
            Some("missing prepared project model for p"),
        ),
        (false, false, false, Some("missing project p")),
        (true, false, true, Some("missing project p")),
    ] {
        let mut gaps = Gaps::default();
        let admitted = gaps.admits("p", gate, present, modeled);
        let case = format!("gate {gate}, present {present}, modeled {modeled}");
        assert_eq!(admitted, gap.is_none(), "{case}");
        assert_eq!(gaps.failures, Vec::from_iter(gap), "{case}");
    }
}

#[test]
fn a_named_project_without_a_file_to_measure_ends_an_ungated_run() {
    for (named, gate, fails) in [
        (true, false, true),
        (true, true, false),
        (false, false, false),
        (false, true, false),
    ] {
        let mut gaps = Gaps::default();
        let result = gaps.unmeasured("p", Path::new("/corpus/p"), named, gate);
        let case = format!("named {named}, gate {gate}");
        assert_eq!(result.is_err(), fails, "{case}");
        if let Err(error) = result {
            let error = error.to_string();
            assert!(
                error.contains("up to 5000 lines in p at /corpus/p"),
                "{error}"
            );
            assert!(gaps.failures.is_empty(), "{case}");
        } else {
            assert_eq!(gaps.failures, ["no source file in p"], "{case}");
        }
    }
}

/// A selection that failed is a failure of the gate and ends any other run.
/// It exempts no project from the token rows.
#[test]
fn a_failed_selection_is_recorded_only_under_the_gate() {
    let failed = || Err::<(), _>(anyhow::anyhow!("denied").context("listing p"));
    let mut gaps = Gaps::default();
    assert_eq!(gaps.selected("p (kt)", true, Ok(7)).unwrap(), Some(7));
    assert!(gaps.failures.is_empty());
    assert_eq!(gaps.selected("p (kt)", true, failed()).unwrap(), None);
    assert_eq!(gaps.failures, ["p (kt): listing p: denied"]);
    assert!(gaps.selected("p (kt)", false, failed()).is_err());
    assert_eq!(gaps.failures.len(), 1);
    assert!(gaps.without_tokens.is_empty());
}

#[test]
fn a_project_with_no_file_near_a_thousand_lines_is_exempt_from_tokens() {
    let mut gaps = Gaps::default();
    let near = sources(&[(1000, "near")]);
    assert_eq!(gaps.tokens_file("a", &near), Some(Path::new("near")));
    assert_eq!(gaps.tokens_file("b", &sources(&[(10, "small")])), None);
    assert_eq!(gaps.without_tokens, ["b"]);
}

/// A corpus under a directory named `build` still has files to measure; only a
/// `build` directory inside the project is skipped.
#[test]
fn source_files_are_the_languages_own_outside_build_directories() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("build");
    for (file, text) in [
        ("src/A.java", "class A {}\n"),
        ("src/B.kt", "class B\nclass C"),
        ("src/build.java", "\n\n\n"),
        ("src/notes.txt", "text"),
        ("build/Generated.java", "class G {}\n"),
        ("src/build/Generated.java", "class G {}\n"),
    ] {
        let path = project.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    for (language, expected) in [
        ("java", vec![(1, "src/A.java"), (3, "src/build.java")]),
        ("kt", vec![(2, "src/B.kt")]),
    ] {
        let mut found = source_files(&project, language).unwrap();
        found.sort_by(|a, b| a.1.cmp(&b.1));
        let expected: Vec<(usize, PathBuf)> = expected
            .into_iter()
            .map(|(lines, file)| (lines, project.join(file)))
            .collect();
        assert_eq!(found, expected, "{language}");
    }
    assert_eq!(
        measured_file(&project, "java").unwrap(),
        Some(project.join("src/build.java"))
    );
}

/// A source or a directory that can't be read fails the selection, which would
/// otherwise measure another file or report that none is eligible. A file that
/// isn't UTF-8 is none a session could open.
#[test]
fn a_selection_that_misses_a_source_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for name in ["A.java", "B.java"] {
        std::fs::write(dir.join(name), "// line\n").unwrap();
    }
    let failing = |kind: ErrorKind| {
        source_files_with(dir, "java", |path| {
            if path.ends_with("B.java") {
                Err(Error::from(kind))
            } else {
                Ok("// line\n".to_string())
            }
        })
    };
    let error = failing(ErrorKind::PermissionDenied).unwrap_err();
    assert!(format!("{error:#}").contains("B.java"), "{error:#}");
    assert_eq!(
        failing(ErrorKind::InvalidData).unwrap(),
        [(1, dir.join("A.java"))]
    );
    assert!(measured_file(&dir.join("missing"), "java").is_err());
}
