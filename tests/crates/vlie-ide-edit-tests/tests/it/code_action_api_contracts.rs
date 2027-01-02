// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_ide_edit::code_action_api` data types, `ActionAnchor`,
//! `Refusal`, and `CodeActionContext`.

use std::collections::BTreeMap;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::{ContentHash, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_ide_edit::code_action_api::{
    ActionAnchor, Answers, CodeAction, CodeActionContext, CodeActionData, CodeActionKind,
    MoveDirection, Refusal,
};
use vlie_ide_edit::transaction::TransactionError;
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_salsa::TestDb;
use vlie_syntax_kind::SyntaxKind;

fn dummy_symbol(key: &'static str) -> SymbolId {
    SymbolId {
        key: SmolStr::new_static(key),
        archive: None,
        usage: None,
    }
}

fn non_empty_range(start: u32, end: u32) -> TextRange {
    TextRange::new(TextSize::from(start), TextSize::from(end))
}

#[test]
fn code_action_kind_as_str_and_is_refactoring_cover_all_seven_variants() {
    let expected = [
        (CodeActionKind::QuickFix, "quickfix", false),
        (
            CodeActionKind::OrganizeImports,
            "source.organizeImports",
            false,
        ),
        (CodeActionKind::FixAll, "source.fixAll", false),
        (CodeActionKind::Extract, "refactor.extract", true),
        (CodeActionKind::Inline, "refactor.inline", true),
        (CodeActionKind::Rewrite, "refactor.rewrite", true),
        (CodeActionKind::Move, "refactor.move", true),
    ];
    for (kind, name, refactoring) in expected {
        assert_eq!(kind.as_str(), name);
        assert_eq!(kind.is_refactoring(), refactoring);
        let json = serde_json::to_string(&kind).expect("serialize kind");
        let back: CodeActionKind = serde_json::from_str(&json).expect("deserialize kind");
        assert_eq!(back, kind);
    }
}

#[test]
fn move_direction_serializes_in_camel_case_and_round_trips() {
    for (dir, expected_json) in [
        (MoveDirection::Left, "\"left\""),
        (MoveDirection::Right, "\"right\""),
    ] {
        let json = serde_json::to_string(&dir).expect("serialize direction");
        assert_eq!(json, expected_json);
        let back: MoveDirection = serde_json::from_str(&json).expect("deserialize direction");
        assert_eq!(back, dir);
    }
}

#[test]
fn code_action_data_kind_answers_and_serde_round_trip_all_variants() {
    let mut ref_opts = Answers::new();
    ref_opts.insert(SmolStr::new_static("name"), SmolStr::new_static("value"));
    let mut sig_opts = BTreeMap::new();
    sig_opts.insert(
        SmolStr::new_static("visibility"),
        SmolStr::new_static("public"),
    );

    let variants: Vec<(CodeActionData, CodeActionKind, bool)> = vec![
        (
            CodeActionData::AddImport {
                fqn: SmolStr::new_static("java.util.List"),
            },
            CodeActionKind::QuickFix,
            false,
        ),
        (
            CodeActionData::QualifyName {
                fqn: SmolStr::new_static("java.util.Map"),
                start: 10,
                end: 13,
            },
            CodeActionKind::QuickFix,
            false,
        ),
        (
            CodeActionData::AddOverride {
                method: dummy_symbol("p/C#run:()V"),
            },
            CodeActionKind::Rewrite,
            false,
        ),
        (
            CodeActionData::RemoveImport { start: 0, end: 22 },
            CodeActionKind::QuickFix,
            false,
        ),
        (
            CodeActionData::OrganizeImports {
                remove: vec![(0, 15)],
                add: vec![SmolStr::new_static("p.A")],
                thresholds: true,
            },
            CodeActionKind::OrganizeImports,
            false,
        ),
        (
            CodeActionData::ExpandOnDemandImport { start: 0, end: 18 },
            CodeActionKind::Rewrite,
            false,
        ),
        (
            CodeActionData::ExpandStaticImport { start: 20, end: 24 },
            CodeActionKind::Rewrite,
            false,
        ),
        (
            CodeActionData::ReplaceText {
                start: 5,
                end: 12,
                text: SmolStr::new_static("Long.parseLong(s)"),
                import: Some(SmolStr::new_static("java.lang.Long")),
            },
            CodeActionKind::QuickFix,
            false,
        ),
        (
            CodeActionData::Refactoring {
                action: SmolStr::new_static("extract-method"),
                kind: CodeActionKind::Extract,
                start: 30,
                end: 60,
                options: ref_opts.clone(),
            },
            CodeActionKind::Extract,
            true,
        ),
        (
            CodeActionData::ExtractLocal {
                start: 12,
                end: 20,
                expression_hash: ContentHash::of("a + b"),
                replace_all_occurrences: true,
            },
            CodeActionKind::Extract,
            false,
        ),
        (
            CodeActionData::RemoveParameter {
                function: dummy_symbol("p/C#f:(I)V"),
                index: 0,
                name: SmolStr::new_static("unused"),
            },
            CodeActionKind::Rewrite,
            false,
        ),
        (
            CodeActionData::MoveParameter {
                function: dummy_symbol("p/C#f:(II)V"),
                index: 1,
                name: SmolStr::new_static("second"),
                direction: MoveDirection::Left,
            },
            CodeActionKind::Rewrite,
            false,
        ),
        (
            CodeActionData::ChangeSignature {
                target: dummy_symbol("p/C#g:()V"),
                options: sig_opts.clone(),
            },
            CodeActionKind::Rewrite,
            true,
        ),
        (
            CodeActionData::FixAll {
                fixes: vec![CodeActionData::RemoveImport { start: 0, end: 10 }],
            },
            CodeActionKind::FixAll,
            false,
        ),
    ];

    for (mut data, expected_kind, has_answers) in variants {
        assert_eq!(data.kind(), expected_kind);
        assert_eq!(data.answers().is_some(), has_answers);

        let json = serde_json::to_string(&data).expect("serialize CodeActionData");
        let back: CodeActionData = serde_json::from_str(&json).expect("deserialize CodeActionData");
        assert_eq!(back, data);

        let mut updated = Answers::new();
        updated.insert(SmolStr::new_static("k"), SmolStr::new_static("v"));
        data.set_answers(updated.clone());
        if has_answers {
            assert_eq!(data.answers(), Some(&updated));
        } else {
            assert_eq!(data.answers(), None);
        }
    }
}

#[test]
fn code_action_struct_and_default_serde_fields_round_trip() {
    // Omitted optional serde fields deserialize to defaults.
    let raw_organize = r#"{"codeAction":"organizeImports","remove":[]}"#;
    let parsed_org: CodeActionData = serde_json::from_str(raw_organize).unwrap();
    assert_eq!(
        parsed_org,
        CodeActionData::OrganizeImports {
            remove: Vec::new(),
            add: Vec::new(),
            thresholds: false,
        }
    );

    let raw_replace = r#"{"codeAction":"replaceText","start":1,"end":2,"text":"x"}"#;
    let parsed_rep: CodeActionData = serde_json::from_str(raw_replace).unwrap();
    assert_eq!(
        parsed_rep,
        CodeActionData::ReplaceText {
            start: 1,
            end: 2,
            text: SmolStr::new_static("x"),
            import: None,
        }
    );

    let action = CodeAction {
        id: SmolStr::new_static("replace-text"),
        title: "Replace".to_owned(),
        kind: CodeActionKind::QuickFix,
        diagnostic: Some(0),
        preferred: true,
        data: parsed_rep,
    };
    assert_eq!(action.clone(), action);
    assert_eq!(action.diagnostic, Some(0));
    assert!(action.preferred);
}

#[test]
fn refusal_display_and_conversion_into_transaction_error() {
    let cases = [
        (Refusal::SyntaxError, "syntax error"),
        (Refusal::Generated, "generated"),
        (Refusal::EntryPoint, "runtime calls"),
        (Refusal::Native, "native"),
        (Refusal::ExpectActual, "`expect`"),
        (Refusal::Convention, "operator or infix"),
        (Refusal::ContextParameter, "context parameter"),
        (Refusal::DuplicateParameter, "already has a parameter"),
        (Refusal::NotKotlin, "Kotlin"),
        (Refusal::ParameterPosition, "too few parameters"),
        (Refusal::MissingDefault, "default value"),
        (Refusal::InvalidDefault(SmolStr::new_static("bad")), "bad"),
        (Refusal::DefaultValue, "constant"),
        (Refusal::DefaultDependency, "depends on a parameter"),
        (Refusal::DefaultEffect, "default value's effects"),
        (Refusal::Overrides, "overrides or implements"),
        (Refusal::UnknownSupertype, "supertype"),
        (Refusal::Lambda, "lambda"),
        (Refusal::NoBody, "no body"),
        (Refusal::Used, "uses the parameter"),
        (Refusal::TypeArgument, "type argument"),
        (Refusal::Vararg, "vararg"),
        (Refusal::NotACall, "method reference"),
        (Refusal::GeneratedCall, "generated code"),
        (Refusal::ArgumentMismatch, "don't match"),
        (Refusal::UnresolvedCall, "doesn't resolve"),
        (Refusal::NoStatement, "side effects"),
        (Refusal::NoStatementBefore, "before its call"),
        (Refusal::EvaluationOrder, "another order"),
        (Refusal::Unnameable, "can't be named"),
        (Refusal::Shadowing, "shadow"),
        (Refusal::SignatureTaken, "new parameters"),
        (Refusal::WouldOverride, "would override"),
        (Refusal::OtherOverload(SmolStr::new_static("foo")), "foo"),
        (Refusal::LibraryMember, "outside workspace"),
        (Refusal::MethodReference, "callable reference"),
        (Refusal::InvalidOption(SmolStr::new_static("opt")), "opt"),
        (Refusal::InvalidAccess, "access modifier"),
        (Refusal::UnrepresentableType, "cannot be written"),
        (Refusal::NoChange, "matches the current signature"),
        (
            Refusal::UnhandledException(SmolStr::new_static("IOException")),
            "IOException",
        ),
    ];
    for (refusal, expected_substr) in cases {
        let rendered = refusal.to_string();
        assert!(rendered.contains(expected_substr), "{rendered}");
        let tx_err: TransactionError = refusal.clone().into();
        assert_eq!(tx_err, TransactionError::Refused(refusal));
        assert_eq!(tx_err.to_string(), rendered);
    }
}

#[test]
fn action_anchor_locate_matches_exact_group_and_rejects_mismatches() {
    let d0 = Diagnostic::with_args(
        DiagnosticKind::TemporaryObjectOnStringParse,
        non_empty_range(0, 5),
        [SmolStr::new_static("Long")],
    );
    let d1 = Diagnostic::with_args(
        DiagnosticKind::TemporaryObjectOnStringParse,
        non_empty_range(10, 15),
        [SmolStr::new_static("Long")],
    );
    let d2 = Diagnostic::with_args(
        DiagnosticKind::TemporaryObjectOnStringParse,
        non_empty_range(20, 25),
        [SmolStr::new_static("Integer")],
    );
    let d3 = Diagnostic::new(
        DiagnosticKind::ManualPrimitiveHashCode,
        non_empty_range(30, 35),
    );
    let all = vec![d0.clone(), d1.clone(), d2.clone(), d3.clone()];

    // Group of 2 diagnostics with ("Long").
    let first = ActionAnchor {
        code: SmolStr::new(d0.code()),
        args: vec![SmolStr::new_static("Long")],
        ordinal: 0,
        count: 2,
    };
    let second = ActionAnchor {
        ordinal: 1,
        ..first.clone()
    };
    assert_eq!(first.locate(&all), Some(&d0));
    assert_eq!(second.locate(&all), Some(&d1));

    // Group count mismatch returns None.
    let wrong_count = ActionAnchor {
        count: 3,
        ..first.clone()
    };
    assert_eq!(wrong_count.locate(&all), None);

    // Ordinal out of range returns None.
    let oob_ordinal = ActionAnchor {
        ordinal: 2,
        ..first.clone()
    };
    assert_eq!(oob_ordinal.locate(&all), None);

    // Different args group is distinct.
    let integer_anchor = ActionAnchor {
        code: SmolStr::new(d2.code()),
        args: vec![SmolStr::new_static("Integer")],
        ordinal: 0,
        count: 1,
    };
    assert_eq!(integer_anchor.locate(&all), Some(&d2));

    // Different code group with empty args is distinct.
    let hash_anchor = ActionAnchor {
        code: SmolStr::new(d3.code()),
        args: Vec::new(),
        ordinal: 0,
        count: 1,
    };
    assert_eq!(hash_anchor.locate(&all), Some(&d3));

    // Empty diagnostics slice never locates a count >= 1 anchor.
    assert_eq!(first.locate(&[]), None);

    // Serde round-trip of ActionAnchor.
    let json = serde_json::to_string(&first).expect("serialize anchor");
    let back: ActionAnchor = serde_json::from_str(&json).expect("deserialize anchor");
    assert_eq!(back, first);
}

#[test]
fn code_action_context_caches_imports_root_and_declares_type() {
    let mut db = TestDb::new();
    let source =
        "package p;\nimport java.util.List;\npublic class Alpha {\n    static class Inner {}\n}\n";
    let (file, _) = db.add_file_at("p/Alpha.java", source, Language::Java);
    db.seal_workspace();

    let mut ctx = CodeActionContext::new(db.db(), file);
    let (_, ctx_file) = ctx.file();
    assert!(ctx_file == file, "context file should match input file");

    // Lazy imports() is initialized on first call and reused.
    let first_ptr: *const _ = ctx.imports();
    assert_eq!(ctx.imports().imports().len(), 1);
    assert_eq!(ctx.imports() as *const _, first_ptr);

    // Lazy root() is initialized on first call and reused.
    let root_ptr: *const _ = ctx.root();
    assert_eq!(ctx.root().kind(), SyntaxKind::SOURCE_FILE);
    assert_eq!(ctx.root() as *const _, root_ptr);

    // declares_type() caches both true and false results.
    assert!(ctx.declares_type("Alpha"));
    assert!(ctx.declares_type("Alpha"));
    assert!(ctx.declares_type("Inner"));
    assert!(!ctx.declares_type("Missing"));
    assert!(!ctx.declares_type("Missing"));

    // choices_cache is mutable and readable.
    ctx.choices_cache.insert(
        ("E1", SmolStr::new_static("Foo")),
        vec![(SmolStr::new_static("p.Foo"), false)],
    );
    assert_eq!(ctx.choices_cache.len(), 1);
}
