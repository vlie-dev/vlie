// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `CodeActionProvider` dispatch, `compute_refactoring_with_options`,
//! `lowered_expr_in_file`, and `code_action_api::level`.

use std::collections::BTreeMap;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::{JavaVersion, KotlinVersion, Language, TargetVersions};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_ide_edit::code_action_api::{
    Answers, CodeActionContext, CodeActionData, CodeActionKind, CodeActionProvider, LanguageLevel,
    OptionKind, RefactoringOption, Refusal, compute_refactoring_with_options, lowered_expr_in_file,
    supports,
};
use vlie_ide_edit::formatting::{FormatOptions, ImportLayout};
use vlie_ide_edit::transaction::{RefactoringTransaction, TransactionError, apply};
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{LanguageVersions, SourceFile, TestDb, VlieDatabase};
use vlie_syntax_kind::SyntaxKind;

struct StubProvider {
    action_id: &'static str,
    languages: &'static [Language],
    min: Option<LanguageLevel>,
    max: Option<LanguageLevel>,
    options: Vec<RefactoringOption>,
    fail_compute: bool,
    break_syntax: bool,
}

impl StubProvider {
    fn java(action_id: &'static str) -> Self {
        Self {
            action_id,
            languages: &[Language::Java],
            min: None,
            max: None,
            options: Vec::new(),
            fail_compute: false,
            break_syntax: false,
        }
    }
}

impl CodeActionProvider for StubProvider {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        self.languages
    }

    fn min_level(&self) -> Option<LanguageLevel> {
        self.min
    }

    fn max_level(&self) -> Option<LanguageLevel> {
        self.max
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static(self.action_id)
    }

    fn options(
        &self,
        _db: &VlieDatabase,
        _file: SourceFile,
        data: &CodeActionData,
    ) -> Vec<RefactoringOption> {
        match data {
            CodeActionData::Refactoring { action, .. } if action == self.action_id => {
                self.options.clone()
            }
            CodeActionData::ChangeSignature { .. } => self.options.clone(),
            _ => Vec::new(),
        }
    }

    fn compute(
        &self,
        _registry: &[&dyn CodeActionProvider],
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
        _options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let answers = match data {
            CodeActionData::Refactoring {
                action, options, ..
            } if action == self.action_id => options,
            CodeActionData::ChangeSignature { options, .. } if self.action_id == "change-sig" => {
                options
            }
            _ => return None,
        };
        if self.fail_compute {
            return Some(Err(TransactionError::Refused(Refusal::NoChange)));
        }
        let id = file.file_id(db);
        let mut tx = RefactoringTransaction::new(self.action_id);
        let replacement = if self.break_syntax {
            "class {".to_owned()
        } else if let Some(val) = answers.get("name") {
            format!("/* {val} */ ")
        } else {
            format!("/* {} */ ", self.action_id)
        };
        let range = if self.break_syntax {
            TextRange::new(0.into(), TextSize::of(file.content(db).as_ref()))
        } else {
            TextRange::empty(0.into())
        };
        if let Err(err) = tx.edit(db, id, range, replacement) {
            return Some(Err(err));
        }
        Some(Ok(tx))
    }
}

struct MinimalProvider;

impl CodeActionProvider for MinimalProvider {
    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("minimal")
    }
}

#[test]
fn code_action_provider_default_trait_methods_have_expected_defaults() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("class A {}\n");
    db.seal_workspace();
    let data = CodeActionData::RemoveImport { start: 0, end: 1 };
    let mut ctx = CodeActionContext::new(db.db(), file);
    let diag = Diagnostic::new(
        DiagnosticKind::ManualPrimitiveHashCode,
        TextRange::new(0.into(), 5.into()),
    );
    let layout = || ImportLayout::default();

    assert_eq!(MinimalProvider.kind(), CodeActionKind::QuickFix);
    assert!(MinimalProvider.codes().is_empty());
    assert_eq!(MinimalProvider.min_level(), None);
    assert_eq!(MinimalProvider.max_level(), None);
    assert!(!MinimalProvider.handles_diagnostic_code_action(&data));
    assert!(MinimalProvider.options(db.db(), file, &data).is_empty());
    assert!(
        MinimalProvider
            .cli_option_keys(db.db(), file, &data)
            .is_empty()
    );
    assert!(!MinimalProvider.requires_input_prompt(&data));
    assert!(MinimalProvider.offer(&mut ctx, &diag).is_empty());
    assert!(
        MinimalProvider
            .offer_file(&[], db.db(), file, &[], &layout)
            .is_empty()
    );
    assert!(
        MinimalProvider
            .offer_range(db.db(), file, TextRange::empty(0.into()))
            .is_empty()
    );
    assert!(
        MinimalProvider
            .offer_range_with_options(db.db(), file, TextRange::empty(0.into()), &[])
            .is_empty()
    );
    assert!(
        MinimalProvider
            .compute(&[], db.db(), file, &data, &FormatOptions::default())
            .is_none()
    );
    assert!(
        MinimalProvider
            .compute_with_options(&[], db.db(), file, &data, &FormatOptions::default(), &[])
            .is_none()
    );
}

