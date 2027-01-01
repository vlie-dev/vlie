// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{AvailabilityLevel, TestDb};

use super::*;
use crate::fixes::QuickFixContext;

fn analyze_full(db: &VlieDatabase, file_id: FileId) -> AnalyzedDiagnostics {
    let Some(sf) = db.lookup_file(file_id) else {
        return AnalyzedDiagnostics::default();
    };
    let report = vlie_analysis::compute_file_diagnostics(db, sf, AvailabilityLevel::FullSemantic);
    let origin = vlie_salsa::source_origin(db, file_id);
    let diagnostics = report
        .diagnostics
        .iter()
        .filter_map(|d| {
            let base = vlie_salsa::diagnostic_level(db, file_id, d.kind);
            let sev = match vlie_salsa::diagnostics_config_for_file(db, file_id) {
                Some(cfg) => cfg.resolve(db, d.kind, base, origin),
                None => origin.unconfigured_level(d.kind, base),
            }?;
            Some((d.clone(), sev))
        })
        .collect();
    AnalyzedDiagnostics {
        diagnostics,
        partial: report.partial,
    }
}

/// Two synthetic overlapping ReplaceText fixes at the same statement:
/// pass 1 applies the first in source order and defers the second;
/// pass 2 applies the second; pass 3 changes nothing (fixpoint).
struct OverlappingProvider;

impl FixProvider for OverlappingProvider {
    fn handles_quick_fix(&self, data: &FixData) -> bool {
        matches!(data, FixData::ReplaceText { .. })
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnresolvedName]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("overlap-test")
    }

    fn offer(
        &self,
        context: &mut QuickFixContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, FixData)> {
        let (db, file) = context.file();
        let text = file.content(db);
        let Some(stmt_start) = text.find("int x = ") else {
            return Vec::new();
        };
        let Some(stmt_len) = text[stmt_start..].find(';') else {
            return Vec::new();
        };
        let stmt_end = stmt_start + stmt_len + 1;
        let name = diagnostic.args.first().map(SmolStr::as_str).unwrap_or("");
        let replaced = text[stmt_start..stmt_end].replacen(name, "1", 1);
        vec![(
            format!("Replace {name}"),
            FixData::ReplaceText {
                start: stmt_start as u32,
                end: stmt_end as u32,
                text: SmolStr::new(replaced),
                import: None,
            },
        )]
    }
}

#[test]
fn fixpoint_defers_overlapping_edits_and_converges() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_file_at(
        "/ws/src/A.java",
        "class A {\n    void f() {\n        int x = a\n            + b;\n    }\n}\n",
        Language::Java,
    );
    db.seal_workspace();

    static REGISTRY: &[&dyn FixProvider] = &[&OverlappingProvider];
    let targets = [FixpointTarget {
        views: vec![file_id],
        format: FormatOptions::default(),
    }];
    let result = run_fixpoint_with(
        REGISTRY,
        db.db_mut(),
        &targets,
        &FixpointOptions::default(),
        analyze_full,
    );
    assert_eq!(result.rounds, 2, "expected 2 passes to resolve overlap");
    assert_eq!(result.fixed_count, 2);
    assert_eq!(result.changed_files.len(), 1);
    assert_eq!(
        result.changed_files[0].final_text.as_ref(),
        "class A {\n    void f() {\n        int x = 1\n            + 1;\n    }\n}\n"
    );

    // Second run changes nothing (REQ-8882).
    let second = run_fixpoint_with(
        REGISTRY,
        db.db_mut(),
        &targets,
        &FixpointOptions::default(),
        analyze_full,
    );
    assert_eq!(second.rounds, 0);
    assert_eq!(second.fixed_count, 0);
    assert!(second.changed_files.is_empty());
}

/// Conflicting import-bearing ReplaceText fixes must admit both site edit and
/// import as one atomic unit: a deferred second replacement must not leak its
/// import into pass 1.
struct ConflictingImportReplaceProvider;

