// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Transform primitives on a shared snapshot.

use vlie_salsa::VlieDatabase;
use vlie_script::{Limits, Script, ScriptError};
use vlie_service::transaction::{RefactoringTransaction, apply};

use crate::support::{run_with, workspace};

fn transaction(db: &VlieDatabase, source: &str) -> Result<RefactoringTransaction, ScriptError> {
    let result = run_with(
        db,
        &Script::text("transform", source),
        &[],
        Limits::default(),
    )
    .result?;
    Ok(*result.transaction.expect("returned edits"))
}

fn changed(db: &VlieDatabase, tx: &RefactoringTransaction, path: &str) -> String {
    for edit in &tx.file_edits {
        let file = db.lookup_file(edit.file).expect("source file");
        if file.path(db).ends_with(path) {
            return apply(file.content(db), &edit.edits);
        }
    }
    panic!("no edits for {path}");
}

#[test]
fn rename_and_package_move_update_java_and_kotlin() {
    let db = workspace(&[
        (
            "p/Clock.java",
            "package p; public class Clock { public static int now() { return 1; } }",
        ),
        (
            "q/Use.java",
            "package q; import p.Clock; class Use { int time() { return Clock.now(); } }",
        ),
        (
            "q/Use.kt",
            "package q\nimport p.Clock\nfun time() = Clock.now()\n",
        ),
    ]);
    let tx = transaction(
        &db,
        r#"
def main(ctx, args):
    ctx.edits.rename(ctx.find('p.Clock#now').items[0], 'later')
    ctx.edits.move_package(ctx.file('p/Clock.java'), 'newpkg')
    return ctx.edits
"#,
    )
    .unwrap();
    let clock = changed(&db, &tx, "Clock.java");
    assert!(clock.contains("int later()"), "{clock}");
    assert!(clock.contains("package newpkg;"), "{clock}");
    for path in ["Use.java", "Use.kt"] {
        let user = changed(&db, &tx, path);
        assert!(user.contains("Clock.later()"), "{user}");
        assert!(user.contains("import newpkg.Clock"), "{user}");
    }
    assert_eq!(tx.clone().validate(&*db).unwrap(), tx);
}

#[test]
fn rename_and_import_in_one_file() {
    let db = workspace(&[
        ("p/Clock.java", "package p; public class Clock {}"),
        (
            "q/Use.java",
            "package q;\n\nimport p.Clock;\n\nclass Use { Clock clock; }\n",
        ),
    ]);
    let tx = transaction(
        &db,
        r#"
ctx.edits.rename(ctx.find('p.Clock').items[0], 'Timer')
ctx.edits.add_import(ctx.file('q/Use.java'), 'java.util.List')
ctx.edits
"#,
    )
    .unwrap();
    assert_eq!(
        changed(&db, &tx, "Use.java"),
        "package q;\n\nimport java.util.List;\nimport p.Timer;\n\nclass Use { Timer clock; }\n"
    );
    assert_eq!(tx.moves.len(), 1);
    let use_edit = tx
        .file_edits
        .iter()
        .find(|f| {
            db.lookup_file(f.file)
                .unwrap()
                .path(&*db)
                .ends_with("Use.java")
        })
        .unwrap();
    // One edit for the entire import block and one for the use of Timer.
    assert_eq!(use_edit.edits.len(), 2);
}

#[test]
fn overlapping_primitives_name_both_and_the_file() {
    let db = workspace(&[("Clock.java", "class Clock { int now() { return 1; } }")]);
    let error = transaction(
        &db,
        r#"
d = ctx.find('Clock#now').items[0]
ctx.edits.rename(d, 'later')
ctx.edits.replace(d.location, 'soon')
ctx.edits
"#,
    )
    .unwrap_err()
    .to_string();
    for part in ["edits overlap", "rename(", "replace(", "Clock.java:1"] {
        assert!(error.contains(part), "{error}");
    }
}

