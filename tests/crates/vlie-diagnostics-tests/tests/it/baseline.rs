// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use proptest::prelude::*;
use smol_str::SmolStr;
use vlie_diagnostics::{Baseline, Counterpart, Diagnostic, DiagnosticKind};

const ROOT: &str = "/workspace/project";

fn baseline() -> Baseline {
    Baseline::new(Path::new(ROOT), Path::new("/real/workspace/project"))
}

/// Whether the record of `recorded` takes `current` of the same code.
fn matches(code: &str, recorded: &str, current: &str) -> bool {
    let mut baseline = baseline();
    baseline.record(Path::new("A.java"), code.to_owned(), recorded);
    baseline.suppress(Path::new("A.java"), code, current)
}

/// The message a diagnostic of `kind` has with `args`.
fn message(kind: DiagnosticKind, args: &[&str]) -> String {
    let args = args.iter().map(|&arg| SmolStr::from(arg));
    Diagnostic::of_compilation(kind, args)
        .message()
        .into_owned()
}

#[test]
fn baseline_counts_normalize_paths_and_stabilize_volatile_messages() {
    let mut baseline = baseline();
    assert!(baseline.is_empty());

    baseline.record(
        Path::new("src/./sub/../A.java"),
        "J03001".to_string(),
        "unused import",
    );
    baseline.record(
        Path::new("/real/workspace/project/src/A.java"),
        "J03001".to_string(),
        "unused import",
    );
    baseline.record(
        Path::new("/workspace/project/pom.xml"),
        "J33061".to_string(),
        "Workspace root '/old/checkout' has unknown dependencies (affected file count 12). Run sync.",
    );
    baseline.record(
        Path::new("/workspace/project/pom.xml"),
        "J33062".to_string(),
        "Workspace '/old/checkout' has compilations missing a compiler JDK",
    );
    baseline.record(
        Path::new("/workspace/project/src/A.java"),
        "J33025".to_string(),
        "processor error (reported by the build's javac at sync 2026-01-01T00:00:00Z) [partial analysis]",
    );
    assert!(!baseline.is_empty());

    // Per-file matcher clones counts independently without mutating Baseline.
    let mut matcher = baseline
        .file_matcher(Path::new("/workspace/project/src/A.java"))
        .expect("entries recorded for src/A.java");
    assert!(matcher.suppress("J03001", "unused import"));
    assert!(matcher.suppress("J03001", "unused import"));
    assert!(!matcher.suppress("J03001", "unused import"));
    assert!(matcher.suppress(
        "J33025",
        "processor error (reported by the build's javac at sync 2026-12-29T18:00:00Z) [partial analysis]",
    ));
    assert!(
        baseline
            .file_matcher(Path::new("src/Missing.java"))
            .is_none()
    );

    // Direct suppress on Baseline normalizes canonical root and volatile templates.
    assert!(baseline.suppress(
        Path::new("/real/workspace/project/pom.xml"),
        "J33061",
        "Workspace root '/new/checkout' has unknown dependencies (affected file count 99). Run sync.",
    ));
    assert!(!baseline.suppress(
        Path::new("/real/workspace/project/pom.xml"),
        "J33061",
        "Workspace root '/new/checkout' has unknown dependencies (affected file count 99). Run sync.",
    ));
    assert!(baseline.suppress(
        Path::new("pom.xml"),
        "J33062",
        "Workspace '/new/checkout' has compilations missing a compiler JDK",
    ));
    assert!(!baseline.suppress(Path::new("src/Unknown.java"), "J03001", "unused import"));
}