impl FixProvider for ConflictingImportReplaceProvider {
    fn handles_quick_fix(&self, data: &FixData) -> bool {
        matches!(data, FixData::ReplaceText { .. })
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnresolvedName]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("import-replace-test")
    }

    fn offer(
        &self,
        context: &mut QuickFixContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, FixData)> {
        let (db, file) = context.file();
        let text = file.content(db);
        let Some(stmt_start) = text.find("int x = ") else {
            return Vec::new();
        };
        let Some(stmt_len) = text[stmt_start..].find(';') else {
            return Vec::new();
        };
        let stmt_end = stmt_start + stmt_len + 1;
        let name = diagnostic.args.first().map(SmolStr::as_str).unwrap_or("");
        let (replacement_expr, import_fqn) = if name == "a" {
            ("HelperA.v()", "p.HelperA")
        } else {
            ("HelperB.v()", "p.HelperB")
        };
        let replaced = text[stmt_start..stmt_end].replacen(name, replacement_expr, 1);
        vec![(
            format!("Replace {name}"),
            FixData::ReplaceText {
                start: stmt_start as u32,
                end: stmt_end as u32,
                text: SmolStr::new(replaced),
                import: Some(SmolStr::new_static(import_fqn)),
            },
        )]
    }
}

#[test]
fn fixpoint_admits_import_bearing_replacement_as_atomic_unit() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/ws/src/p/HelperA.java",
        "package p; public class HelperA { public static int v() { return 1; } }\n",
        Language::Java,
    );
    db.add_file_at(
        "/ws/src/p/HelperB.java",
        "package p; public class HelperB { public static int v() { return 2; } }\n",
        Language::Java,
    );
    let (_, file_id) = db.add_file_at(
        "/ws/src/A.java",
        "class A {\n    void f() {\n        int x = a\n            + b;\n    }\n}\n",
        Language::Java,
    );
    db.seal_workspace();

    static REGISTRY: &[&dyn FixProvider] = &[&ConflictingImportReplaceProvider];
    let targets = [FixpointTarget {
        views: vec![file_id],
        format: FormatOptions::default(),
    }];
    // Cap at 1 round: only `a` is accepted, so `p.HelperB` MUST NOT be imported.
    let one_round = run_fixpoint_with(
        REGISTRY,
        db.db_mut(),
        &targets,
        &FixpointOptions { max_rounds: 1 },
        analyze_full,
    );
    assert_eq!(one_round.rounds, 1);
    assert_eq!(one_round.changed_files.len(), 1);
    let after_round_1 = one_round.changed_files[0].final_text.as_ref();
    assert!(
        after_round_1.contains("import p.HelperA;"),
        "accepted replacement must include its import:\n{after_round_1}"
    );
    assert!(
        !after_round_1.contains("import p.HelperB;"),
        "deferred overlapping replacement must not leak its import:\n{after_round_1}"
    );

    // Next round applies `b` and adds `p.HelperB`.
    let round_2 = run_fixpoint_with(
        REGISTRY,
        db.db_mut(),
        &targets,
        &FixpointOptions::default(),
        analyze_full,
    );
    assert_eq!(round_2.rounds, 1);
    let after_round_2 = round_2.changed_files[0].final_text.as_ref();
    assert!(after_round_2.contains("import p.HelperA;"));
    assert!(after_round_2.contains("import p.HelperB;"));
}

/// A fix that edits text without resolving its diagnostic must count 0
/// resolved diagnostics (REQ-8883).
struct NoopSemanticFixProvider;

impl FixProvider for NoopSemanticFixProvider {
    fn handles_quick_fix(&self, data: &FixData) -> bool {
        matches!(data, FixData::ReplaceText { .. })
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnusedImport]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("noop-comment")
    }

    fn offer(
        &self,
        context: &mut QuickFixContext<'_>,
        _diagnostic: &Diagnostic,
    ) -> Vec<(String, FixData)> {
        let (db, file) = context.file();
        let text = file.content(db);
        if text.contains("/*touched*/") {
            return Vec::new();
        }
        let pos = text.find("class A").unwrap_or(0) as u32;
        vec![(
            "Touch comment".to_owned(),
            FixData::ReplaceText {
                start: pos,
                end: pos + "class A".len() as u32,
                text: SmolStr::new_static("/*touched*/ class A"),
                import: None,
            },
        )]
    }
}

