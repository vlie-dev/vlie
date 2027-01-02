// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The imports a batch leaves: what an accepted edit names stays imported,
//! whatever else the batch removes (`REQ-9802`, `REQ-9932`).

use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::AnalysisDraft;
use vlie_salsa::AvailabilityLevel;
use vlie_test_mocks::TestDb;

use smol_str::SmolStr;
use vlie_diagnostics::Diagnostic;
use vlie_ide_code_actions::code_actions::*;
use vlie_ide_edit::formatting::FormatOptions;
use vlie_ide_edit::transaction::{TransactionError, apply};

/// Removes the import `line` of `text`, the `nth` of its spelling.
fn remove(text: &str, line: &str, nth: usize) -> CodeActionData {
    let (at, _) = text.match_indices(line).nth(nth).unwrap();
    CodeActionData::RemoveImport {
        start: at as u32,
        end: (at + line.len()) as u32,
    }
}

fn replace(text: &str, old: &str, new: &str, import: &str) -> CodeActionData {
    let start = text.find(old).unwrap() as u32;
    CodeActionData::ReplaceText {
        start,
        end: start + old.len() as u32,
        text: new.into(),
        import: Some(import.into()),
    }
}

/// `text` after one batch of `codeActions`, in the order given and reversed.
fn batched(text: &str, language: Language, mut fixes: Vec<CodeActionData>) -> String {
    let mut db = TestDb::new();
    let name = if language == Language::Java {
        "/ws/A.java"
    } else {
        "/ws/A.kt"
    };
    let (file, _) = db.add_file_at(name, text, language);
    db.seal_workspace();
    let registry = if language == Language::Kotlin {
        let defaults = CodeActionRegistry::default();
        let remove = defaults
            .providers()
            .iter()
            .copied()
            .find(|provider| provider.codes().contains(&DiagnosticKind::KUnusedImport))
            .expect("remove import provider");
        let fix_all = defaults
            .providers()
            .iter()
            .copied()
            .find(|provider| provider.kind() == CodeActionKind::FixAll)
            .expect("fix all provider");
        CodeActionRegistry::new(Box::leak(Box::new([remove, fix_all, &HelperProvider])))
    } else {
        CodeActionRegistry::default()
    };
    let mut run = || {
        let tx = registry
            .compute_code_action(
                db.db(),
                file,
                &CodeActionData::FixAll {
                    fixes: fixes.to_vec(),
                },
                &FormatOptions::default(),
            )
            .unwrap();
        fixes.reverse();
        apply(text, &tx.file_edits[0].edits)
    };
    let forward = run();
    assert_eq!(run(), forward, "the order of the fixes decides");
    forward
}

/// An import that the batch would remove stays where it binds the type an
/// edit of the batch names, and a new one is added where it doesn't.
#[test]
fn a_batch_keeps_the_import_that_one_of_its_edits_needs() {
    let class = "class A { int f() { return 0; } }";
    let fixed = "class A { int f() { return Objects.hash(); } }";
    for (imports, removed, expected) in [
        (
            "import java.util.*;\n",
            &[("import java.util.*;", 0)][..],
            "import java.util.*;\n",
        ),
        (
            "import java.util.Objects;\n",
            &[("import java.util.Objects;", 0)],
            "import java.util.Objects;\n",
        ),
        // The single import is enough, and the unrelated one still goes.
        (
            "import a.Unused;\nimport java.util.*;\nimport java.util.Objects;\n",
            &[
                ("import a.Unused;", 0),
                ("import java.util.*;", 0),
                ("import java.util.Objects;", 0),
            ],
            "import java.util.Objects;\n",
        ),
        // The duplicate goes, because the first one binds the type.
        (
            "import java.util.*;\nimport java.util.*;\n",
            &[("import java.util.*;", 1)],
            "import java.util.*;\n",
        ),
        // A static import of a member doesn't bind the type.
        (
            "import static java.util.Objects.hash;\n",
            &[("import static java.util.Objects.hash;", 0)],
            "import java.util.Objects;\n",
        ),
        (
            "import java.util.function.*;\n",
            &[("import java.util.function.*;", 0)],
            "import java.util.Objects;\n",
        ),
        // The import of another type of the name goes in the same edit.
        (
            "import b.Objects;\n",
            &[("import b.Objects;", 0)],
            "import java.util.Objects;\n",
        ),
    ] {
        let text = format!("{imports}{class}");
        let mut fixes = vec![replace(
            &text,
            "return 0;",
            "return Objects.hash();",
            "java.util.Objects",
        )];
        fixes.extend(removed.iter().map(|&(line, nth)| remove(&text, line, nth)));
        assert_eq!(
            batched(&text, Language::Java, fixes),
            format!("{expected}{fixed}")
        );
    }
}

/// A Kotlin alias doesn't bind the type's own name.
#[test]
fn a_batch_replaces_an_unused_alias_with_the_import_an_edit_needs() {
    let text = "import java.util.Objects as O\n\nfun f() = 0\n";
    let fixes = vec![
        replace(text, "= 0", "= Objects.hash()", "java.util.Objects"),
        remove(text, "import java.util.Objects as O", 0),
    ];
    assert_eq!(
        batched(text, Language::Kotlin, fixes),
        "import java.util.Objects\n\nfun f() = Objects.hash()\n"
    );
}