#[test]
fn text_edits_require_host_locations_and_preserve_indent() {
    let db = workspace(&[("C.java", "class C {\n    int x;\n}\n")]);
    let error = transaction(
        &db,
        r#"
ctx.edits.replace(struct(path='C.java', line=2, column=9, end_line=2, end_column=10), 'y')
ctx.edits
"#,
    )
    .unwrap_err();
    assert!(error.to_string().contains("location"));
    let tx = transaction(
        &db,
        r#"
f = ctx.file('C.java')
n = f.node_at((2, 5))
ctx.edits.insert_before(n.location, '// note\n')
ctx.edits
"#,
    )
    .unwrap();
    let output = changed(&db, &tx, "C.java");
    let location =
        crate::support::eval(&db, "ctx.file('C.java').node_at((2, 5)).location").unwrap();
    assert!(
        output.contains("    // note\n    int x;"),
        "{location}: {output:?}"
    );
}

#[test]
fn a_second_pass_resolves_the_previous_pass_output() {
    use std::sync::atomic::AtomicBool;

    use crate::support::{invocation, snapshot};

    let mut db = workspace(&[("C.java", "class C { int old() { return 1; } }")]);
    let script = Script::text(
        "two passes",
        r#"
def main(ctx, args):
    old = ctx.find('C#old').items
    if old:
        ctx.edits.rename(old[0], 'middle')
        ctx.edits.next_pass()
    else:
        ctx.edits.rename(ctx.find('C#middle').items[0], 'last')
    return ctx.edits
"#,
    );
    let results = vlie_script::run_passes(
        invocation(&script, Limits::default()),
        &AtomicBool::new(false),
        2,
        &mut |previous| {
            if let Some(tx) = previous {
                for edit in &tx.file_edits {
                    let file = db.lookup_file(edit.file).unwrap();
                    let text = apply(file.content(&*db), &edit.edits);
                    db.set_file_text(file, &text);
                }
            }
            Ok(snapshot(&db))
        },
    )
    .unwrap();
    assert_eq!(results.len(), 2);
    let tx = results[1]
        .result
        .as_ref()
        .unwrap()
        .transaction
        .as_ref()
        .unwrap();
    assert!(changed(&db, tx, "C.java").contains("int last()"));
}

#[test]
fn kotlin_import_removal_and_text_replacements() {
    let db = workspace(&[(
        "K.kt",
        "package p\n\nimport java.util.List\nimport java.util.Map\n\nfun f() = 1\nfun g() = 2\n",
    )]);
    let tx = transaction(
        &db,
        r#"
f = ctx.file('K.kt')
ctx.edits.remove_import(f, 'java.util.Map')
ctx.edits.add_import(f, 'java.util.ArrayList')
ctx.edits.replace(ctx.find('p.f').items[0].location, 'h')
ctx.edits.insert_after(ctx.find('p.g').items[0].location, '/* comment */')
ctx.edits
"#,
    )
    .unwrap();
    assert_eq!(
        changed(&db, &tx, "K.kt"),
        concat!(
            "package p\n\nimport java.util.ArrayList\nimport java.util.List\n\n",
            "fun h() = 1\nfun g/* comment */() = 2\n"
        )
    );
}

#[test]
fn rename_conflicts_and_invalid_syntax_refuse_the_set() {
    let db = workspace(&[(
        "C.java",
        "class C { int a() { return 1; } int b() { return 2; } }",
    )]);
    let conflict = transaction(
        &db,
        "ctx.edits.rename(ctx.find('C#a').items[0], 'b')\nctx.edits",
    )
    .unwrap_err();
    assert!(conflict.to_string().contains("already declared"));
    let invalid = transaction(
        &db,
        "ctx.edits.delete(ctx.find('C#a').items[0].location)\nctx.edits",
    )
    .unwrap_err();
    assert!(invalid.to_string().contains("parse"));
}