#[test]
fn fixpoint_counts_only_resolved_diagnostics() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/ws/src/p/Unused.java",
        "package p; public class Unused {}\n",
        Language::Java,
    );
    let (_, file_id) = db.add_file_at(
        "/ws/src/A.java",
        "import p.Unused;\nclass A {}\n",
        Language::Java,
    );
    db.seal_workspace();

    static REGISTRY: &[&dyn FixProvider] = &[&NoopSemanticFixProvider];
    let targets = [FixpointTarget {
        views: vec![file_id],
        format: FormatOptions::default(),
    }];
    let result = run_fixpoint_with(
        REGISTRY,
        db.db_mut(),
        &targets,
        &FixpointOptions::default(),
        analyze_full,
    );
    assert_eq!(result.rounds, 1);
    assert_eq!(result.changed_files.len(), 1);
    assert_eq!(
        result.fixed_count, 0,
        "surviving unused import must not be counted as fixed"
    );
}

struct ErrorIntroducingProvider;

impl FixProvider for ErrorIntroducingProvider {
    fn handles_quick_fix(&self, data: &FixData) -> bool {
        matches!(data, FixData::ReplaceText { .. })
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnresolvedName]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("bad-fix")
    }

    fn offer(
        &self,
        _: &mut QuickFixContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, FixData)> {
        vec![(
            "Broken replacement".to_owned(),
            FixData::ReplaceText {
                start: diagnostic.range.start().into(),
                end: diagnostic.range.end().into(),
                text: SmolStr::new_static("stillMissing"),
                import: None,
            },
        )]
    }
}

#[test]
fn fixpoint_drops_pass_that_introduces_an_error() {
    let mut db = TestDb::new();
    let original = "class A { void f() { int x = missing; } }\n";
    let (_, file_id) = db.add_file_at("/ws/src/A.java", original, Language::Java);
    db.seal_workspace();

    static REGISTRY: &[&dyn FixProvider] = &[&ErrorIntroducingProvider];
    let targets = [FixpointTarget {
        views: vec![file_id],
        format: FormatOptions::default(),
    }];
    let result = run_fixpoint_with(
        REGISTRY,
        db.db_mut(),
        &targets,
        &FixpointOptions::default(),
        analyze_full,
    );
    assert_eq!(result.rounds, 0);
    assert_eq!(result.fixed_count, 0);
    assert!(result.changed_files.is_empty());
    assert_eq!(
        db.db()
            .lookup_file(file_id)
            .unwrap()
            .content(db.db())
            .as_ref(),
        original
    );
}

#[test]
fn fixpoint_skips_syntax_error_and_generated_files() {
    let mut db = TestDb::new();
    let (_, broken_id) = db.add_file_at(
        "/ws/src/Broken.java",
        "import p.Unused;\nclass Broken {\n",
        Language::Java,
    );
    let (_, gen_id) = db.add_file_at(
        "/ws/target/generated-sources/Gen.java",
        "import p.Unused;\nclass Gen {}\n",
        Language::Java,
    );
    db.seal_workspace();

    let targets = [
        FixpointTarget {
            views: vec![broken_id],
            format: FormatOptions::default(),
        },
        FixpointTarget {
            views: vec![gen_id],
            format: FormatOptions::default(),
        },
    ];
    let result = run_fixpoint(
        db.db_mut(),
        &targets,
        &FixpointOptions::default(),
        analyze_full,
    );
    assert!(result.changed_files.is_empty());
    assert_eq!(result.fixed_count, 0);
}

