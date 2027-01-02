// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Transform primitives on a shared snapshot.

use vlie_ide_edit::transaction::{RefactoringTransaction, apply};
use vlie_salsa::VlieDatabase;
use vlie_script::{Limits, Script, ScriptError};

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
    let first = run_with(&db, &script, &[], Limits::default())
        .result
        .unwrap();
    assert!(first.next_pass);
    let first_tx = first.transaction.unwrap();
    assert!(changed(&db, &first_tx, "C.java").contains("int middle()"));
    for edit in &first_tx.file_edits {
        let file = db.lookup_file(edit.file).unwrap();
        let text = apply(file.content(&*db), &edit.edits);
        db.set_file_text(file, &text);
    }
    let second = run_with(&db, &script, &[], Limits::default())
        .result
        .unwrap();
    assert!(!second.next_pass);
    assert!(changed(&db, &second.transaction.unwrap(), "C.java").contains("int last()"));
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
    let moved = transaction(
        &db,
        "ctx.edits.move_package(ctx.file('K.kt'), 'when')\nctx.edits",
    )
    .unwrap();
    assert!(changed(&db, &moved, "K.kt").contains("package `when`"));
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
    use vlie_extension_starlark::{Stability, args::ArgSchema};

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
fn script_owner_staged_evaluation_refuses_another_pass() {
    use vlie_runtime::evaluation::{EvalMode, Verify};
    let db = workspace(&[("C.java", "class C { int old() { return 1; } }")]);
    for source in [
        "ctx.edits.next_pass()\nctx.edits",
        "ctx.edits.rename(ctx.find('C#old').items[0], 'newName')\nctx.edits.next_pass()\nctx.edits",
    ] {
        let script =
            Script::text("pass", source).with_evaluation(EvalMode::DryRun, Verify::ParseOk);
        let error = run_with(&db, &script, &[], Limits::default())
            .result
            .unwrap_err();
        assert_eq!(
            error,
            ScriptError::Raised("another transform pass requires the transform runner".to_owned())
        );
    }
    let script = Script::text(
        "pass",
        "ctx.edits.rename(ctx.find('C#old').items[0], 'newName')\nctx.edits",
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let result = run_with(&db, &script, &[], Limits::default())
        .result
        .unwrap();
    assert!(!result.next_pass);
    assert!(changed(&db, &result.transaction.unwrap(), "C.java").contains("newName"));
}

#[test]
fn script_owner_packaged_transform_must_return_its_edit_set() {
    use std::sync::Arc;
    use vlie_extension_starlark::{Stability, args::ArgSchema};
    use vlie_runtime::evaluation::{EvalMode, Verify};
    let db = workspace(&[("C.java", "class C {}")]);
    let script = |source| {
        Script::packaged(
            "transform",
            Arc::from(source),
            ArgSchema::default(),
            Stability::Experimental,
        )
        .with_preconditions(Vec::new())
        .with_evaluation(EvalMode::DryRun, Verify::ParseOk)
    };
    let refused = run_with(
        &db,
        &script("def main(ctx, args): return 1"),
        &[],
        Limits::default(),
    )
    .result
    .unwrap_err();
    assert_eq!(
        refused,
        ScriptError::Raised("the script returned no edit set".to_owned())
    );
    let accepted = run_with(
        &db,
        &script("def main(ctx, args): return ctx.edits"),
        &[],
        Limits::default(),
    )
    .result
    .unwrap();
    assert!(accepted.gate_pending);
    assert!(accepted.transaction.unwrap().is_empty());
}

#[test]
fn script_owner_edit_locations_and_function_changes_require_workspace_source() {
    use vlie_core::Language;
    use vlie_runtime::evaluation::{EvalMode, Verify};
    use vlie_salsa::ClasspathInput;
    use vlie_test_mocks::TestDb;

    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        assert!(std::env::var_os("CI").is_none());
        return;
    };
    let mut db = TestDb::new();
    let classpath = ClasspathInput::new(db.db(), vec![jdk.clone()].into());
    db.db_mut().set_classpath(classpath);
    db.add_file_at(
        "/w/A.java",
        "class A { int f(int x) { return x; } }",
        Language::Java,
    );
    db.seal_workspace();
    let error = transaction(
        &db,
        "ctx.edits.replace(ctx.find('java.util.List#get').items[0].location, 'other')\nctx.edits",
    )
    .unwrap_err();
    assert!(
        matches!(error, ScriptError::Raised(message) if message.contains("location must be in written workspace source"))
    );
    let tx = transaction(
        &db,
        "ctx.edits.replace(ctx.find('A#f').items[0].location, 'g')\nctx.edits",
    )
    .unwrap();
    assert!(changed(&db, &tx, "A.java").contains("int g(int x)"));

    let script = |target| {
        Script::text(
            "change",
            format!("tx.change_signature('{target}', name='g')\n0"),
        )
        .with_evaluation(EvalMode::DryRun, Verify::ParseOk)
    };
    let error = run_with(&db, &script("java.util.List#get"), &[], Limits::default())
        .result
        .unwrap_err();
    assert!(
        matches!(error, ScriptError::Raised(message) if message.contains("target is declared outside the workspace"))
    );
    let accepted = run_with(&db, &script("A#f"), &[], Limits::default())
        .result
        .unwrap();
    assert!(changed(&db, &accepted.transaction.unwrap(), "A.java").contains("int g(int x)"));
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
        "change_signature('C#run', name='go')",
        "add_parameter('run', 0, 'a: Int = 1')",
        "apply_code_action('missing')",
        "format(['C.java'])",
        "organize_imports(['C.java'])",
        "check()",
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
    use vlie_runtime::evaluation::{EvalMode, Verify};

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
    use vlie_runtime::evaluation::{EvalMode, Verify};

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
    use vlie_runtime::evaluation::{EvalMode, Verify};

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
    use vlie_runtime::evaluation::{EvalMode, Verify};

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
    use vlie_runtime::evaluation::{EvalMode, Verify};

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
    use vlie_runtime::evaluation::{EvalMode, Verify};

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
    use vlie_runtime::evaluation::{EvalMode, Verify};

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
    use vlie_runtime::evaluation::{EvalMode, Verify};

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

#[test]
fn reads_after_staging_see_staged_edits_creates_renames_and_deletes() {
    use vlie_runtime::evaluation::{EvalMode, Verify};

    let db = workspace(&[
        (
            "p/C.java",
            "package p;\npublic class C { public static int old() { return 1; } }\n",
        ),
        ("q/Use.kt", "package q\nimport p.C\nfun use() = C.old()\n"),
        ("q/Extra.kt", "package q\nclass Extra\n"),
        ("q/OldName.java", "package q;\npublic class OldName {}\n"),
    ]);
    let script = Script::text(
        "read_after_stage",
        r#"
before_old = ws.find('p.C#old').total
tx.rename_symbol('p.C#old', 'fresh')
after_old = ws.find('p.C#old').total
after_fresh = ws.find('p.C#fresh').total
refs = ws.find('p.C#fresh').items[0].refs().total
tx.create_file('p/Added.java', 'package p;\npublic class Added {}\n')
added_decls = [d.name for d in ws.file('p/Added.java').declarations()]
tx.delete_file('q/Extra.kt')
deleted_file = ws.file('q/Extra.kt')
tx.rename_file('q/OldName.java', 'NewName.java', update_references = False)
old_name_gone = ws.file('q/OldName.java') == None
new_name_exists = ws.file('q/NewName.java') != None
{
    'before_old': before_old,
    'after_old': after_old,
    'after_fresh': after_fresh,
    'refs': refs,
    'added_decls': added_decls,
    'deleted_gone': deleted_file == None,
    'old_name_gone': old_name_gone,
    'new_name_exists': new_name_exists,
}
"#,
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let result = run_with(&db, &script, &[], Limits::default())
        .result
        .unwrap();
    let value: serde_json::Value = serde_json::from_str(&result.text).unwrap();
    assert_eq!(
        value,
        serde_json::json!({
            "before_old": 1,
            "after_old": 0,
            "after_fresh": 1,
            "refs": 1,
            "added_decls": ["Added"],
            "deleted_gone": true,
            "old_name_gone": true,
            "new_name_exists": true,
        }),
        "{value}"
    );
    // Base snapshot remains untouched.
    assert!(
        db.lookup_file(vlie_core::FileId::new(0))
            .unwrap()
            .content(&*db)
            .contains("old()")
    );
}

#[test]
fn tx_check_analyzes_staged_state_without_mutating_base() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use vlie_core::FileId;
    use vlie_runtime::evaluation::{EvalMode, Verify};
    use vlie_script::{Analysis, CodeActionMode, Snapshot};

    struct RealAnalysis;
    impl Analysis for RealAnalysis {
        fn diagnostics(
            &self,
            db: &VlieDatabase,
            files: &[FileId],
            _: CodeActionMode,
        ) -> Option<Vec<serde_json::Value>> {
            let mut out = Vec::new();
            for &id in files {
                let Some(sf) = db.lookup_file(id) else {
                    continue;
                };
                let path = sf
                    .path(db)
                    .strip_prefix("/w/")
                    .unwrap_or(sf.path(db).as_str())
                    .to_owned();
                for diag in vlie_analysis::all_diagnostics(db, sf).iter() {
                    out.push(serde_json::json!({
                        "file": path,
                        "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
                        "severity": "error",
                        "code": diag.code(),
                        "message": diag.message(),
                        "codeActions": [],
                    }));
                }
            }
            Some(out)
        }

        fn staged_snapshot(
            &self,
            base: &VlieDatabase,
            changes: &[vlie_script::StagedChange],
            cancellation: Arc<vlie_salsa::CallCancellation>,
        ) -> Result<vlie_script::StagedSnapshot, vlie_script::OverlayError> {
            crate::support::test_staged_snapshot(base, changes, cancellation)
        }
    }

    let db = workspace(&[
        ("p/Single.java", "package p;\npublic class Single {}\n"),
        ("A.java", "class A { Single s; }\n"),
    ]);
    let script = Script::text(
        "check_staged",
        r#"
before = len(ws.diagnostics(['A.java']).items)
tx.insert('A.java', 0, 'import p.Single;\n')
after_scoped = len(tx.check(['A.java']).items)
after_default = len(tx.check().items)
after_ws = len(ws.file('A.java').diagnostics())
{'before': before, 'scoped': after_scoped, 'default': after_default, 'ws': after_ws}
"#,
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let output = vlie_script::run(
        crate::support::invocation(&script, Limits::default()),
        &AtomicBool::new(false),
        &mut || Snapshot {
            db: db.db().clone(),
            root: crate::support::ROOT.into(),
            analysis: Arc::new(RealAnalysis),
            scripts: vlie_script::packaged_scripts(Vec::new),
        },
    );
    let result = output.result.unwrap();
    let value: serde_json::Value = serde_json::from_str(&result.text).unwrap();
    assert!(value["before"].as_u64().unwrap() >= 1, "{value}");
    assert_eq!(value["scoped"], 0, "{value}");
    assert_eq!(value["default"], 0, "{value}");
    assert_eq!(value["ws"], 0, "{value}");
    assert_eq!(
        db.lookup_file(FileId::new(1))
            .unwrap()
            .content(&*db)
            .as_ref(),
        "class A { Single s; }\n"
    );
}

#[test]
fn ctx_edits_loop_keeps_snapshot_coordinates_in_staging_modes() {
    use vlie_runtime::evaluation::{EvalMode, Verify};

    let db = workspace(&[(
        "A.java",
        "class A {\n    void alpha() {}\n    void beta() {}\n    void gamma() {}\n}\n",
    )]);
    let source = r#"
def run():
    for name in ['alpha', 'beta', 'gamma']:
        d = ctx.find('A#' + name).items[0]
        ctx.edits.insert_before(d.location, '/* ' + name + ' */ ')
run()
ctx.edits
"#;
    for mode in [EvalMode::DryRun, EvalMode::Commit] {
        let script = Script::text("edits_loop", source).with_evaluation(mode, Verify::ParseOk);
        let result = run_with(&db, &script, &[], Limits::default())
            .result
            .unwrap();
        let tx = result.transaction.unwrap();
        let out = changed(&db, &tx, "A.java");
        assert_eq!(
            out,
            "class A {\n    void /* alpha */ alpha() {}\n    void /* beta */ beta() {}\n    void /* gamma */ gamma() {}\n}\n",
            "mode={mode:?}"
        );
    }
}

#[test]
fn mixing_tx_and_ctx_edits_refuses_post_staging_handles() {
    use vlie_runtime::evaluation::{EvalMode, Verify};

    let db = workspace(&[("A.java", "class A { void f() {} }\n")]);
    for code in [
        "tx.insert('A.java', 0, '// staged\\n')\nws.edits.rename(ws.find('A#f').items[0], 'g')",
        "tx.insert('A.java', 0, '// staged\\n')\nws.edits.replace(ws.find('A#f').items[0].location, 'g')",
        "tx.insert('A.java', 0, '// staged\\n')\nws.edits.add_import(ws.file('A.java'), 'java.util.List')",
    ] {
        let script = Script::text("mix", code).with_evaluation(EvalMode::DryRun, Verify::ParseOk);
        let error = run_with(&db, &script, &[], Limits::default())
            .result
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("staged snapshot") || error.contains("base snapshot"),
            "code={code}\nerror={error}"
        );
    }
}

#[test]
fn stale_declaration_and_location_handles_fail_after_tx_staging() {
    use vlie_runtime::evaluation::{EvalMode, Verify};

    let db = workspace(&[(
        "A.java",
        "class A {\n    void alpha() {}\n    void beta() {}\n}\n",
    )]);
    for (label, code) in [
        (
            "decl.name",
            "d = ws.find('A#beta').items[0]\ntx.insert('A.java', 10, '    void added() {}\\n')\nd.name",
        ),
        (
            "decl.target",
            "d = ws.find('A#beta').items[0]\ntx.insert('A.java', 10, '    void added() {}\\n')\nd.target",
        ),
        (
            "decl.location",
            "d = ws.find('A#beta').items[0]\ntx.insert('A.java', 10, '    void added() {}\\n')\nd.location",
        ),
        (
            "decl.refs",
            "d = ws.find('A#beta').items[0]\ntx.insert('A.java', 10, '    void added() {}\\n')\nd.refs()",
        ),
        (
            "rename_preview",
            "d = ws.find('A#beta').items[0]\ntx.insert('A.java', 10, '    void added() {}\\n')\nrename_preview(d, 'gamma')",
        ),
        (
            "rename_file",
            "d = ws.find('A#beta').items[0]\ntx.rename_file('A.java', 'B.java', update_references = False)\nd.name",
        ),
        (
            "location",
            "loc = ws.find('A#beta').items[0].location\ntx.insert('A.java', 10, '    void added() {}\\n')\nws.file('A.java').node_at(loc)",
        ),
        (
            "node",
            "n = ws.file('A.java').node_at((2, 10))\ntx.insert('A.java', 10, '    void added() {}\\n')\nn.text",
        ),
    ] {
        let script = Script::text(label, code).with_evaluation(EvalMode::DryRun, Verify::ParseOk);
        let error = run_with(&db, &script, &[], Limits::default())
            .result
            .unwrap_err()
            .to_string();
        assert!(error.contains("stale"), "label={label}\nerror={error}");
    }
}

#[test]
fn crlf_line_endings_survive_edits_imports_and_formatting() {
    use vlie_runtime::evaluation::{EvalMode, Verify};

    let original = "package p;\r\n\r\nimport java.util.Set;\r\nimport java.util.List;\r\n\r\nclass A {\r\n    void f() {}\r\n}\r\n";
    let db = workspace(&[("p/A.java", original)]);
    let script = Script::text(
        "crlf",
        r#"
f = ws.file('p/A.java')
m = ws.find('p.A#f').items[0]
ws.edits.insert_before(m.location, '// one\n\n// two\n')
ws.edits.add_import(f, 'java.util.Map')
ws.edits
"#,
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let tx = run_with(&db, &script, &[], Limits::default())
        .result
        .unwrap()
        .transaction
        .unwrap();
    let out = changed(&db, &tx, "A.java");
    assert!(out.contains("import java.util.Map;\r\n"), "{out:?}");
    assert!(
        out.contains("// one\r\n\r\n    // two\r\n"),
        "blank line should stay empty without trailing indent spaces: {out:?}"
    );
    assert!(
        !out.replace("\r\n", "").contains('\n'),
        "stray LF found in CRLF output: {out:?}"
    );

    let script = Script::text(
        "crlf_post",
        "tx.organize_imports(['p/A.java'])\ntx.format(['p/A.java'])\n1",
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let tx = run_with(&db, &script, &[], Limits::default())
        .result
        .unwrap()
        .transaction
        .unwrap();
    let out = changed(&db, &tx, "A.java");
    assert!(out.contains("\r\n"), "{out:?}");
    assert!(
        !out.replace("\r\n", "").contains('\n'),
        "stray LF after organize_imports/format: {out:?}"
    );

    // `ctx.edits.replace` independently preserves CRLF for multiline LF text.
    let replace_script = Script::text(
        "crlf_ctx_replace",
        r#"
m = ws.find('p.A#f').items[0]
ws.edits.replace(m.location, '/* renamed */\n    g')
ws.edits
"#,
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let tx = run_with(&db, &replace_script, &[], Limits::default())
        .result
        .unwrap()
        .transaction
        .unwrap();
    let out = changed(&db, &tx, "A.java");
    assert!(out.contains("void /* renamed */\r\n    g() {}"), "{out:?}");
    assert!(
        !out.replace("\r\n", "").contains('\n'),
        "stray LF after ctx.edits.replace: {out:?}"
    );

    // `tx.insert` preserves CRLF for multiline LF text.
    let tx_insert_script = Script::text(
        "crlf_tx_insert",
        "tx.insert('p/A.java', 0, '// top1\\n// top2\\n')\n1",
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let tx = run_with(&db, &tx_insert_script, &[], Limits::default())
        .result
        .unwrap()
        .transaction
        .unwrap();
    let out = changed(&db, &tx, "A.java");
    assert!(out.starts_with("// top1\r\n// top2\r\n"), "{out:?}");
    assert!(
        !out.replace("\r\n", "").contains('\n'),
        "stray LF after tx.insert: {out:?}"
    );

    // `tx.replace` and `tx.replace_lines` preserve CRLF in a CRLF file.
    let tx_replace_script = Script::text(
        "crlf_tx_replace",
        r#"
tx.replace_lines('p/A.java', 1, 2, 'package p;\n// added\n')
tx.replace('p/A.java', 12, 12, '// mid\n')
1
"#,
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let tx = run_with(&db, &tx_replace_script, &[], Limits::default())
        .result
        .unwrap()
        .transaction
        .unwrap();
    let out = changed(&db, &tx, "A.java");
    assert!(out.contains("package p;\r\n// added\r\n"), "{out:?}");
    assert!(out.contains("// mid\r\n"), "{out:?}");
    assert!(
        !out.replace("\r\n", "").contains('\n'),
        "stray LF after tx.replace/tx.replace_lines: {out:?}"
    );
}

#[test]
fn multi_view_rename_preview_deduplicates_edits_per_physical_file() {
    use std::collections::BTreeMap;
    use vlie_core::Language;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations};
    use vlie_test_mocks::TestDb;

    let mut db = TestDb::new();
    let text = "package p\nfun old(): Int = 1\nfun use(): Int = old()\n";
    let (_, common_id) = db.add_file_at("/w/p/A.kt", text, Language::Kotlin);
    let (_, jvm_id) = db.add_file_at("/w/p/A.kt", text, Language::Kotlin);
    db.seal_workspace();
    let common_comp = CompilationId {
        module: "app".into(),
        name: "common".into(),
    };
    let jvm_comp = CompilationId {
        module: "app".into(),
        name: "jvm".into(),
    };
    let table = FileCompilations::new(
        db.db(),
        BTreeMap::from([(common_id, common_comp.clone()), (jvm_id, jvm_comp.clone())]),
        BTreeMap::from([
            (common_comp.clone(), Compilation::default()),
            (
                jvm_comp,
                Compilation {
                    kmp_depends_on: vec![common_comp],
                    ..Compilation::default()
                },
            ),
        ]),
    );
    db.db_mut().set_file_compilations(table);
    db.db_mut()
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);

    let script = Script::text(
        "multi_view_preview",
        "rename_preview(ws.find('p.old').items[0], 'fresh')",
    );
    let result = run_with(&db, &script, &[], Limits::default())
        .result
        .unwrap();
    let value: serde_json::Value = serde_json::from_str(&result.text).unwrap();
    assert_eq!(value["total_edits"], 2, "{value}");
    assert_eq!(value["edits"].as_array().unwrap().len(), 2, "{value}");
}

#[test]
fn handles_read_after_tx_staging_go_stale_after_ctx_edits() {
    use vlie_runtime::evaluation::{EvalMode, Verify};

    let db = workspace(&[(
        "A.java",
        "class A {\n    void alpha() {}\n    void beta() {}\n}\n",
    )]);
    for (label, code) in [
        (
            "node",
            r#"
base_loc = ws.find('A#alpha').items[0].location
tx.insert('A.java', 0, '// header\n')
n = ws.file('A.java').node_at((3, 10))
ws.edits.insert_before(base_loc, '/* note */ ')
n.text
"#,
        ),
        (
            "decl",
            r#"
base_loc = ws.find('A#alpha').items[0].location
tx.insert('A.java', 0, '// header\n')
d = ws.find('A#beta').items[0]
ws.edits.insert_before(base_loc, '/* note */ ')
d.name
"#,
        ),
        (
            "location",
            r#"
base_loc = ws.find('A#alpha').items[0].location
tx.insert('A.java', 0, '// header\n')
staged_loc = ws.find('A#beta').items[0].location
ws.edits.insert_before(base_loc, '/* note */ ')
ws.file('A.java').node_at(staged_loc)
"#,
        ),
    ] {
        let script = Script::text(label, code).with_evaluation(EvalMode::DryRun, Verify::ParseOk);
        let error = run_with(&db, &script, &[], Limits::default())
            .result
            .unwrap_err()
            .to_string();
        assert!(error.contains("stale"), "label={label}\nerror={error}");
    }
}

#[test]
fn tx_rename_file_validates_bare_filename_through_transaction_path() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use vlie_core::FileId;
    use vlie_runtime::evaluation::{EvalMode, Verify};
    use vlie_script::{Analysis, CodeActionMode, Snapshot, TransactionHostError};

    struct MappedAnalysis;
    impl Analysis for MappedAnalysis {
        fn transaction_path(&self, root: &str, path: &str) -> Result<String, TransactionHostError> {
            // Simulate a path-mapped session (`SessionPaths::model_target`):
            // reject daemon-absolute paths and translate workspace-relative paths.
            if path.starts_with('/') {
                return Err(TransactionHostError::Host(
                    format!("unmapped client path: {path}").into(),
                ));
            }
            if path.ends_with("Evil.java") {
                return Err(TransactionHostError::OutsideWorkspace);
            }
            Ok(format!("{root}/{path}"))
        }
        fn diagnostics(
            &self,
            _: &VlieDatabase,
            _: &[FileId],
            _: CodeActionMode,
        ) -> Option<Vec<serde_json::Value>> {
            Some(Vec::new())
        }
    }

    let db = workspace(&[("p/A.java", "package p;\nclass A {}\n")]);
    // A bare filename rename succeeds in a path-mapped session.
    let ok_script = Script::text("ok_rename", "tx.rename_file('p/A.java', 'New.java')\n1")
        .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let ok_out = vlie_script::run(
        crate::support::invocation(&ok_script, Limits::default()),
        &AtomicBool::new(false),
        &mut || Snapshot {
            db: db.db().clone(),
            root: crate::support::ROOT.into(),
            analysis: Arc::new(MappedAnalysis),
            scripts: vlie_script::packaged_scripts(Vec::new),
        },
    );
    let ok_tx = ok_out.result.unwrap().transaction.unwrap();
    assert_eq!(ok_tx.moves.len(), 1);
    assert_eq!(ok_tx.moves[0].1, "New.java");

    for bad in [
        "tx.rename_file('p/A.java', 'Evil.java')",
        "tx.rename_file('p/A.java', '../Escape.java')",
        "tx.rename_file('p/A.java', 'sub\\\\Bad.java')",
    ] {
        let script =
            Script::text("bad_rename", bad).with_evaluation(EvalMode::DryRun, Verify::ParseOk);
        let output = vlie_script::run(
            crate::support::invocation(&script, Limits::default()),
            &AtomicBool::new(false),
            &mut || Snapshot {
                db: db.db().clone(),
                root: crate::support::ROOT.into(),
                analysis: Arc::new(MappedAnalysis),
                scripts: vlie_script::packaged_scripts(Vec::new),
            },
        );
        assert!(output.result.is_err(), "expected refusal for `{bad}`");
    }
}

#[test]
fn mixed_tx_and_ctx_edits_invalidates_staged_cache() {
    use vlie_runtime::evaluation::{EvalMode, Verify};

    let db = workspace(&[("A.java", "class A { int x = 1; }\n")]);
    let script = Script::text(
        "mixed_cache",
        r#"
loc = ws.find('A#x').items[0].location
tx.insert('A.java', 0, '// header\n')
first = [d.name for d in ws.find('A#x').items]
ws.edits.replace(loc, 'y')
after_x = [d.name for d in ws.find('A#x').items]
after_y = [d.name for d in ws.find('A#y').items]
{'first': first, 'after_x': after_x, 'after_y': after_y}
"#,
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let result = run_with(&db, &script, &[], Limits::default())
        .result
        .unwrap();
    let value: serde_json::Value = serde_json::from_str(&result.text).unwrap();
    assert_eq!(value["first"], serde_json::json!(["x"]), "{value}");
    assert_eq!(value["after_x"], serde_json::json!([]), "{value}");
    assert_eq!(value["after_y"], serde_json::json!(["y"]), "{value}");
}

/// A Java API with an override and callers in both languages.
const JOB: &str = "package p;\n\npublic class Job {\n    public int run(int size, String name) { return size; }\n\n    public static int start(Job job) { return job.run(1, \"java\"); }\n}\n";
const FAST: &str = "package q\n\nimport p.Job\n\nclass Fast : Job() {\n    override fun run(size: Int, name: String): Int = size + 1\n}\n\nfun named(fast: Fast): Int = fast.run(name = \"kotlin\", size = 2)\n";

fn staged(db: &VlieDatabase, source: &str) -> Result<RefactoringTransaction, String> {
    use vlie_runtime::evaluation::{EvalMode, Verify};

    let script =
        Script::text("signature", source).with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let result = run_with(db, &script, &[], Limits::default()).result;
    let result = result.map_err(|error| error.to_string())?;
    Ok(*result.transaction.expect("staged edits"))
}

#[test]
fn transaction_changes_a_java_signature_with_its_kotlin_override_and_calls() {
    let db = workspace(&[("p/Job.java", JOB), ("q/Fast.kt", FAST)]);
    let tx = staged(
        &db,
        "tx.change_signature('p.Job#run', name='execute', \
         parameters=['#1 :label', '#0', 'boolean urgent = false'])",
    )
    .unwrap();
    let job = changed(&db, &tx, "Job.java");
    assert!(
        job.contains("int execute(String label, int size, boolean urgent)"),
        "{job}"
    );
    assert!(job.contains("job.execute(\"java\", 1, false)"), "{job}");
    let fast = changed(&db, &tx, "Fast.kt");
    assert!(
        fast.contains("override fun execute(label: String, size: Int, urgent: Boolean): Int"),
        "{fast}"
    );
    let call = fast.lines().last().unwrap();
    assert!(call.contains("fast.execute("), "{fast}");
    for argument in ["label = \"kotlin\"", "size = 2", "false"] {
        assert!(call.contains(argument), "{fast}");
    }
}

#[test]
fn an_option_left_out_keeps_what_the_declaration_has() {
    let db = workspace(&[("p/Job.java", JOB), ("q/Fast.kt", FAST)]);
    let tx = staged(&db, "tx.change_signature('p.Job#run', name='go')").unwrap();
    let job = changed(&db, &tx, "Job.java");
    assert!(
        job.contains("public int go(int size, String name) {"),
        "{job}"
    );
    assert!(job.contains("job.go(1, \"java\")"), "{job}");
}

#[test]
fn transaction_adds_a_default_parameter_and_updates_java_callers() {
    let db = workspace(&[
        (
            "q/Greeter.kt",
            "package q\n\nclass Greeter {\n    fun greet(name: String): String = name\n}\n\nfun kotlin(greeter: Greeter) = greeter.greet(\"k\")\n",
        ),
        (
            "p/Use.java",
            "package p;\n\nclass Use { String java(q.Greeter greeter) { return greeter.greet(\"j\"); } }\n",
        ),
    ]);
    let tx = staged(
        &db,
        "tx.add_parameter('q.Greeter#greet', 1, 'times: Int = 1')",
    )
    .unwrap();
    let greeter = changed(&db, &tx, "Greeter.kt");
    assert!(
        greeter.contains("fun greet(name: String, times: Int = 1)"),
        "{greeter}"
    );
    assert!(greeter.contains("greeter.greet(\"k\")"), "{greeter}");
    let java = changed(&db, &tx, "Use.java");
    assert!(java.contains("greeter.greet(\"j\", 1)"), "{java}");
}

#[test]
fn a_signature_change_that_cannot_be_made_refuses_the_script() {
    let db = workspace(&[
        ("p/Job.java", JOB),
        (
            "q/Fast.kt",
            "package q\n\nimport p.Job\n\nval reference: (Job, Int, String) -> Int = Job::run\nfun once(a: Int) = a\nfun twice(a: Int) = a\nfun twice(a: String) = a\n",
        ),
    ]);
    for (call, reason) in [
        (
            "change_signature('p.Job#run', parameters=['#0'])",
            "reference",
        ),
        (
            "change_signature('p.Job#missing', name='a')",
            "exactly one declaration",
        ),
        (
            "change_signature('q.reference', name='a')",
            "target must be a Java method or constructor",
        ),
        (
            "change_signature('q.once', name='a')",
            "target must be a Java method or constructor",
        ),
        (
            "add_parameter('p.Job', 0, 'b: Int = 1')",
            "target must be a function",
        ),
        (
            "add_parameter('p.Job#run', 0, 'b: Int = 1')",
            "only a Kotlin function",
        ),
        (
            "change_signature('p.Job#run', parameters=['#7'])",
            "parameter index #7 out of range",
        ),
        (
            "change_signature('p.Job#run', access='secret')",
            "unknown access modifier `secret`",
        ),
        ("change_signature('p.Job#run', side_effects='perhaps')", ""),
        (
            "add_parameter('q.twice', 0, 'b: Int = 1')",
            "exactly one declaration",
        ),
        (
            "add_parameter('q.once', 2, 'b: Int = 1')",
            "too few parameters",
        ),
        ("add_parameter('q.reference', -1, 'b: Int = 1')", "negative"),
    ] {
        let error = staged(&db, &format!("tx.{call}")).expect_err(call);
        assert!(error.contains(reason), "{call}: {error}");
    }
}

#[test]
fn staged_create_and_rename_work_under_canonical_workspace_root_for_java_and_kotlin() {
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use vlie_core::FileId;
    use vlie_runtime::evaluation::{EvalMode, Verify};
    use vlie_salsa::VlieDatabase;
    use vlie_script::{
        Analysis, Arguments, Attached, CodeActionMode, Invocation, Limits, OverlayError, Script,
        Snapshot, StagedChange, StagedSnapshot, TransactionHostError,
    };
    use vlie_test_mocks::TestDb;

    struct CanonicalRootAnalysis {
        root: std::path::PathBuf,
    }

    impl Analysis for CanonicalRootAnalysis {
        fn transaction_path(&self, _: &str, path: &str) -> Result<String, TransactionHostError> {
            let joined = vlie_core::join_path(&self.root, Path::new(path));
            Ok(vlie_core::logical_path(&joined).to_string())
        }

        fn diagnostics(
            &self,
            _: &VlieDatabase,
            _: &[FileId],
            _: CodeActionMode,
        ) -> Option<Vec<serde_json::Value>> {
            Some(Vec::new())
        }

        fn staged_snapshot(
            &self,
            base: &VlieDatabase,
            changes: &[StagedChange],
            cancellation: Arc<vlie_salsa::CallCancellation>,
        ) -> Result<StagedSnapshot, OverlayError> {
            // Every staged OS path must parse cleanly (extension + file_name),
            // including under Windows verbatim roots.
            for change in changes {
                match change {
                    StagedChange::Create { path, .. } => {
                        assert!(path.extension().is_some(), "missing ext on {path:?}");
                    }
                    StagedChange::Edit { path, new_path, .. } => {
                        assert!(path.extension().is_some(), "missing ext on {path:?}");
                        assert!(
                            new_path.extension().is_some(),
                            "missing ext on {new_path:?}"
                        );
                    }
                    StagedChange::Delete(path) => {
                        assert!(path.extension().is_some(), "missing ext on {path:?}");
                    }
                }
            }
            super::support::test_staged_snapshot(base, changes, cancellation)
        }
    }

    let canonical_root = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join("vlie-canonical-staged-ops");
    let logical_root = vlie_core::logical_path(&canonical_root).to_string();
    let mut db = TestDb::new();
    let java_old = vlie_core::logical_path(&vlie_core::join_path(
        &canonical_root,
        Path::new("p/OldJ.java"),
    ));
    let kt_old = vlie_core::logical_path(&vlie_core::join_path(
        &canonical_root,
        Path::new("p/OldK.kt"),
    ));
    db.add_file_at(
        java_old.as_str(),
        "package p;\npublic class OldJ {}\n",
        vlie_core::Language::Java,
    );
    db.add_file_at(
        kt_old.as_str(),
        "package p\nclass OldK\n",
        vlie_core::Language::Kotlin,
    );
    db.seal_workspace();
    db.db_mut()
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);

    let script = Script::text(
        "canonical_staged_ops",
        r#"
tx.create_file('p/AddedJ.java', 'package p;\npublic class AddedJ {}\n')
tx.create_file('p/AddedK.kt', 'package p\nclass AddedK\n')
tx.rename_file('p/OldJ.java', 'NewJ.java')
tx.rename_file('p/OldK.kt', 'p/NewK.kt')
{
    'added_j': [d.name for d in ws.file('p/AddedJ.java').declarations()],
    'added_k': [d.name for d in ws.file('p/AddedK.kt').declarations()],
    'new_j': [d.name for d in ws.file('p/NewJ.java').declarations()],
    'new_k': [d.name for d in ws.file('p/NewK.kt').declarations()],
}
"#,
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);

    let analysis: Arc<dyn Analysis> = Arc::new(CanonicalRootAnalysis {
        root: canonical_root,
    });
    let output = vlie_script::run(
        Invocation {
            script: &script,
            arguments: Arguments::Text(&[]),
            limits: Limits::default(),
            attached: Attached::Nothing,
        },
        &AtomicBool::new(false),
        &mut || Snapshot {
            db: db.db().clone(),
            root: logical_root.clone().into(),
            analysis: Arc::clone(&analysis),
            scripts: vlie_script::packaged_scripts(Vec::new),
        },
    );
    let value: serde_json::Value = serde_json::from_str(&output.result.unwrap().text).unwrap();
    assert_eq!(
        value,
        serde_json::json!({
            "added_j": ["AddedJ"],
            "added_k": ["AddedK"],
            "new_j": ["NewJ"],
            "new_k": ["NewK"],
        }),
        "{value}"
    );
}

#[test]
fn script_owner_transaction_ranges_refuse_invalid_bytes_and_line_numbers() {
    let source = "// 😀\nclass A {}\n";
    let db = workspace(&[("A.java", source)]);
    // The emoji starts at byte 3 and occupies four UTF-8 bytes.
    let tx = staged(&db, "tx.replace('A.java', 3, 7, 'x')").unwrap();
    assert_eq!(changed(&db, &tx, "A.java"), "// x\nclass A {}\n");
    for (call, reason) in [
        (
            "tx.replace('A.java', 4, 7, 'x')",
            "invalid UTF-8 byte range",
        ),
        (
            "tx.replace('A.java', 7, 3, 'x')",
            "invalid UTF-8 byte range",
        ),
        ("tx.insert('A.java', 999, 'x')", "invalid UTF-8 byte range"),
        ("tx.insert('A.java', -1, 'x')", "negative offset or line"),
        (
            "tx.replace_lines('A.java', 0, 1, 'x')",
            "lines are numbered from one",
        ),
        (
            "tx.replace_lines('A.java', 1, 999, 'x')",
            "line is outside the file",
        ),
        ("tx.insert('Missing.java', 0, 'x')", "no source file"),
    ] {
        let error = staged(&db, call).unwrap_err();
        assert!(error.contains(reason), "{call}: {error}");
    }
    let tx = staged(&db, "tx.replace_lines('A.java', 1, 2, '// note\\n')").unwrap();
    assert_eq!(changed(&db, &tx, "A.java"), "// note\nclass A {}\n");
}

#[test]
fn script_owner_code_action_ids_delegate_to_the_host_and_preserve_refusals() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use vlie_core::FileId;
    use vlie_runtime::evaluation::{EvalMode, Verify};
    use vlie_script::{Analysis, CodeActionMode, Snapshot, TransactionHostError};

    struct FixHost;
    impl Analysis for FixHost {
        fn diagnostics(
            &self,
            db: &VlieDatabase,
            files: &[FileId],
            fixes: CodeActionMode,
        ) -> Option<Vec<serde_json::Value>> {
            vlie_test_mocks::MemoryScriptAnalysis::default().diagnostics(db, files, fixes)
        }
        fn transaction_code_action(
            &self,
            db: &VlieDatabase,
            id: &str,
        ) -> Result<RefactoringTransaction, TransactionHostError> {
            match id {
                "add-note" => {
                    let mut tx = RefactoringTransaction::new("Insert note");
                    tx.insert(db, FileId::new(0), 0u32.into(), "// note\n")
                        .unwrap();
                    Ok(tx)
                }
                "ambiguous" => Err(TransactionHostError::AmbiguousFix(id.to_owned())),
                _ => Err(TransactionHostError::FixNotFound(id.to_owned())),
            }
        }
    }
    let db = workspace(&[("A.java", "class A {}")]);
    let evaluate = |id| {
        let script = Script::text("inline", format!("tx.apply_code_action('{id}')"))
            .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
        vlie_script::run(
            crate::support::invocation(&script, Limits::default()),
            &AtomicBool::new(false),
            &mut || Snapshot {
                analysis: Arc::new(FixHost),
                ..crate::support::snapshot(&db)
            },
        )
        .result
    };
    let result = evaluate("add-note").unwrap();
    assert_eq!(
        changed(&db, &result.transaction.unwrap(), "A.java"),
        "// note\nclass A {}"
    );
    for (id, message) in [
        ("missing", "no offered fix has identifier missing"),
        ("ambiguous", "matches multiple edits"),
    ] {
        let error = evaluate(id).unwrap_err();
        assert!(error.to_string().contains(message));
    }
}