#[test]
fn a_package_move_cannot_collide_with_a_class_in_the_destination() {
    let db = workspace(&[
        ("p/C.java", "package p; public class C {}"),
        ("q/C.kt", "package q\nclass C"),
    ]);
    let error = transaction(
        &db,
        "ctx.edits.move_package(ctx.file('p/C.java'), 'q')\nctx.edits",
    )
    .unwrap_err();
    assert!(error.to_string().contains("already declared"), "{error}");
}

#[test]
fn a_location_from_a_node_can_delete_a_statement() {
    let db = workspace(&[("C.java", "class C { void f() {return;} }\n")]);
    let tx = transaction(
        &db,
        "ctx.edits.delete(ctx.file('C.java').node_at((1, 23)).location)\nctx.edits",
    )
    .unwrap();
    assert_eq!(changed(&db, &tx, "C.java"), "class C { void f() {} }\n");
}

#[test]
fn invalid_names_and_overlapping_import_insertions_are_refused() {
    let db = workspace(&[("K.kt", "package p\nclass K\n")]);
    let error = transaction(
        &db,
        "ctx.edits.add_import(ctx.file('K.kt'), 'a; class C')\nctx.edits",
    )
    .unwrap_err();
    assert!(error.to_string().contains("invalid import name"));
    let error = transaction(
        &db,
        "ctx.edits.move_package(ctx.file('K.kt'), 'a..b')\nctx.edits",
    )
    .unwrap_err();
    assert!(error.to_string().contains("valid name"));
    let error = transaction(
        &db,
        r#"
f = ctx.file('K.kt')
ctx.edits.add_import(f, 'java.util.List')
ctx.edits.add_import(f, 'java.util.Map')
ctx.edits
"#,
    )
    .unwrap_err();
    assert!(error.to_string().contains("edits overlap"), "{error}");
}

#[test]
fn discarded_edits_and_packaged_read_only_scripts() {
    use std::sync::Arc;
    use vlie_starlark::{Stability, args::ArgSchema};

    let db = workspace(&[("C.java", "class C {}")]);
    let discarded = run_with(
        &db,
        &Script::text(
            "inline",
            "ctx.edits.add_import(ctx.file('C.java'), 'java.util.List')\n1",
        ),
        &[],
        Limits::default(),
    )
    .result
    .unwrap();
    assert!(discarded.transaction.is_none());
    assert_eq!(discarded.text, "1");
    let script = Script::packaged(
        "reader",
        Arc::from("def main(args):\n    return ctx.edits"),
        ArgSchema::default(),
        Stability::Experimental,
    );
    let error = run_with(&db, &script, &[], Limits::default())
        .result
        .unwrap_err();
    assert!(error.to_string().contains("only a packaged transform"));
}

#[test]
fn a_rename_preserves_the_kotlin_spelling_of_a_java_accessor() {
    let db = workspace(&[
        (
            "p/Clock.java",
            "package p; public class Clock { public int getSize() { return 1; } }",
        ),
        (
            "q/Use.kt",
            "package q\nimport p.Clock\nfun size(clock: Clock) = clock.size\n",
        ),
    ]);
    let tx = transaction(
        &db,
        "ctx.edits.rename(ctx.find('p.Clock#getSize').items[0], 'getCount')\nctx.edits",
    )
    .unwrap();
    assert!(changed(&db, &tx, "Clock.java").contains("int getCount()"));
    assert!(changed(&db, &tx, "Use.kt").contains("clock.count"));
}