#[test]
fn an_occurrence_matches_its_own_file_code_and_message() {
    let recorded = || {
        let mut baseline = baseline();
        baseline.record(Path::new("src/A.java"), "J03001".to_owned(), "unused");
        baseline
    };
    assert!(recorded().suppress(Path::new("src/A.java"), "J03001", "unused"));
    for (file, code, message) in [
        ("src/B.java", "J03001", "unused"),
        ("A.java", "J03001", "unused"),
        ("src/A.java", "J03002", "unused"),
        ("src/A.java", "J03001", "Unused"),
        ("src/A.java", "J03001", ""),
    ] {
        let mut baseline = recorded();
        assert!(!baseline.suppress(Path::new(file), code, message));
        // What matched nothing used nothing up.
        assert!(baseline.suppress(Path::new("src/A.java"), "J03001", "unused"));
        let mut matcher = recorded().file_matcher(Path::new("src/A.java")).unwrap();
        let of_the_file = file == "src/A.java" && matcher.suppress(code, message);
        assert!(!of_the_file, "{file} {code} {message}");
    }
}

/// A matcher starts from what the baseline still holds, and leaves it so.
#[test]
fn a_matcher_counts_apart_from_the_baseline() {
    let file = Path::new("A.java");
    let mut baseline = baseline();
    for _ in 0..2 {
        baseline.record(file, "J03001".to_owned(), "unused");
    }
    assert!(baseline.suppress(file, "J03001", "unused"));
    for _ in 0..2 {
        let mut matcher = baseline.file_matcher(file).unwrap();
        assert!(matcher.suppress("J03001", "unused"));
        assert!(!matcher.suppress("J03001", "unused"));
    }
    assert!(baseline.suppress(file, "J03001", "unused"));
    assert!(!baseline.suppress(file, "J03001", "unused"));
}

/// Every finding javac reported at a sync states the time of it, which the
/// next sync changes. Each of them stays the same finding, and a finding of
/// another text or processor doesn't match it.
#[test]
fn a_finding_of_a_later_sync_is_the_recorded_one() {
    let mut timed = 0;
    for &kind in DiagnosticKind::ALL {
        let Counterpart::Javac(_) = kind.counterpart() else {
            continue;
        };
        if !kind.message().contains("at sync {2}") {
            continue;
        }
        timed += 1;
        let code = kind.code();
        let at = |text, time| message(kind, &[text, "p.Processor", time]);
        let (old, new) = (
            at("No builder", "2026-01-01"),
            at("No builder", "2026-12-29"),
        );
        assert_ne!(old, new);
        for suffix in ["", " [only in app, lib]", " [partial analysis]"] {
            let end = |message: &str| format!("{message}{suffix}");
            assert!(matches(code, &end(&old), &end(&new)), "{code}{suffix}");
        }
        assert!(
            !matches(code, &old, &at("No getter", "2026-12-29")),
            "{code}"
        );
        assert!(
            !matches(
                code,
                &format!("{old} [only in app]"),
                &format!("{new} [only in lib]")
            ),
            "{code}"
        );
        // Text after the time that no report adds is part of the finding.
        assert!(
            !matches(code, &format!("{old} more"), &format!("{new} more")),
            "{code}"
        );
        // Another code whose text happens to be the same states no time.
        assert!(!matches("J03001", &old, &new));
    }
    assert_eq!(timed, 12);
}

/// The processor findings whose whole text comes from the build carry the time
/// in that text.
#[test]
fn a_finding_that_forwards_its_whole_text_keeps_no_time() {
    for kind in [
        DiagnosticKind::from_code("J33039"),
        DiagnosticKind::from_code("J33040"),
        DiagnosticKind::from_code("J33041"),
        DiagnosticKind::from_code("J33042"),
    ] {
        let kind = kind.unwrap();
        let at = |time: &str| {
            let text = format!("Text (reported by the build's javac at sync {time})");
            message(kind, &[&text])
        };
        assert!(matches(kind.code(), &at("1"), &at("2")), "{}", kind.code());
        assert!(!matches(kind.code(), "Text 1", "Text 2"), "{}", kind.code());
    }
}

