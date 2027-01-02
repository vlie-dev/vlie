// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_ide_edit::replace_text::ReplaceText`.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, TextReplacement, TypeName};
use vlie_ide_edit::code_action_api::{
    CodeActionContext, CodeActionData, CodeActionKind, CodeActionProvider,
};
use vlie_ide_edit::formatting::FormatOptions;
use vlie_ide_edit::imports::import_transaction;
use vlie_ide_edit::replace_text::ReplaceText;
use vlie_ide_edit::transaction::{RefactoringTransaction, apply};
use vlie_salsa::TestDb;

fn span_of(source: &str, needle: &str) -> TextRange {
    let start = source
        .find(needle)
        .unwrap_or_else(|| panic!("missing {needle:?} in:\n{source}"));
    TextRange::at(TextSize::from(start as u32), TextSize::of(needle))
}

fn diag_with_replacement(
    kind: DiagnosticKind,
    range: TextRange,
    text: &str,
    title: &str,
    names: Vec<TypeName>,
) -> Diagnostic {
    Diagnostic::new(kind, range).with_replacement(TextReplacement {
        range,
        text: SmolStr::new(text),
        title: SmolStr::new(title),
        names: names.into_boxed_slice(),
    })
}

fn type_name(at: u32, fqn: &str, import: bool) -> TypeName {
    TypeName {
        at,
        fqn: SmolStr::new(fqn),
        import,
    }
}

#[test]
fn replace_text_provider_metadata_covers_all_six_diagnostic_kinds() {
    let replace_data = CodeActionData::ReplaceText {
        start: 0,
        end: 4,
        text: SmolStr::new_static("Long.parseLong(s)"),
        import: None,
    };
    let other_data = CodeActionData::AddImport {
        fqn: SmolStr::new_static("java.util.Objects"),
    };

    assert_eq!(ReplaceText.kind(), CodeActionKind::QuickFix);
    assert_eq!(ReplaceText.languages(), &[Language::Java]);
    assert_eq!(ReplaceText.id(&replace_data), "replace-text");
    assert!(ReplaceText.handles_diagnostic_code_action(&replace_data));
    assert!(!ReplaceText.handles_diagnostic_code_action(&other_data));
    assert_eq!(
        ReplaceText.codes(),
        &[
            DiagnosticKind::TemporaryObjectOnStringParse,
            DiagnosticKind::TemporaryObjectOnToString,
            DiagnosticKind::ManualPrimitiveHashCode,
            DiagnosticKind::HashOfHashCode,
            DiagnosticKind::DoubleDateComparison,
            DiagnosticKind::ManualHashCombination,
        ]
    );
}

#[test]
fn offer_returns_empty_when_diagnostic_has_no_replacement() {
    let mut db = TestDb::new();
    let source = "class A { long x = Long.valueOf(\"1\"); }\n";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let diag = Diagnostic::new(
        DiagnosticKind::TemporaryObjectOnStringParse,
        span_of(source, "Long.valueOf(\"1\")"),
    );
    let mut ctx = CodeActionContext::new(db.db(), file);
    assert!(ReplaceText.offer(&mut ctx, &diag).is_empty());
}

#[test]
fn offer_keeps_simple_name_when_free_and_records_import_flag() {
    let mut db = TestDb::new();
    db.add_file_at(
        "java/util/Objects.java",
        "package java.util;\npublic final class Objects { public static int hash(Object... v) { return 0; } }\n",
        Language::Java,
    );
    let source = "package app;\nclass A {\n    int h(int a, int b) { return 31 * a + b; }\n}\n";
    let (file, _) = db.add_file_at("app/A.java", source, Language::Java);
    db.seal_workspace();

    let target = span_of(source, "31 * a + b");

    // import: true -> sets import = Some("java.util.Objects").
    let diag_import = diag_with_replacement(
        DiagnosticKind::ManualHashCombination,
        target,
        "Objects.hash(a, b)",
        "Use Objects.hash",
        vec![type_name(0, "java.util.Objects", true)],
    );
    let mut ctx = CodeActionContext::new(db.db(), file);
    let offered = ReplaceText.offer(&mut ctx, &diag_import);
    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].0, "Use Objects.hash");
    assert_eq!(
        offered[0].1,
        CodeActionData::ReplaceText {
            start: target.start().into(),
            end: target.end().into(),
            text: SmolStr::new_static("Objects.hash(a, b)"),
            import: Some(SmolStr::new_static("java.util.Objects")),
        }
    );

    // import: false (java.lang type) -> keeps simple name, import = None.
    let diag_no_import = diag_with_replacement(
        DiagnosticKind::TemporaryObjectOnStringParse,
        target,
        "Long.parseLong(s)",
        "Use Long.parseLong",
        vec![type_name(0, "java.lang.Long", false)],
    );
    let offered_lang = ReplaceText.offer(&mut ctx, &diag_no_import);
    assert_eq!(offered_lang.len(), 1);
    assert_eq!(
        offered_lang[0].1,
        CodeActionData::ReplaceText {
            start: target.start().into(),
            end: target.end().into(),
            text: SmolStr::new_static("Long.parseLong(s)"),
            import: None,
        }
    );
}