#[test]
fn a_pass_request_needs_changes_and_respects_the_pass_bound() {
    use std::sync::atomic::AtomicBool;

    use crate::support::{invocation, snapshot};

    let db = workspace(&[("C.java", "class C { int old() { return 1; } }")]);
    for (source, reason) in [
        ("ctx.edits.next_pass()\nctx.edits", "nonempty edit set"),
        (
            concat!(
                "ctx.edits.rename(ctx.find('C#old').items[0], 'newName')\n",
                "ctx.edits.next_pass()\nctx.edits"
            ),
            "1-pass limit",
        ),
    ] {
        let script = Script::text("pass", source);
        let error = vlie_script::run_passes(
            invocation(&script, Limits::default()),
            &AtomicBool::new(false),
            1,
            &mut |previous| {
                assert!(previous.is_none());
                Ok(snapshot(&db))
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains(reason), "{error}");
    }
}

#[test]
fn transaction_calls_require_an_explicit_staging_mode() {
    let db = workspace(&[("C.java", "class C {}\n")]);
    let calls = [
        "replace('C.java', 6, 7, 'D')",
        "replace_lines('C.java', 1, 2, 'class D {}')",
        "insert('C.java', 0, '// note\\n')",
        "delete('C.java', 6, 7)",
        "create_file('D.kt', 'class D')",
        "delete_file('C.java')",
        "rename_file('C.java', 'D.java')",
        "rename_symbol('C', 'D')",
        "apply_fix('missing')",
        "format(['C.java'])",
        "organize_imports(['C.java'])",
    ];
    for call in calls {
        let error = crate::support::eval(&db, &format!("tx.{call}"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("read_only"), "{call}: {error}");
    }
}

#[test]
fn transaction_stages_java_and_kotlin_resource_and_text_edits() {
    use vlie_common::evaluation::{EvalMode, Verify};

    let db = workspace(&[("C.java", "class C {}\n"), ("K.kt", "class K\n")]);
    let script = Script::text(
        "transaction",
        "tx.replace('C.java', 6, 7, 'D')\ntx.delete_file('K.kt')\ntx.create_file('New.kt', 'class New\\n')\n42",
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let result = run_with(&db, &script, &[], Limits::default())
        .result
        .unwrap();
    assert_eq!(result.text, "42");
    let tx = result.transaction.unwrap();
    assert_eq!(changed(&db, &tx, "C.java"), "class D {}\n");
    assert_eq!(tx.deletes.len(), 1);
    assert_eq!(tx.creates, vec![("/w/New.kt".into(), "class New\n".into())]);
}

#[test]
fn transaction_verification_and_overlaps_are_independent() {
    use vlie_common::evaluation::{EvalMode, Verify};

    let db = workspace(&[("C.java", "class C {}\n")]);
    let invalid = Script::text("invalid", "tx.delete('C.java', 8, 10)");
    let evaluate = |script: Script, verify| {
        run_with(
            &db,
            &script.with_evaluation(EvalMode::DryRun, verify),
            &[],
            Limits::default(),
        )
        .result
    };
    assert!(evaluate(invalid.clone(), Verify::ParseOk).is_err());
    assert!(evaluate(invalid, Verify::None).is_ok());
    let overlap = Script::text(
        "overlap",
        "tx.replace('C.java', 6, 7, 'D')\ntx.delete('C.java', 6, 7)",
    );
    let error = evaluate(overlap, Verify::None).unwrap_err().to_string();
    assert!(error.contains("overlap"), "{error}");
}

#[test]
fn transaction_organizes_imports_after_a_cross_language_rename() {
    use vlie_common::evaluation::{EvalMode, Verify};

    let db = workspace(&[
        (
            "p/C.java",
            "package p;\n\npublic class C { public static int old() { return 1; } }\n",
        ),
        (
            "q/Use.kt",
            "package q\nimport p.C\nimport java.util.List\nimport java.util.ArrayList\nfun use() = C.old()\n",
        ),
    ]);
    let script = Script::text(
        "rename",
        "tx.rename_symbol('p.C#old', 'fresh')\ntx.organize_imports(['q/Use.kt'])",
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let result = run_with(&db, &script, &[], Limits::default())
        .result
        .unwrap();
    let tx = result.transaction.unwrap();
    let kotlin = changed(&db, &tx, "Use.kt");
    assert!(kotlin.contains("C.fresh()"), "{kotlin}");
    assert!(
        kotlin.find("import java.util.ArrayList").unwrap()
            < kotlin.find("import java.util.List").unwrap(),
        "{kotlin}"
    );
    assert!(changed(&db, &tx, "C.java").contains("int fresh()"));
}

#[test]
fn transaction_renames_file_and_formats_staged_text() {
    use vlie_common::evaluation::{EvalMode, Verify};

    let db = workspace(&[
        ("p/C.java", "package p;\npublic class C{public int x;}\n"),
        ("q/Use.kt", "package q\nimport p.C\nfun use() = C()\n"),
    ]);
    let script = Script::text(
        "rename",
        "tx.rename_file('p/C.java', 'D.java')\ntx.format(['p/C.java'])",
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let result = run_with(&db, &script, &[], Limits::default())
        .result
        .unwrap();
    let tx = result.transaction.unwrap();
    assert_eq!(tx.moves.len(), 1);
    assert_eq!(tx.moves[0].1, "D.java");
    let java = changed(&db, &tx, "C.java");
    assert!(java.contains("class D {\n"), "{java}");
    let kotlin = changed(&db, &tx, "Use.kt");
    assert!(
        kotlin.contains("import p.D") && kotlin.contains("D()"),
        "{kotlin}"
    );
}

#[test]
fn transaction_line_and_byte_ranges_use_snapshot_coordinates() {
    use vlie_common::evaluation::{EvalMode, Verify};

    let db = workspace(&[("C.java", "// café\r\nclass C {}\r\n")]);
    let script = Script::text(
        "replace",
        "tx.replace_lines('C.java', 1, 2, '// note\\r\\n')\ntx.insert('C.java', 19, ' int x; ')",
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let result = run_with(&db, &script, &[], Limits::default())
        .result
        .unwrap();
    let tx = result.transaction.unwrap();
    let text = changed(&db, &tx, "C.java");
    assert_eq!(text, "// note\r\nclass C { int x; }\r\n");
    let invalid = Script::text("invalid", "tx.delete('C.java', 7, 8)")
        .with_evaluation(EvalMode::DryRun, Verify::None);
    assert!(
        run_with(&db, &invalid, &[], Limits::default())
            .result
            .is_err()
    );
}

#[test]
fn transaction_refuses_conflicting_resource_operations() {
    use vlie_common::evaluation::{EvalMode, Verify};

    let db = workspace(&[("C.java", "class C {}\n")]);
    for code in [
        "tx.delete_file('C.java')\ntx.insert('C.java', 0, '// note\\n')",
        "tx.delete_file('C.java')\ntx.delete_file('C.java')",
        "tx.create_file('New.java', 'class New {}')\ntx.create_file('New.java', 'class New {}')",
        "tx.create_file('C.java', 'class C {}')",
    ] {
        let script = Script::text("conflicting operations", code)
            .with_evaluation(EvalMode::DryRun, Verify::None);
        assert!(
            run_with(&db, &script, &[], Limits::default())
                .result
                .is_err(),
            "{code}"
        );
    }
}

#[test]
fn transaction_postprocessing_selects_existing_snapshot_files() {
    use vlie_common::evaluation::{EvalMode, Verify};

    let db = workspace(&[("C.java", "class C {}\n")]);
    for method in ["format", "organize_imports"] {
        let code =
            format!("tx.create_file('New.java', 'class New {{}}')\ntx.{method}(['New.java'])");
        let script = Script::text("postprocessing", code.as_str())
            .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
        let error = run_with(&db, &script, &[], Limits::default())
            .result
            .unwrap_err();
        assert!(error.to_string().contains("no source file at"), "{error}");
    }
}

#[test]
fn transaction_rename_file_can_skip_reference_updates() {
    use vlie_common::evaluation::{EvalMode, Verify};

    let db = workspace(&[("p/C.java", "package p; public class C {}")]);
    let script = Script::text(
        "file only",
        "tx.rename_file('p/C.java', 'p/D.java', update_references = False)",
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let result = run_with(&db, &script, &[], Limits::default())
        .result
        .unwrap();
    let tx = result.transaction.unwrap();
    assert!(tx.file_edits.is_empty());
    assert_eq!(tx.moves.len(), 1);
    assert_eq!(tx.moves[0].1, "D.java");
}
