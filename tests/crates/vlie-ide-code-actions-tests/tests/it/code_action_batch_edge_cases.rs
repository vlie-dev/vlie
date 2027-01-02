// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edge-case unit tests for `code_actions/batch.rs`: availability gating,
//! invalid targets, multi-view deduplication, Kotlin multi-round fixpoint,
//! syntax-error rollback, cross-file target refresh, simple-name import
//! deduplication, and import-block overlap filtering.

use std::collections::BTreeMap;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::{FileId, KotlinFeatures, Language, TargetVersions};
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_formatter::FormatOptions;
use vlie_ide_code_actions::code_actions::*;
use vlie_ide_edit::transaction::apply;
use vlie_salsa::{AnalysisDraft, AvailabilityLevel, TestDb, VlieDatabase};

fn unused_import_in(
    text: &str,
    stmt: &str,
    kind: DiagnosticKind,
) -> Option<(Diagnostic, Severity)> {
    let start = text.find(stmt)?;
    let range = TextRange::at(TextSize::from(start as u32), TextSize::of(stmt));
    Some((
        Diagnostic::with_args(kind, range, [SmolStr::new(stmt)]),
        Severity::Warning,
    ))
}

#[test]
fn fixpoint_returns_empty_when_availability_is_not_semantic() {
    for level in [AvailabilityLevel::Lexical, AvailabilityLevel::FullyParsed] {
        let mut db = TestDb::at_availability(level);
        let (_, file_id) = db.add_java("import p.Unused;\nclass A {}\n");

        let targets = [FixpointTarget {
            views: vec![file_id],
            format: FormatOptions::default(),
        }];
        let mut draft: Option<AnalysisDraft> = None;
        let mut analyzer_calls = 0usize;
        let result = run_fixpoint(
            db.db(),
            &mut draft,
            &targets,
            &FixpointOptions::default(),
            |_, _| {
                analyzer_calls += 1;
                AnalyzedDiagnostics::default()
            },
        );
        assert_eq!(result, FixpointResult::default());
        assert!(draft.is_none());
        assert_eq!(analyzer_calls, 0);
    }
}

#[test]
fn fixpoint_skips_empty_views_and_unknown_file_ids() {
    let mut db = TestDb::new();
    db.add_java("class A {}\n");
    db.seal_workspace();

    let targets = [
        FixpointTarget {
            views: Vec::new(),
            format: FormatOptions::default(),
        },
        FixpointTarget {
            views: vec![FileId::new(9999)],
            format: FormatOptions::default(),
        },
    ];
    let mut draft: Option<AnalysisDraft> = None;
    let mut analyzer_calls = 0usize;
    let result = run_fixpoint(
        db.db(),
        &mut draft,
        &targets,
        &FixpointOptions::default(),
        |_, _| {
            analyzer_calls += 1;
            AnalyzedDiagnostics::default()
        },
    );
    assert_eq!(result, FixpointResult::default());
    assert!(draft.is_none());
    assert_eq!(analyzer_calls, 0);
}

#[test]
fn fixpoint_deduplicates_resolved_count_across_multiple_views() {
    let mut db = TestDb::new();
    let source = "import p.Unused;\nclass A {}\n";
    let (_, view_one) = db.add_file_at("/ws/src/main/A.java", source, Language::Java);
    let (_, view_two) = db.add_file_at("/ws/src/test/A.java", source, Language::Java);
    db.seal_workspace();

    let targets = [FixpointTarget {
        views: vec![view_one, view_two],
        format: FormatOptions::default(),
    }];
    let mut draft: Option<AnalysisDraft> = None;
    let result = run_fixpoint(
        db.db(),
        &mut draft,
        &targets,
        &FixpointOptions::default(),
        |db, file_id| {
            let text = db.lookup_file(file_id).unwrap().content(db);
            let diagnostics =
                unused_import_in(text, "import p.Unused;", DiagnosticKind::UnusedImport)
                    .into_iter()
                    .collect();
            AnalyzedDiagnostics {
                diagnostics,
                partial: false,
            }
        },
    );

    assert_eq!(result.rounds, 1);
    assert_eq!(result.changed_files.len(), 1);
    assert_eq!(result.changed_files[0].file, view_one);
    assert_eq!(result.changed_files[0].final_text.as_ref(), "class A {}\n");
    assert_eq!(
        result.fixed_count, 1,
        "identical diagnostics across two views of one target must count once"
    );
    let draft = draft.expect("draft should hold overlays for both views");
    for view_id in [view_one, view_two] {
        let content = draft
            .lookup_file(view_id)
            .unwrap()
            .content(draft.database());
        assert_eq!(content.as_ref(), "class A {}\n");
    }
}