#[test]
fn offer_qualifies_fqn_when_simple_name_is_shadowed_by_declared_type_import_or_local() {
    let mut db = TestDb::new();
    db.add_file_at(
        "other/Objects.java",
        "package other;\npublic class Objects {}\n",
        Language::Java,
    );

    // 1. Shadowed by a declared type in the same file.
    let declared_src = "package app;\nclass Objects {}\nclass A { int h(int a) { return a; } }\n";
    let (declared_file, _) = db.add_file_at("app/A.java", declared_src, Language::Java);

    // 2. Shadowed by a conflicting import.
    let import_src =
        "package app;\nimport other.Objects;\nclass B { int h(int a) { return a; } }\n";
    let (import_file, _) = db.add_file_at("app/B.java", import_src, Language::Java);

    // 3. Shadowed by a local variable at the use site.
    let local_src = "package app;\nclass C { int h(int a) { int Objects = 0; return a; } }\n";
    let (local_file, _) = db.add_file_at("app/C.java", local_src, Language::Java);
    db.seal_workspace();

    for (label, file, src) in [
        ("declared", declared_file, declared_src),
        ("import", import_file, import_src),
        ("local", local_file, local_src),
    ] {
        let target = span_of(src, "return a;");
        let expr_range = TextRange::new(
            target.start() + TextSize::from(7),
            target.start() + TextSize::from(8),
        );
        let diag = diag_with_replacement(
            DiagnosticKind::ManualHashCombination,
            expr_range,
            "Objects.hash(a)",
            "Use Objects.hash",
            vec![type_name(0, "java.util.Objects", true)],
        );
        let mut ctx = CodeActionContext::new(db.db(), file);
        let offered = ReplaceText.offer(&mut ctx, &diag);
        assert_eq!(offered.len(), 1, "{label}");
        assert_eq!(
            offered[0].1,
            CodeActionData::ReplaceText {
                start: expr_range.start().into(),
                end: expr_range.end().into(),
                text: SmolStr::new_static("java.util.Objects.hash(a)"),
                import: None,
            },
            "{label}"
        );
    }
}

#[test]
fn offer_returns_empty_when_package_prefix_is_shadowed_and_qualification_is_needed() {
    let mut db = TestDb::new();
    let source = "\
package app;
class A {
    int h(int a) {
        int Objects = 0;
        int java = 1;
        return a;
    }
}
";
    let (file, _) = db.add_file_at("app/A.java", source, Language::Java);
    db.seal_workspace();

    let target = span_of(source, "return a;");
    let expr_range = TextRange::new(
        target.start() + TextSize::from(7),
        target.start() + TextSize::from(8),
    );
    let diag = diag_with_replacement(
        DiagnosticKind::ManualHashCombination,
        expr_range,
        "Objects.hash(a)",
        "Use Objects.hash",
        vec![type_name(0, "java.util.Objects", true)],
    );
    let mut ctx = CodeActionContext::new(db.db(), file);
    assert!(
        ReplaceText.offer(&mut ctx, &diag).is_empty(),
        "must return empty when `java` package prefix is shadowed by local variable"
    );
}

#[test]
fn offer_expands_multiple_type_names_in_reverse_offset_order() {
    let mut db = TestDb::new();
    // Both Objects and Long are shadowed by declared types in the file.
    let source = "\
package app;
class Objects {}
class Long {}
class A {
    int h(long x) { return 0; }
}
";
    let (file, _) = db.add_file_at("app/A.java", source, Language::Java);
    db.seal_workspace();

    let zero = span_of(source, "return 0;");
    let expr_range = TextRange::new(
        zero.start() + TextSize::from(7),
        zero.start() + TextSize::from(8),
    );
    // Intentionally pass names in forward order (0 then 13) to verify reverse sorting.
    let replacement_text = "Objects.hash(Long.hashCode(x))";
    let diag = diag_with_replacement(
        DiagnosticKind::HashOfHashCode,
        expr_range,
        replacement_text,
        "Simplify hash",
        vec![
            type_name(0, "java.util.Objects", true),
            type_name(13, "java.lang.Long", false),
        ],
    );
    let mut ctx = CodeActionContext::new(db.db(), file);
    let offered = ReplaceText.offer(&mut ctx, &diag);
    assert_eq!(offered.len(), 1);
    assert_eq!(
        offered[0].1,
        CodeActionData::ReplaceText {
            start: expr_range.start().into(),
            end: expr_range.end().into(),
            text: SmolStr::new_static("java.util.Objects.hash(java.lang.Long.hashCode(x))"),
            import: None,
        }
    );
}