#[test]
fn compute_with_options_rejects_unexpected_options_and_propagates_compute_errors() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("class A {}\n");
    db.seal_workspace();

    let data = CodeActionData::Refactoring {
        action: SmolStr::new_static("stub-action"),
        kind: CodeActionKind::Rewrite,
        start: 0,
        end: 5,
        options: Answers::new(),
    };

    // Unexpected refactor_options on Ok result yields InvalidOption.
    let ok_provider = StubProvider::java("stub-action");
    let res = ok_provider
        .compute_with_options(
            &[],
            db.db(),
            file,
            &data,
            &FormatOptions::default(),
            &[("extra".to_owned(), "1".to_owned())],
        )
        .expect("provider handles data");
    assert!(matches!(
        res,
        Err(TransactionError::InvalidOption { ref key, ref reason })
            if key == "extra" && reason.contains("stub-action")
    ));

    // When compute itself returns Err, that error propagates even with refactor_options.
    let err_provider = StubProvider {
        fail_compute: true,
        ..StubProvider::java("stub-action")
    };
    let propagated = err_provider
        .compute_with_options(
            &[],
            db.db(),
            file,
            &data,
            &FormatOptions::default(),
            &[("extra".to_owned(), "1".to_owned())],
        )
        .expect("provider handles data");
    assert_eq!(
        propagated,
        Err(TransactionError::Refused(Refusal::NoChange))
    );

    // Non-matching action returns None.
    let other = CodeActionData::Refactoring {
        action: SmolStr::new_static("other"),
        kind: CodeActionKind::Rewrite,
        start: 0,
        end: 5,
        options: Answers::new(),
    };
    assert!(
        ok_provider
            .compute_with_options(&[], db.db(), file, &other, &FormatOptions::default(), &[])
            .is_none()
    );
}