/// Overlapping `ReplaceText` provider for Kotlin that repairs one unresolved
/// identifier per pass across the same `val x = ...` line.
struct KotlinOverlappingProvider;

impl CodeActionProvider for KotlinOverlappingProvider {
    fn handles_diagnostic_code_action(&self, data: &CodeActionData) -> bool {
        matches!(data, CodeActionData::ReplaceText { .. })
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KUnresolvedReference]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Kotlin]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("kotlin-overlap-fix")
    }

    fn offer(
        &self,
        context: &mut CodeActionContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
        let (db, file) = context.file();
        let text = file.content(db);
        let name = diagnostic.args.first().map(SmolStr::as_str).unwrap_or("");
        let (needle, replacement) = if name == "first" {
            ("first + ", "1 + ")
        } else {
            (" + second", " + 2")
        };
        let Some(start) = text.find(needle) else {
            return Vec::new();
        };
        let end = start + needle.len();
        vec![(
            format!("Replace {name}"),
            CodeActionData::ReplaceText {
                start: start as u32,
                end: end as u32,
                text: SmolStr::new(replacement),
                import: None,
            },
        )]
    }
}

#[test]
fn fixpoint_converges_over_multiple_rounds_in_kotlin() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_file_at(
        "/ws/src/A.kt",
        "fun f(): Int {\n    val x = first + second\n    return x\n}\n",
        Language::Kotlin,
    );
    db.seal_workspace();

    static REGISTRY: &[&dyn CodeActionProvider] = &[&KotlinOverlappingProvider];
    let targets = [FixpointTarget {
        views: vec![file_id],
        format: FormatOptions::default(),
    }];
    let mut draft: Option<AnalysisDraft> = None;
    let result = CodeActionRegistry::new(REGISTRY).run_fixpoint(
        db.db(),
        &mut draft,
        &targets,
        &FixpointOptions::default(),
        |db, id| {
            let text = db.lookup_file(id).unwrap().content(db);
            let mut diagnostics = Vec::new();
            for name in ["first", "second"] {
                if let Some(start) = text.find(name) {
                    let range = TextRange::at(TextSize::from(start as u32), TextSize::of(name));
                    diagnostics.push((
                        Diagnostic::with_args(
                            DiagnosticKind::KUnresolvedReference,
                            range,
                            [SmolStr::new(name)],
                        ),
                        Severity::Error,
                    ));
                }
            }
            AnalyzedDiagnostics {
                diagnostics,
                partial: false,
            }
        },
    );

    assert_eq!(result.rounds, 2);
    assert_eq!(result.changed_files.len(), 1);
    assert_eq!(result.fixed_count, 2);
    assert!(
        result.changed_files[0].final_text.contains("val x = 1 + 2"),
        "{}",
        result.changed_files[0].final_text
    );
}

/// Replaces `x = 2` with `(x) = 2`, which parses cleanly in raw CST validation
/// but triggers a feature-gated Kotlin syntax error under
/// `ForbidParenthesizedLhsInAssignments`.
struct SyntaxErrorIntroducingProvider;

impl CodeActionProvider for SyntaxErrorIntroducingProvider {
    fn handles_diagnostic_code_action(&self, data: &CodeActionData) -> bool {
        matches!(data, CodeActionData::ReplaceText { .. })
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KUnusedImport]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Kotlin]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("bad-syntax-fix")
    }

    fn offer(
        &self,
        context: &mut CodeActionContext<'_>,
        _diagnostic: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
        let (db, file) = context.file();
        let text = file.content(db);
        let Some(start) = text.find("x = 2") else {
            return Vec::new();
        };
        vec![(
            "Wrap assignment target".to_owned(),
            CodeActionData::ReplaceText {
                start: start as u32,
                end: (start + "x = 2".len()) as u32,
                text: SmolStr::new("(x) = 2"),
                import: None,
            },
        )]
    }
}