/// REQ-3418: a syntax warning that a language feature makes an error stops
/// the fixes of the file whose compilation enables the feature, and of no
/// other.
#[test]
fn fixpoint_skips_a_syntax_warning_the_language_version_makes_an_error() {
    use std::collections::BTreeMap;
    use vlie_core::{KotlinFeatures, TargetVersions};

    let mut db = TestDb::new();
    db.add_file_at(
        "/ws/src/p.kt",
        "package p\n\nclass Unused\n",
        Language::Kotlin,
    );
    let source = "import p.Unused\n\nfun f() {\n    var x = 1\n    (x) = 2\n    println(x)\n}\n";
    let (_, plain_id) = db.add_file_at("/ws/src/plain.kt", source, Language::Kotlin);
    let (_, strict_id) = db.add_file_at("/ws/src/strict.kt", source, Language::Kotlin);
    db.seal_workspace();
    let strict = TargetVersions {
        kotlin_features: KotlinFeatures::default()
            .with("ForbidParenthesizedLhsInAssignments", true),
        ..TargetVersions::default()
    };
    let versions = vlie_salsa::LanguageVersions::new(
        db.db(),
        BTreeMap::from([(strict_id, strict)]),
        TargetVersions::default(),
    );
    db.db_mut().set_language_versions(versions);

    let targets = [plain_id, strict_id].map(|view| FixpointTarget {
        views: vec![view],
        format: FormatOptions::default(),
    });
    let result = run_fixpoint(
        db.db_mut(),
        &targets,
        &FixpointOptions::default(),
        analyze_full,
    );
    let changed: Vec<FileId> = result.changed_files.iter().map(|f| f.file).collect();
    assert_eq!(changed, [plain_id]);
}

#[test]
fn fixpoint_skips_initial_and_newly_partial_files() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/ws/src/p/Unused.java",
        "package p; public class Unused {}\n",
        Language::Java,
    );
    let orig_a = "import p.Unused;\nclass A {}\n";
    let orig_b = "import p.Unused;\nclass B {}\n";
    let (_, a_id) = db.add_file_at("/ws/src/A.java", orig_a, Language::Java);
    let (_, b_id) = db.add_file_at("/ws/src/B.java", orig_b, Language::Java);
    db.seal_workspace();

    let b_calls = Cell::new(0usize);
    let targets = [
        FixpointTarget {
            views: vec![a_id],
            format: FormatOptions::default(),
        },
        FixpointTarget {
            views: vec![b_id],
            format: FormatOptions::default(),
        },
    ];
    let result = run_fixpoint(
        db.db_mut(),
        &targets,
        &FixpointOptions::default(),
        |db, id| {
            // A is initially partial; B becomes partial on re-analysis.
            if id == a_id {
                return AnalyzedDiagnostics {
                    diagnostics: Vec::new(),
                    partial: true,
                };
            }
            if id == b_id {
                let n = b_calls.get();
                b_calls.set(n + 1);
                if n >= 1 {
                    return AnalyzedDiagnostics {
                        diagnostics: Vec::new(),
                        partial: true,
                    };
                }
            }
            analyze_full(db, id)
        },
    );
    assert!(result.changed_files.is_empty());
    assert_eq!(
        db.db().lookup_file(a_id).unwrap().content(db.db()).as_ref(),
        orig_a
    );
    assert_eq!(
        db.db().lookup_file(b_id).unwrap().content(db.db()).as_ref(),
        orig_b
    );
}

#[test]
fn fixpoint_respects_max_rounds_cap_and_zero_rounds() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_file_at(
        "/ws/src/A.java",
        "class A {\n    void f() {\n        int x = a\n            + b;\n    }\n}\n",
        Language::Java,
    );
    db.seal_workspace();

    static REGISTRY: &[&dyn FixProvider] = &[&OverlappingProvider];
    let targets = [FixpointTarget {
        views: vec![file_id],
        format: FormatOptions::default(),
    }];

    // max_rounds = 0 does nothing.
    let zero = run_fixpoint_with(
        REGISTRY,
        db.db_mut(),
        &targets,
        &FixpointOptions { max_rounds: 0 },
        analyze_full,
    );
    assert_eq!(zero.rounds, 0);
    assert!(zero.changed_files.is_empty());

    // max_rounds = 1 stops after resolving only the first overlapping fix.
    let one = run_fixpoint_with(
        REGISTRY,
        db.db_mut(),
        &targets,
        &FixpointOptions { max_rounds: 1 },
        analyze_full,
    );
    assert_eq!(one.rounds, 1);
    assert_eq!(one.fixed_count, 1);
    assert_eq!(
        one.changed_files[0].final_text.as_ref(),
        "class A {\n    void f() {\n        int x = 1\n            + b;\n    }\n}\n"
    );
}