#[test]
fn compute_refactoring_with_options_enforces_level_options_fallback_and_validation() {
    let mut db = TestDb::new();
    let (file, id) = db.add_java("class A {}\n");
    db.seal_workspace();

    let data = CodeActionData::Refactoring {
        action: SmolStr::new_static("stub-action"),
        kind: CodeActionKind::Rewrite,
        start: 0,
        end: 5,
        options: Answers::new(),
    };

    // 1. Level filter excludes provider -> StaleContent.
    let future_only = StubProvider {
        min: Some(LanguageLevel::Java(JavaVersion(99))),
        ..StubProvider::java("stub-action")
    };
    let providers: [&dyn CodeActionProvider; 1] = [&future_only];
    assert_eq!(
        compute_refactoring_with_options(
            &providers,
            db.db(),
            file,
            &data,
            &FormatOptions::default(),
            &[]
        ),
        Err(TransactionError::StaleContent(id))
    );

    // 2. Declared option with default is populated and passed to compute.
    let with_default = StubProvider {
        options: vec![RefactoringOption {
            key: SmolStr::new_static("name"),
            label: "Name".to_owned(),
            kind: OptionKind::Text,
            default: Some(SmolStr::new_static("fallback")),
        }],
        ..StubProvider::java("stub-action")
    };
    assert_eq!(
        with_default.cli_option_keys(db.db(), file, &data),
        vec![SmolStr::new_static("name")]
    );
    let providers: [&dyn CodeActionProvider; 1] = [&with_default];
    let tx = compute_refactoring_with_options(
        &providers,
        db.db(),
        file,
        &data,
        &FormatOptions::default(),
        &[],
    )
    .expect("default option fills in and validates");
    assert_eq!(
        apply(file.content(db.db()), &tx.file_edits[0].edits),
        "/* fallback */ class A {}\n"
    );

    // 3. Multi-provider list dispatches to the second provider when first declines.
    let first = StubProvider::java("unrelated");
    let second = StubProvider::java("stub-action");
    let multi: [&dyn CodeActionProvider; 2] = [&first, &second];
    let tx2 = compute_refactoring_with_options(
        &multi,
        db.db(),
        file,
        &data,
        &FormatOptions::default(),
        &[],
    )
    .expect("second provider handles data");
    assert_eq!(
        apply(file.content(db.db()), &tx2.file_edits[0].edits),
        "/* stub-action */ class A {}\n"
    );

    // 4. Missing required option (no default) returns InvalidOption before compute.
    let required = StubProvider {
        options: vec![RefactoringOption {
            key: SmolStr::new_static("name"),
            label: "Name".to_owned(),
            kind: OptionKind::Text,
            default: None,
        }],
        ..StubProvider::java("stub-action")
    };
    let providers: [&dyn CodeActionProvider; 1] = [&required];
    assert!(matches!(
        compute_refactoring_with_options(
            &providers,
            db.db(),
            file,
            &data,
            &FormatOptions::default(),
            &[]
        ),
        Err(TransactionError::InvalidOption { ref key, .. }) if key == "name"
    ));

    // 5. ChangeSignature answers are also validated through checked().
    let sig_provider = StubProvider {
        options: vec![RefactoringOption {
            key: SmolStr::new_static("name"),
            label: "Name".to_owned(),
            kind: OptionKind::Choice(vec![SmolStr::new_static("ok")]),
            default: Some(SmolStr::new_static("ok")),
        }],
        ..StubProvider::java("change-sig")
    };
    let sig_data = CodeActionData::ChangeSignature {
        target: SymbolId {
            key: SmolStr::new_static("A#m:()V"),
            archive: None,
            usage: None,
        },
        options: BTreeMap::new(),
    };
    let providers: [&dyn CodeActionProvider; 1] = [&sig_provider];
    let sig_tx = compute_refactoring_with_options(
        &providers,
        db.db(),
        file,
        &sig_data,
        &FormatOptions::default(),
        &[],
    )
    .expect("ChangeSignature default option validates");
    assert_eq!(
        apply(file.content(db.db()), &sig_tx.file_edits[0].edits),
        "/* ok */ class A {}\n"
    );

    // 6. Transaction failing tx.validate returns BreaksSyntax.
    let broken = StubProvider {
        break_syntax: true,
        ..StubProvider::java("stub-action")
    };
    let providers: [&dyn CodeActionProvider; 1] = [&broken];
    assert_eq!(
        compute_refactoring_with_options(
            &providers,
            db.db(),
            file,
            &data,
            &FormatOptions::default(),
            &[]
        ),
        Err(TransactionError::BreaksSyntax(id))
    );
}