#[test]
fn fixpoint_rolls_back_pass_that_introduces_syntax_error() {
    let mut db = TestDb::new();
    let source = "import p.Unused\n\nfun f() {\n    var x = 1\n    x = 2\n    println(x)\n}\n";
    let (_, file_id) = db.add_file_at("/ws/src/Strict.kt", source, Language::Kotlin);
    db.seal_workspace();

    let strict = TargetVersions {
        kotlin_features: KotlinFeatures::default()
            .with("ForbidParenthesizedLhsInAssignments", true),
        ..TargetVersions::default()
    };
    let versions = vlie_salsa::LanguageVersions::new(
        db.db(),
        BTreeMap::from([(file_id, strict)]),
        TargetVersions::default(),
    );
    db.db_mut().set_language_versions(versions);

    static REGISTRY: &[&dyn CodeActionProvider] = &[&SyntaxErrorIntroducingProvider];
    let targets = [FixpointTarget {
        views: vec![file_id],
        format: FormatOptions::default(),
    }];
    let mut draft: Option<AnalysisDraft> = None;
    let result = CodeActionRegistry::new(REGISTRY).run_fixpoint(
        db.db(),
        &mut draft,
        &targets,
        &FixpointOptions::default(),
        |db, id| {
            let text = db.lookup_file(id).unwrap().content(db);
            let diagnostics =
                unused_import_in(text, "import p.Unused", DiagnosticKind::KUnusedImport)
                    .into_iter()
                    .collect();
            AnalyzedDiagnostics {
                diagnostics,
                partial: false,
            }
        },
    );

    assert_eq!(result.rounds, 0);
    assert!(result.changed_files.is_empty());
    assert_eq!(result.fixed_count, 0);
    let draft = draft.expect("trial pass created a draft before rolling back");
    assert_eq!(
        draft
            .lookup_file(file_id)
            .unwrap()
            .content(draft.database())
            .as_ref(),
        source
    );
}

#[test]
fn fixpoint_refreshes_other_active_target_that_becomes_fixable_in_pass_two() {
    let mut db = TestDb::new();
    let (_, first_id) = db.add_file_at(
        "/ws/src/First.java",
        "import p.Unused;\nclass First {}\n",
        Language::Java,
    );
    let (_, second_id) = db.add_file_at(
        "/ws/src/Second.java",
        "import q.Unused;\nclass Second {}\n",
        Language::Java,
    );
    db.seal_workspace();

    let targets = [first_id, second_id].map(|id| FixpointTarget {
        views: vec![id],
        format: FormatOptions::default(),
    });
    let mut draft: Option<AnalysisDraft> = None;
    let result = run_fixpoint(
        db.db(),
        &mut draft,
        &targets,
        &FixpointOptions::default(),
        |db: &VlieDatabase, id: FileId| {
            if id == first_id {
                let text = db.lookup_file(first_id).unwrap().content(db);
                return AnalyzedDiagnostics {
                    diagnostics: unused_import_in(
                        text,
                        "import p.Unused;",
                        DiagnosticKind::UnusedImport,
                    )
                    .into_iter()
                    .collect(),
                    partial: false,
                };
            }
            // `Second.java` becomes fixable only after `First.java` is cleaned
            // up in pass 1, exercising `refresh_other_active_targets`.
            let first_text = db.lookup_file(first_id).unwrap().content(db);
            let second_text = db.lookup_file(second_id).unwrap().content(db);
            let diagnostics = if !first_text.contains("import p.Unused;") {
                unused_import_in(
                    second_text,
                    "import q.Unused;",
                    DiagnosticKind::UnusedImport,
                )
                .into_iter()
                .collect()
            } else {
                Vec::new()
            };
            AnalyzedDiagnostics {
                diagnostics,
                partial: false,
            }
        },
    );

    assert_eq!(result.rounds, 2);
    assert_eq!(result.fixed_count, 2);
    let changed_ids: Vec<FileId> = result.changed_files.iter().map(|f| f.file).collect();
    assert_eq!(changed_ids, vec![first_id, second_id]);
    assert_eq!(
        result.changed_files[0].final_text.as_ref(),
        "class First {}\n"
    );
    assert_eq!(
        result.changed_files[1].final_text.as_ref(),
        "class Second {}\n"
    );
}