#[test]
fn fixpoint_validates_multiple_views_independently() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/ws/src/p/Unused.java",
        "package p; public class Unused {}\n",
        Language::Java,
    );
    let orig = "import p.Unused;\nclass A {}\n";
    let (_, view0) = db.add_file_at("/ws/src/A.java", orig, Language::Java);
    let (_, view1) = db.add_file_at("/ws/src/A_view1.java", orig, Language::Java);
    db.seal_workspace();

    // Simulate two views of one logical file: view 0 already had a synthetic
    // error, while view 1 only acquires that error after the pass runs.
    // Independent per-view validation must detect the new error in view 1 and
    // roll back the file.
    let err_diag = Diagnostic::new(
        DiagnosticKind::UnresolvedName,
        TextRange::new(TextSize::from(0), TextSize::from(1)),
    );
    let targets = [FixpointTarget {
        views: vec![view0, view1],
        format: FormatOptions::default(),
    }];
    let result = run_fixpoint(
        db.db_mut(),
        &targets,
        &FixpointOptions::default(),
        |db, id| {
            let mut analyzed = analyze_full(db, id);
            let edited = !db
                .lookup_file(id)
                .unwrap()
                .content(db)
                .contains("import p.Unused;");
            if id == view0 || (id == view1 && edited) {
                analyzed
                    .diagnostics
                    .push((err_diag.clone(), Severity::Error));
            }
            analyzed
        },
    );
    assert!(
        result.changed_files.is_empty(),
        "new error in view 1 must not be masked by pre-existing error in view 0"
    );
    assert_eq!(
        db.db()
            .lookup_file(view0)
            .unwrap()
            .content(db.db())
            .as_ref(),
        orig
    );
    assert_eq!(
        db.db()
            .lookup_file(view1)
            .unwrap()
            .content(db.db())
            .as_ref(),
        orig
    );
}

#[test]
fn fixpoint_revalidates_after_cross_file_rollback_and_refreshes_other_files() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/ws/src/p/Unused.java",
        "package p; public class Unused {}\n",
        Language::Java,
    );
    let orig_a = "import p.Unused;\nclass A {}\n";
    let orig_b = "import p.Unused;\nclass B {}\n";
    let (_, a_id) = db.add_file_at("/ws/src/A.java", orig_a, Language::Java);
    let (_, b_id) = db.add_file_at("/ws/src/B.java", orig_b, Language::Java);
    db.seal_workspace();

    // Simulate a cross-file dependency:
    // - Both A and B have fixes in pass 1.
    // - B always fails validation and rolls back.
    // - A is valid while B is edited, but acquires an error once B rolls back.
    // Consistent rollback revalidation must catch A's new error and roll A back too.
    let err_diag = Diagnostic::new(
        DiagnosticKind::UnresolvedName,
        TextRange::new(TextSize::from(0), TextSize::from(1)),
    );
    let targets = [
        FixpointTarget {
            views: vec![a_id],
            format: FormatOptions::default(),
        },
        FixpointTarget {
            views: vec![b_id],
            format: FormatOptions::default(),
        },
    ];
    let result = run_fixpoint(
        db.db_mut(),
        &targets,
        &FixpointOptions::default(),
        |db, id| {
            let mut analyzed = analyze_full(db, id);
            let a_edited = !db
                .lookup_file(a_id)
                .unwrap()
                .content(db)
                .contains("import p.Unused;");
            let b_edited = !db
                .lookup_file(b_id)
                .unwrap()
                .content(db)
                .contains("import p.Unused;");
            if id == b_id && b_edited {
                analyzed
                    .diagnostics
                    .push((err_diag.clone(), Severity::Error));
            }
            if id == a_id && a_edited && !b_edited {
                analyzed
                    .diagnostics
                    .push((err_diag.clone(), Severity::Error));
            }
            analyzed
        },
    );
    assert!(
        result.changed_files.is_empty(),
        "A must be re-validated and rolled back after B rolls back"
    );
    assert_eq!(
        db.db().lookup_file(a_id).unwrap().content(db.db()).as_ref(),
        orig_a
    );
    assert_eq!(
        db.db().lookup_file(b_id).unwrap().content(db.db()).as_ref(),
        orig_b
    );
}