#[test]
fn language_level_of_file_and_supports_check_bounds_overrides_and_languages() {
    let mut db = TestDb::new();
    let (java_file, java_id) = db.add_file_at("A.java", "class A {}", Language::Java);
    let (java_override, override_id) = db.add_file_at("A2.java", "class A2 {}", Language::Java);
    let (kt_file, _) = db.add_file_at("B.kt", "class B", Language::Kotlin);
    let (kts_file, _) = db.add_file_at("C.kts", "val x = 1", Language::KotlinScript);
    let (groovy_file, _) = db.add_file_at("D.groovy", "class D {}", Language::Groovy);
    let (scala_file, _) = db.add_file_at("E.scala", "class E", Language::Scala);
    let (clojure_file, _) = db.add_file_at("F.clj", "(ns f)", Language::Clojure);
    let (unknown_file, _) = db.add_file_at("G.txt", "hello", Language::Unknown);
    db.seal_workspace();

    let mut overrides = BTreeMap::new();
    overrides.insert(
        override_id,
        TargetVersions {
            java: JavaVersion(8),
            ..TargetVersions::default()
        },
    );
    let versions = LanguageVersions::new(
        db.db(),
        overrides,
        TargetVersions {
            java: JavaVersion(17),
            kotlin: KotlinVersion::V2_1,
            ..TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(versions);
    let _ = java_id;

    assert_eq!(
        LanguageLevel::of_file(db.db(), java_file),
        Some(LanguageLevel::Java(JavaVersion(17)))
    );
    assert_eq!(
        LanguageLevel::of_file(db.db(), java_override),
        Some(LanguageLevel::Java(JavaVersion(8)))
    );
    assert_eq!(
        LanguageLevel::of_file(db.db(), kt_file),
        Some(LanguageLevel::Kotlin(KotlinVersion::V2_1))
    );
    assert_eq!(
        LanguageLevel::of_file(db.db(), kts_file),
        Some(LanguageLevel::Kotlin(KotlinVersion::V2_1))
    );
    for unsupported in [groovy_file, scala_file, clojure_file, unknown_file] {
        assert_eq!(LanguageLevel::of_file(db.db(), unsupported), None);
    }

    // Bounded Java provider: Java 11..=21.
    let java_bounded = StubProvider {
        min: Some(LanguageLevel::Java(JavaVersion(11))),
        max: Some(LanguageLevel::Java(JavaVersion(21))),
        ..StubProvider::java("java-bounded")
    };
    assert!(supports(
        &java_bounded,
        Language::Java,
        Some(LanguageLevel::Java(JavaVersion(11)))
    ));
    assert!(supports(
        &java_bounded,
        Language::Java,
        Some(LanguageLevel::Java(JavaVersion(17)))
    ));
    assert!(supports(
        &java_bounded,
        Language::Java,
        Some(LanguageLevel::Java(JavaVersion(21)))
    ));
    assert!(!supports(
        &java_bounded,
        Language::Java,
        Some(LanguageLevel::Java(JavaVersion(8)))
    ));
    assert!(!supports(
        &java_bounded,
        Language::Java,
        Some(LanguageLevel::Java(JavaVersion(25)))
    ));
    assert!(!supports(
        &java_bounded,
        Language::Java,
        Some(LanguageLevel::Kotlin(KotlinVersion::V2_1))
    ));
    assert!(!supports(&java_bounded, Language::Java, None));

    let unbounded = StubProvider::java("unbounded");
    assert!(supports(&unbounded, Language::Java, None));
    assert!(!supports(&unbounded, Language::Kotlin, None));

    let kt_bounded = StubProvider {
        languages: &[Language::Kotlin, Language::KotlinScript],
        min: Some(LanguageLevel::Kotlin(KotlinVersion::V2_0)),
        max: Some(LanguageLevel::Kotlin(KotlinVersion::V2_2)),
        ..StubProvider::java("kt-bounded")
    };
    assert!(supports(
        &kt_bounded,
        Language::Kotlin,
        Some(LanguageLevel::Kotlin(KotlinVersion::V2_1))
    ));
    assert!(supports(
        &kt_bounded,
        Language::KotlinScript,
        Some(LanguageLevel::Kotlin(KotlinVersion::V2_2))
    ));
    assert!(!supports(
        &kt_bounded,
        Language::Kotlin,
        Some(LanguageLevel::Kotlin(KotlinVersion::V2_3))
    ));
    assert!(!supports(
        &kt_bounded,
        Language::Kotlin,
        Some(LanguageLevel::Java(JavaVersion(17)))
    ));
}

#[test]
fn lowered_expr_in_file_handles_java_and_kotlin_expressions_nested_scopes_and_non_exprs() {
    let mut db = TestDb::new();
    let java_src = "\
class Host {
    int top(int a) {
        int x = /* leading trivia */ a + 1;
        Runnable r = () -> {
            int y = x * 2;
        };
        class Local {
            int inner() { return a + 3; }
        }
        return x;
    }
}
";
    let (java_file, _) = db.add_java(java_src);
    let kt_src = "\
class Host {
    fun top(a: Int): Int {
        val x = /* lead */ a + 1
        val f = { b: Int -> b * 2 }
        return f(x)
    }
}
";
    let (kt_file, _) = db.add_kotlin(kt_src);
    db.seal_workspace();

    let java_root = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db.db(), java_file)
            .green()
            .clone(),
    );
    let java_binaries: Vec<SyntaxNode> = java_root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::BINARY_EXPR)
        .collect();
    assert_eq!(java_binaries.len(), 3);
    for expr_node in &java_binaries {
        assert!(
            lowered_expr_in_file(db.db(), java_file, expr_node).is_some(),
            "expected lowered Java expr for {:?}",
            expr_node.text().to_string()
        );
    }
    assert!(lowered_expr_in_file(db.db(), java_file, &java_root).is_none());
    let java_class = java_root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CLASS_DECL)
        .expect("class decl");
    assert!(lowered_expr_in_file(db.db(), java_file, &java_class).is_none());

    let kt_root = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db.db(), kt_file)
            .green()
            .clone(),
    );
    let kt_binaries: Vec<SyntaxNode> = kt_root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::KT_BINARY_EXPR)
        .collect();
    assert_eq!(kt_binaries.len(), 2);
    for expr_node in &kt_binaries {
        assert!(
            lowered_expr_in_file(db.db(), kt_file, expr_node).is_some(),
            "expected lowered Kotlin expr for {:?}",
            expr_node.text().to_string()
        );
    }
    assert!(lowered_expr_in_file(db.db(), kt_file, &kt_root).is_none());
}
