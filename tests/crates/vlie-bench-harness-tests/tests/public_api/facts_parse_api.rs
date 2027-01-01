// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use vlie_bench_harness::facts::schema::{Pos, Span};
use vlie_bench_harness::facts::{Facts, derive};

const SAMPLE: &str = include_str!("../fixtures/facts-sample.jsonl");

#[test]
fn a_facts_file_without_a_summary_is_rejected() {
    let cut: String = SAMPLE.lines().take(3).map(|l| format!("{l}\n")).collect();
    let error = Facts::parse(Path::new("/p"), &cut).unwrap_err();
    assert!(error.to_string().contains("no summary line"), "{error}");
}

#[test]
fn a_project_with_no_model_fails_naming_it() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("unsynced");
    std::fs::create_dir_all(&project).unwrap();
    let error = derive(&project, Path::new("/no/jdk"), 0).unwrap_err();
    assert!(error.to_string().contains("project unsynced"), "{error}");
    assert!(error.to_string().contains("vlie sync"), "{error}");
}

#[test]
fn a_position_reads_as_line_and_character() {
    let at = Pos(4, 9).shifted(2);
    assert_eq!((at.line(), at.character()), (4, 11));
    assert_eq!(Span(1, 2, 3, 4).end(), Pos(3, 4));
}
