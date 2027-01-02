// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Single-module source path and class output tests.

use std::path::PathBuf;

use vlie_analysis_modules::module_graph::placement_checks::path_under_dir;

/// `path_under_dir` lexically normalizes `.` and `..` segments, handles
/// relative and absolute roots, rejects empty or escaping directories, and
/// requires a `/` path boundary.
#[test]
fn path_under_dir_normalizes_dot_parent_and_root_paths() {
    let empty_output = vlie_salsa::ClassOutputDirectory::from(Some(PathBuf::new()));
    assert!(path_under_dir(
        "com/x/A.java",
        empty_output.as_deref().unwrap()
    ));
    let cases = [
        ("com/x/A.java", ".", true),
        ("A.java", ".", true),
        ("com/x/A.java", "target/..", true),
        ("com/x/A.java", "./target/..", true),
        ("/abs/A.java", ".", false),
        ("C:/abs/A.java", ".", false),
        ("", ".", false),
        ("/workspace/A.java", "/..", true),
        ("com/x/A.java", "", false),
        ("com/x/A.java", "..", false),
        ("com/x/A.java", "target/../..", false),
        (
            "/workspace/target/classes/com/x/A.java",
            "/workspace/sub/../target/./classes/",
            true,
        ),
        (
            "/workspace/target/classes_extra/com/x/A.java",
            "/workspace/sub/../target/classes",
            false,
        ),
        ("/workspace/A.java", "/", true),
        ("workspace/A.java", "/", false),
        ("target/classes/A.java", "target/classes", true),
        ("target/classes", "target/classes", false),
    ];
    for (path, dir, expected) in cases {
        assert_eq!(
            path_under_dir(path, std::path::Path::new(dir)),
            expected,
            "path={path:?}, dir={dir:?}"
        );
    }
}