#[test]
fn batch_deduplicates_two_add_import_fixes_sharing_simple_name() {
    let mut db = TestDb::new();
    let text = "class A { Box b; }\n";
    let (file, _) = db.add_java(text);
    db.seal_workspace();

    let batch = CodeActionData::FixAll {
        fixes: vec![
            CodeActionData::AddImport {
                fqn: SmolStr::new("b.Box"),
            },
            CodeActionData::AddImport {
                fqn: SmolStr::new("a.Box"),
            },
        ],
    };
    let tx = compute_code_action(db.db(), file, &batch, &FormatOptions::default()).unwrap();
    let after = apply(text, &tx.file_edits[0].edits);
    assert!(after.contains("import a.Box;"), "{after}");
    assert!(
        !after.contains("import b.Box;"),
        "second AddImport with the same simple name must be deduplicated:\n{after}"
    );
}

#[test]
fn batch_skips_add_import_conflicting_with_retained_import_and_reanalyzes_cleanly() {
    let mut db = TestDb::new();
    db.add_file_at(
        "a/Box.java",
        "package a;\npublic class Box {}\n",
        Language::Java,
    );
    db.add_file_at(
        "b/Box.java",
        "package b;\npublic class Box {}\n",
        Language::Java,
    );
    db.add_file_at(
        "c/Leaf.java",
        "package c;\npublic class Leaf {}\n",
        Language::Java,
    );
    let text = "package app;\n\nimport a.Box;\n\nclass App {\n    Box keep;\n    Leaf added;\n}\n";
    let (file, _) = db.add_file_at("app/App.java", text, Language::Java);
    db.seal_workspace();

    // `import a.Box;` is retained; a stale/raw FixAll adding `b.Box` alongside
    // `c.Leaf` must skip `b.Box` rather than emitting conflicting single imports.
    let batch = CodeActionData::FixAll {
        fixes: vec![
            CodeActionData::AddImport {
                fqn: SmolStr::new("b.Box"),
            },
            CodeActionData::AddImport {
                fqn: SmolStr::new("c.Leaf"),
            },
        ],
    };
    let tx = compute_code_action(db.db(), file, &batch, &FormatOptions::default()).unwrap();
    let after = apply(text, &tx.file_edits[0].edits);
    assert!(after.contains("import a.Box;"), "{after}");
    assert!(after.contains("import c.Leaf;"), "{after}");
    assert!(
        !after.contains("import b.Box;"),
        "conflicting AddImport must not be emitted beside retained import a.Box:\n{after}"
    );

    // Reanalyzing the edited file produces no unresolved-symbol errors.
    db.set_file_text(file, &after);
    let report =
        vlie_analysis::compute_file_diagnostics(db.db(), file, AvailabilityLevel::FullSemantic);
    assert!(
        report
            .diagnostics
            .iter()
            .all(|d| d.kind.default_severity() != Severity::Error),
        "reanalysis must stay error-free: {:?}",
        report.diagnostics
    );
}

#[test]
fn batch_drops_site_edit_overlapping_import_block_edit() {
    let mut db = TestDb::new();
    let text = "import a.Unused;\nclass A {}\n";
    let (file, _) = db.add_java(text);
    db.seal_workspace();

    let stmt_len = "import a.Unused;".len() as u32;
    let batch = CodeActionData::FixAll {
        fixes: vec![
            CodeActionData::RemoveImport {
                start: 0,
                end: stmt_len,
            },
            // Valid in isolation so `site_edits` accepts it, but overlaps the
            // import block edit so `Batch::accept` drops it.
            CodeActionData::ReplaceText {
                start: 0,
                end: stmt_len,
                text: SmolStr::new("import a.Unused; /* keep */"),
                import: None,
            },
        ],
    };
    let tx = compute_code_action(db.db(), file, &batch, &FormatOptions::default()).unwrap();
    let after = apply(text, &tx.file_edits[0].edits);
    assert_eq!(after, "class A {}\n");
}
