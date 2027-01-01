// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie::cli::{OutputFormat, QueryWorkspace};
use vlied::query_cli::*;
use vlied_navigation::navigation::{Declaration, Location};
use vlied_navigation::navigation::{Query, Row};

#[test]
fn text_formats_rows_including_indented_and_untargeted_declarations() {
    let _cache = crate::engine_test_cache();
    let loc = Row::Location(Location {
        path: "src/A.java".into(),
        line: 3,
        column: 7,
        target: "pkg.A".into(),
    });
    assert_eq!(text(&loc), "src/A.java:3:7 pkg.A");

    let untargeted = Row::Declaration(Declaration {
        path: "src/A.java".into(),
        line: 10,
        column: 5,
        kind: "method",
        name: "run".into(),
        target: None,
        depth: Some(2),
    });
    assert_eq!(text(&untargeted), "    src/A.java:10:5 method -");

    let targeted = Row::Declaration(Declaration {
        path: "src/A.java".into(),
        line: 1,
        column: 1,
        kind: "class",
        name: "A".into(),
        target: Some("pkg.A".into()),
        depth: None,
    });
    assert_eq!(text(&targeted), "src/A.java:1:1 class pkg.A");

    assert_eq!(
        text(&Row::Hover {
            markdown: "`int`".into(),
            text: "int".into(),
        }),
        "int"
    );
    assert_eq!(
        text(&Row::Type {
            ty: "String".into()
        }),
        "String"
    );
}

#[test]
fn omitted_notice_uses_singular_and_plural_nouns() {
    let _cache = crate::engine_test_cache();
    assert_eq!(
        omitted_notice(1, 1),
        "vlie: 1 more result in 1 file not shown; pass --limit 0 or narrow the target"
    );
    assert_eq!(
        omitted_notice(3, 1),
        "vlie: 3 more results in 1 file not shown; pass --limit 0 or narrow the target"
    );
    assert_eq!(
        omitted_notice(5, 2),
        "vlie: 5 more results in 2 files not shown; pass --limit 0 or narrow the target"
    );
}

#[test]
fn run_rejects_non_directory_root_with_exit_2() {
    let _cache = crate::engine_test_cache();
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("does-not-exist");
    let code = run(
        Query::Hover {
            target: "Foo".into(),
        },
        None,
        QueryWorkspace {
            root: missing,
            no_sync: true,
        },
        Context {
            config: None,
            quiet: true,
            format: OutputFormat::Text,
            stderr_terminal: false,
            workspace: None,
            daemon_process: None,
        },
    );
    assert_eq!(code, 2);
}
