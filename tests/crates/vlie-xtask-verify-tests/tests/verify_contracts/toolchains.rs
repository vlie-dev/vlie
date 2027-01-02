// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use vlie_test_mocks::xtask_external::ScriptedCalls;
use vlie_test_mocks::xtask_files::MemoryFiles;
use vlie_xtask_verify::verify::toolchains::{Existing, Toolchains};

fn find(
    files: &MemoryFiles,
    existing: &Existing,
    answers: &[Option<&str>],
) -> (Toolchains, Vec<String>) {
    let mut script = ScriptedCalls::new(answers.iter().map(|answer| answer.map(str::to_owned)));
    let tools = Toolchains::discover(files, existing, |tool| {
        script.call(tool.to_owned()).unwrap()
    });
    (tools, script.calls().to_vec())
}

#[test]
fn caller_toolchain_overrides_are_never_replaced_or_probed() {
    let files = MemoryFiles::default();
    let (tools, calls) = find(
        &files,
        &Existing {
            java_home: true,
            kotlin_stdlib: true,
        },
        &[],
    );
    assert!(calls.is_empty());
    assert_eq!(tools.java_home, None);
    assert_eq!(tools.kotlin_stdlib, None);
}

#[test]
fn first_valid_kotlin_layout_wins_and_java_must_be_a_directory() {
    let mut files = MemoryFiles::default();
    files.directory(Path::new("java"));
    files.insert(
        PathBuf::from("kotlin/kotlinc/lib/kotlin-stdlib.jar"),
        b"first".to_vec(),
    );
    files.insert(
        PathBuf::from("kotlin/lib/kotlin-stdlib.jar"),
        b"second".to_vec(),
    );
    let (tools, calls) = find(
        &files,
        &Existing {
            java_home: false,
            kotlin_stdlib: false,
        },
        &[Some("java"), Some("kotlin")],
    );
    assert_eq!(calls, ["java", "kotlin"]);
    assert_eq!(tools.java_home.as_deref(), Some("java"));
    assert_eq!(
        tools.kotlin_stdlib.map(PathBuf::from),
        Some(PathBuf::from("kotlin/kotlinc/lib/kotlin-stdlib.jar"))
    );
}

#[test]
fn flat_kotlin_layout_works_when_nested_candidate_is_not_a_file() {
    let mut files = MemoryFiles::default();
    files.directory(Path::new("kotlin/kotlinc/lib/kotlin-stdlib.jar"));
    files.insert(
        PathBuf::from("kotlin/lib/kotlin-stdlib.jar"),
        b"jar".to_vec(),
    );
    let (tools, calls) = find(
        &files,
        &Existing {
            java_home: true,
            kotlin_stdlib: false,
        },
        &[Some("kotlin")],
    );
    assert_eq!(calls, ["kotlin"]);
    assert_eq!(
        tools.kotlin_stdlib.map(PathBuf::from),
        Some(PathBuf::from("kotlin/lib/kotlin-stdlib.jar"))
    );
}

#[test]
fn absent_or_wrong_toolchain_paths_do_not_set_environment_variables() {
    let mut files = MemoryFiles::default();
    files.insert(PathBuf::from("java"), b"file".to_vec());
    let (tools, calls) = find(
        &files,
        &Existing {
            java_home: false,
            kotlin_stdlib: false,
        },
        &[Some("java"), Some("kotlin")],
    );
    assert_eq!(calls, ["java", "kotlin"]);
    assert_eq!(tools.java_home, None);
    assert_eq!(tools.kotlin_stdlib, None);
    let (tools, calls) = find(
        &files,
        &Existing {
            java_home: false,
            kotlin_stdlib: true,
        },
        &[None],
    );
    assert_eq!(calls, ["java"]);
    assert_eq!(tools.java_home, None);
    assert_eq!(tools.kotlin_stdlib, None);
}