/// The transaction of a Fix all over `fixes` in the Java file `text`, applied.
fn fixed_all(text: &str, fixes: Vec<FixData>) -> String {
    let (db, file) = TestDb::single_java(text);
    let data = FixData::FixAll { fixes };
    let tx = crate::fixes::compute_fix(db.db(), file, &data, &FormatOptions::default()).unwrap();
    apply(text, &tx.file_edits[0].edits)
}

fn replace(text: &str, old: &str, new: &str, import: Option<&str>) -> FixData {
    let start = text.find(old).unwrap() as u32;
    FixData::ReplaceText {
        start,
        end: start + old.len() as u32,
        text: new.into(),
        import: import.map(SmolStr::new),
    }
}

/// REQ-9932: a member that can't be applied leaves the others to Fix all.
#[test]
fn fix_all_applies_the_members_beside_one_that_breaks_the_syntax() {
    let text = "class A { int a() { return 0; } int b() { return 1; } }";
    let fixes = vec![
        replace(text, "return 0;", "return (;", None),
        replace(text, "return 1;", "return 2;", None),
    ];
    assert_eq!(
        fixed_all(text, fixes),
        "class A { int a() { return 0; } int b() { return 2; } }"
    );
}

/// A batch adds the import a rewrite needs exactly when the rewrite alone
/// does.
#[test]
fn fix_all_adds_no_import_that_an_on_demand_import_makes_needless() {
    let text = "import java.util.*;\nclass A { int f() { return 0; } }";
    let call = "return Objects.hash();";
    let fix = replace(text, "return 0;", call, Some("java.util.Objects"));
    assert_eq!(
        fixed_all(text, vec![fix]),
        "import java.util.*;\nclass A { int f() { return Objects.hash(); } }"
    );
}

/// A file's analysis is repeated only for a workspace that changed since: not
/// for the file checked after the rollback, and not after the last pass.
#[test]
fn fixpoint_analyzes_no_state_twice() {
    for (rollback, expected) in [(true, [2, 2]), (false, [2, 1])] {
        let mut db = TestDb::new();
        db.add_file_at(
            "/ws/src/p/Unused.java",
            "package p; public class Unused {}\n",
            Language::Java,
        );
        let fixable = "import p.Unused;\nclass A {}\n";
        let other = if rollback { fixable } else { "class A {}\n" };
        let (_, a_id) = db.add_file_at("/ws/src/a/A.java", fixable, Language::Java);
        let (_, b_id) = db.add_file_at("/ws/src/b/B.java", other, Language::Java);
        db.seal_workspace();
        let targets = [a_id, b_id].map(|view| FixpointTarget {
            views: vec![view],
            format: FormatOptions::default(),
        });
        let calls = Cell::new([0usize; 2]);
        let result = run_fixpoint(
            db.db_mut(),
            &targets,
            &FixpointOptions { max_rounds: 1 },
            |db, id| {
                let mut count = calls.get();
                count[usize::from(id == b_id)] += 1;
                calls.set(count);
                let mut analyzed = analyze_full(db, id);
                if rollback && id == a_id && count[0] > 1 {
                    let start = TextRange::up_to(TextSize::from(1));
                    let error = Diagnostic::new(DiagnosticKind::UnresolvedName, start);
                    analyzed.diagnostics.push((error, Severity::Error));
                }
                analyzed
            },
        );
        assert_eq!(result.changed_files.len(), 1, "rollback: {rollback}");
        assert_eq!(calls.get(), expected, "rollback: {rollback}");
    }
}
