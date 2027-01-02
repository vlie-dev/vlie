// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_extension_abi::FilePrecondition;
use vlie_extension_starlark::Stability;
use vlie_salsa::VlieDatabase;
use vlie_script_execution::{
    Limits,
    run::Run,
    selection::{Selection, globs, matching_files},
    snapshot::Snapshot,
};

use crate::support::{MemoryScriptAnalysis, ROOT, run, workspace};

#[test]
fn glob_stars_respect_path_components_and_invalid_patterns_fail() {
    let flat = globs(["src/*.java"]).unwrap();
    assert!(flat.is_match("src/A.java"));
    assert!(!flat.is_match("src/q/A.java"));
    assert!(!flat.is_match("src/A.kt"));
    let nested = globs(["src/**/*.java", "*.kt"]).unwrap();
    assert!(nested.is_match("src/A.java"));
    assert!(nested.is_match("src/q/A.java"));
    assert!(nested.is_match("Root.kt"));
    assert!(!nested.is_match("src/q/A.kt"));
    assert!(!globs([]).unwrap().is_match("Root.kt"));
    assert!(globs(["["]).is_err());
    assert!(Selection::new(&[FilePrecondition::Glob("[".into())]).is_err());
}

#[test]
fn matching_files_combines_glob_and_name_preconditions_in_path_order() {
    let db = workspace(&[
        ("z/Z.java", "class Z { Marker marker; }"),
        ("a/A.kt", "class A"),
        ("a/No.java", "class No { Markers marker; }"),
        ("b/B.java", "class B { Marker marker; }"),
    ]);
    let select = Selection::new(&[
        FilePrecondition::Name("p.Marker".into()),
        FilePrecondition::Glob("a/*.kt".into()),
    ])
    .unwrap();
    let chosen = Run::new(
        Snapshot {
            db: db.db().clone(),
            root: ROOT.into(),
            analysis: Arc::new(MemoryScriptAnalysis::default()),
            scripts: vlie_script_api::packaged_scripts(Vec::new),
        },
        Stability::Experimental,
        Limits::default(),
        false,
        Some(select),
        None,
    );
    let paths = |run: &Run, patterns| {
        matching_files(run, db.db(), patterns)
            .iter()
            .map(|file| run.shown_path(file.path(db.db())).to_owned())
            .collect::<Vec<_>>()
    };
    assert!(chosen.has_selection());
    assert_eq!(paths(&chosen, None), ["a/A.kt", "b/B.java", "z/Z.java"]);
    let java = globs(["**/*.java"]).unwrap();
    assert_eq!(paths(&chosen, Some(&java)), ["b/B.java", "z/Z.java"]);
    let all = run(db.db(), Limits::default());
    assert!(!all.has_selection());
    assert_eq!(
        paths(&all, None),
        ["a/A.kt", "a/No.java", "b/B.java", "z/Z.java"]
    );
    assert!(matching_files(&all, &VlieDatabase::default(), None).is_empty());
}