/// The workspace's folder and the count of its files differ between two
/// checkouts of one project; what else the message says doesn't.
#[test]
fn a_workspace_finding_survives_a_move_and_another_file_count() {
    let unknown = DiagnosticKind::from_code("J33061").unwrap();
    let missing = DiagnosticKind::from_code("J33062").unwrap();
    let old = message(unknown, &["/old/it's here", "12"]);
    let new = message(unknown, &["/new", "3"]);
    assert!(matches("J33061", &old, &new));
    for other in [
        new.replace("3)", "many)"),
        new.replace("3)", "-1)"),
        new.replace("). ", ") "),
        new.replace("Workspace root '", "Workspace '"),
        new.replace("Sync", "Build"),
    ] {
        assert!(!matches("J33061", &old, &other), "{other}");
    }
    assert!(!matches("J33062", &old, &new), "the other code's template");

    let old = message(missing, &["/old", "the JDK"]);
    assert!(matches(
        "J33062",
        &old,
        &message(missing, &["/new", "the JDK"])
    ));
    let sdk = message(missing, &["/new", "the Android SDK"]);
    assert!(!matches("J33062", &old, &sdk));
    assert!(!matches(
        "J33061",
        &old,
        &message(missing, &["/new", "the JDK"])
    ));
}

/// A report holds a file's path as the platform that wrote it spells it, and
/// the workspace's own folder takes the same form.
#[cfg(unix)]
#[test]
fn the_separator_of_another_platform_names_the_same_file() {
    for root in ["/w/project", r"/w\project", r"/w/a\b"] {
        let root = Path::new(root);
        for spelling in [
            r"src\A.java".to_owned(),
            format!("{}/src/A.java", root.display()),
        ] {
            let mut baseline = Baseline::new(root, root);
            baseline.record(Path::new(&spelling), "J03001".to_owned(), "unused");
            assert!(
                baseline.suppress(Path::new("src/A.java"), "J03001", "unused"),
                "{spelling} below {}",
                root.display()
            );
        }
    }
}

/// A file outside the workspace keeps its whole path, and `..` at the root of
/// the file system stays there.
#[test]
fn a_file_outside_the_workspace_keeps_its_path() {
    let matched = |recorded: &str, current: &str| {
        let mut baseline = baseline();
        baseline.record(Path::new(recorded), "J03001".to_owned(), "unused");
        baseline.suppress(Path::new(current), "J03001", "unused")
    };
    assert!(matched("../lib/A.java", "/workspace/lib/A.java"));
    assert!(matched("/../../lib/A.java", "/lib/A.java"));
    assert!(!matched("/workspace/project-2/A.java", "A.java"));
    assert!(!matched("/lib/A.java", "lib/A.java"));
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(1),
        ..ProptestConfig::with_cases(256)
    })]

    /// A baseline is a multiset of file, code and message: however the paths
    /// are spelled, it takes each occurrence as often as it was recorded.
    #[test]
    fn prop_each_occurrence_is_taken_as_often_as_it_was_recorded(
        recorded in prop::collection::vec((0..3usize, 0..3usize, 0..2usize, 0..2usize), 0..20),
        current in prop::collection::vec((0..3usize, 0..3usize, 0..2usize, 0..2usize), 0..30),
    ) {
        const FILES: [&str; 3] = ["A.java", "src/A.java", "src/B.kt"];
        const CODES: [&str; 2] = ["J03001", "J33025"];
        const MESSAGES: [&str; 2] = ["one", "two"];
        let spell = |(file, form, ..): &(usize, usize, usize, usize)| match form {
            0 => FILES[*file].to_owned(),
            1 => format!("/real{ROOT}/./{}", FILES[*file]),
            _ => format!("{ROOT}/x/../{}", FILES[*file]),
        };
        let mut baseline = baseline();
        let mut left = [[[0usize; 2]; 2]; 3];
        for finding in &recorded {
            let (file, _, code, message) = *finding;
            baseline.record(Path::new(&spell(finding)), CODES[code].to_owned(), MESSAGES[message]);
            left[file][code][message] += 1;
        }
        prop_assert_eq!(baseline.is_empty(), recorded.is_empty());
        for finding in &current {
            let (file, _, code, message) = *finding;
            let count = &mut left[file][code][message];
            let expected = *count > 0;
            *count = count.saturating_sub(1);
            let path = spell(finding);
            prop_assert_eq!(
                baseline.suppress(Path::new(&path), CODES[code], MESSAGES[message]),
                expected
            );
        }
    }
}