/// Two edits that need types of one name can't both import theirs: the first
/// is made, and the other waits for the next listing, which spells it in full.
#[test]
fn a_batch_leaves_out_the_edit_whose_import_clashes() {
    let class = "class A { int a() { return 0; } int b() { return 1; } }";
    let (db, file) = TestDb::single_java(class);
    let fixes = [
        replace(class, "return 0;", "return Helper.a();", "p.Helper"),
        replace(class, "return 1;", "return Helper.b();", "q.Helper"),
    ];
    let tx = compute_code_action(
        db.db(),
        file,
        &CodeActionData::FixAll {
            fixes: fixes.to_vec(),
        },
        &FormatOptions::default(),
    )
    .unwrap();
    assert_eq!(
        apply(class, &tx.file_edits[0].edits),
        "import p.Helper;\n\n\
         class A { int a() { return Helper.a(); } int b() { return 1; } }"
    );

    // An import that stays, and one the batch adds for another diagnostic.
    let bound = format!("import p.Helper;\n{class}");
    let (db, file) = TestDb::single_java(&bound);
    let clash = replace(&bound, "return 1;", "return Helper.b();", "q.Helper");
    assert!(matches!(
        compute_code_action(
            db.db(),
            file,
            &CodeActionData::FixAll { fixes: vec![clash] },
            &FormatOptions::default()
        ),
        Err(TransactionError::StaleContent(_))
    ));
    let (db, file) = TestDb::single_java(class);
    let fixes = [
        CodeActionData::AddImport {
            fqn: "p.Helper".into(),
        },
        replace(class, "return 1;", "return Helper.b();", "q.Helper"),
    ];
    let tx = compute_code_action(
        db.db(),
        file,
        &CodeActionData::FixAll {
            fixes: fixes.to_vec(),
        },
        &FormatOptions::default(),
    )
    .unwrap();
    assert_eq!(
        apply(class, &tx.file_edits[0].edits),
        format!("import p.Helper;\n\n{class}")
    );
}

/// Replaces an unresolved name with a call of `p.Helper`.
struct HelperProvider;

impl CodeActionProvider for HelperProvider {
    fn handles_diagnostic_code_action(&self, data: &CodeActionData) -> bool {
        matches!(data, CodeActionData::ReplaceText { .. })
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnresolvedName]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("helper-test")
    }

    fn offer(
        &self,
        _: &mut CodeActionContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
        let data = CodeActionData::ReplaceText {
            start: diagnostic.range.start().into(),
            end: diagnostic.range.end().into(),
            text: "Helper.v()".into(),
            import: Some("p.Helper".into()),
        };
        vec![("Call Helper".to_owned(), data)]
    }
}

/// REQ-9802: a pass that removes unused imports and needs one of them ends
/// with every name resolved.
#[test]
fn fixpoint_keeps_an_unused_import_that_a_replacement_needs() {
    let remove = CodeActionRegistry::default()
        .providers()
        .iter()
        .copied()
        .find(|provider| provider.codes().contains(&DiagnosticKind::UnusedImport))
        .expect("remove import provider");
    let registry = CodeActionRegistry::new(Box::leak(Box::new([remove, &HelperProvider])));
    let class = "class A { int x = missing; }\n";
    for import in ["import p.*;\n", "import p.Helper;\n"] {
        let mut db = TestDb::new();
        db.add_file_at(
            "/ws/src/p/Helper.java",
            "package p; public class Helper { public static int v() { return 1; } }\n",
            Language::Java,
        );
        db.add_file_at(
            "/ws/src/q/Other.java",
            "package q; public class Other {}\n",
            Language::Java,
        );
        let text = format!("{import}import q.Other;\n{class}");
        let (_, file) = db.add_file_at("/ws/src/A.java", &text, Language::Java);
        db.seal_workspace();
        let targets = [FixpointTarget {
            views: vec![file],
            format: FormatOptions::default(),
        }];
        let mut draft: Option<AnalysisDraft> = None;
        let result = registry.run_fixpoint(
            db.db(),
            &mut draft,
            &targets,
            &FixpointOptions::default(),
            |db, file| {
                let source = db.lookup_file(file).unwrap();
                let level = AvailabilityLevel::FullSemantic;
                let report = vlie_analysis::compute_file_diagnostics(db, source, level);
                let level = |d: &Diagnostic| vlie_salsa::diagnostic_level(db, file, d.kind);
                AnalyzedDiagnostics {
                    diagnostics: report
                        .diagnostics
                        .iter()
                        .map(|d| (d.clone(), level(d)))
                        .collect(),
                    partial: report.partial,
                }
            },
        );
        let texts: Vec<&str> = result
            .changed_files
            .iter()
            .map(|file| &*file.final_text)
            .collect();
        assert_eq!(
            texts,
            [format!("{import}class A {{ int x = Helper.v(); }}\n")]
        );
        assert_eq!(result.rounds, 1);
    }
}