#[test]
fn offer_inserts_separating_spaces_only_at_identifier_boundaries_and_handles_bof_eof() {
    let mut db = TestDb::new();
    // Adjacent to `return` on the left (e.g. `return(x)` replacing `(x)` with `Long.parseLong(s)`).
    let src_before = "class A { long f(String s) { return(s); } }\n";
    let (file_before, _) = db.add_java(src_before);

    // Adjacent to identifier chars `_` and `$` on both sides.
    let src_both = "class A { void f() { int a = _$x$_; } }\n";
    let (file_both, _) = db.add_java(src_both);

    // Adjacent to punctuation (spaces not needed) and at BOF/EOF.
    let src_bounds = "x";
    let (file_bounds, _) = db.add_java(src_bounds);
    db.seal_workspace();

    // 1. Before is 'n' (from `return`), replacement starts with 'L' -> inserts leading space.
    let paren_s = span_of(src_before, "(s)");
    let d1 = diag_with_replacement(
        DiagnosticKind::TemporaryObjectOnStringParse,
        paren_s,
        "Long.parseLong(s)",
        "Parse",
        vec![type_name(0, "java.lang.Long", false)],
    );
    let mut ctx1 = CodeActionContext::new(db.db(), file_before);
    let out1 = ReplaceText.offer(&mut ctx1, &d1);
    assert_eq!(
        out1[0].1,
        CodeActionData::ReplaceText {
            start: paren_s.start().into(),
            end: paren_s.end().into(),
            text: SmolStr::new_static(" Long.parseLong(s)"),
            import: None,
        }
    );

    // 2. Before is '$' and after is '$', replacement starts and ends with identifier chars -> both spaces.
    let mid_x = span_of(src_both, "x");
    let d2 = diag_with_replacement(
        DiagnosticKind::ManualPrimitiveHashCode,
        mid_x,
        "val",
        "Replace",
        vec![],
    );
    let mut ctx2 = CodeActionContext::new(db.db(), file_both);
    let out2 = ReplaceText.offer(&mut ctx2, &d2);
    assert_eq!(
        out2[0].1,
        CodeActionData::ReplaceText {
            start: mid_x.start().into(),
            end: mid_x.end().into(),
            text: SmolStr::new_static(" val "),
            import: None,
        }
    );

    // 3. BOF to EOF (0..1) -> no leading or trailing space, no panic.
    let all = TextRange::new(0.into(), 1.into());
    let d3 = diag_with_replacement(
        DiagnosticKind::DoubleDateComparison,
        all,
        "y",
        "Replace",
        vec![],
    );
    let mut ctx3 = CodeActionContext::new(db.db(), file_bounds);
    let out3 = ReplaceText.offer(&mut ctx3, &d3);
    assert_eq!(
        out3[0].1,
        CodeActionData::ReplaceText {
            start: 0,
            end: 1,
            text: SmolStr::new_static("y"),
            import: None,
        }
    );
}

#[test]
fn offered_replace_text_edit_and_import_apply_cleanly_to_source() {
    let mut db = TestDb::new();
    db.add_file_at(
        "java/util/Objects.java",
        "package java.util;\npublic final class Objects { public static int hash(Object... v) { return 0; } }\n",
        Language::Java,
    );
    let source = "package app;\n\nclass A {\n    int h(int a, int b) {\n        return 31 * a + b;\n    }\n}\n";
    let (file, id) = db.add_file_at("app/A.java", source, Language::Java);
    db.seal_workspace();

    let target = span_of(source, "31 * a + b");
    let diag = diag_with_replacement(
        DiagnosticKind::ManualHashCombination,
        target,
        "Objects.hash(a, b)",
        "Use Objects.hash",
        vec![type_name(0, "java.util.Objects", true)],
    );
    let mut ctx = CodeActionContext::new(db.db(), file);
    let offered = ReplaceText.offer(&mut ctx, &diag);
    assert_eq!(offered.len(), 1);

    let CodeActionData::ReplaceText {
        start,
        end,
        ref text,
        ref import,
    } = offered[0].1
    else {
        panic!("expected ReplaceText data");
    };
    let import_fqn = import.as_deref().expect("expected import");

    let mut tx = RefactoringTransaction::new("replace-text");
    tx.edit(
        db.db(),
        id,
        TextRange::new(start.into(), end.into()),
        text.clone(),
    )
    .unwrap();
    let imp_tx = import_transaction(db.db(), file, import_fqn, &FormatOptions::default()).unwrap();
    for fe in imp_tx.file_edits {
        tx.file_edits.join(fe).unwrap();
    }
    let tx = tx
        .validate(db.db())
        .expect("combined edit + import validates");
    let updated = apply(source, &tx.file_edits[0].edits);
    assert!(updated.contains("import java.util.Objects;"), "{updated}");
    assert!(updated.contains("return Objects.hash(a, b);"), "{updated}");
}
