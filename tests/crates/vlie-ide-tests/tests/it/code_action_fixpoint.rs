// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::AnalysisDraft;
use vlie_salsa::AvailabilityLevel;
use vlie_test_mocks::{QueryRecorder, TestDb};

use vlie_core::FileId;
use vlie_diagnostics::Diagnostic;
use vlie_ide_code_actions::code_actions::*;
use vlie_ide_edit::formatting::FormatOptions;
use vlie_salsa::VlieDatabase;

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

impl CodeActionProvider for OverlappingProvider {
    fn handles_diagnostic_code_action(&self, data: &CodeActionData) -> bool {
        matches!(data, CodeActionData::ReplaceText { .. })
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnresolvedName]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("overlap-test")
    }

    fn offer(
        &self,
        context: &mut CodeActionContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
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
            CodeActionData::ReplaceText {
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
    let logs = std::sync::Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
    let recorder = QueryRecorder::new(logs.clone());
    let mut db = TestDb::with_recorder(&recorder);
    let (_, file_id) = db.add_file_at(
        "/ws/src/A.java",
        "class A {\n    void f() {\n        int x = a\n            + b;\n    }\n}\n",
        Language::Java,
    );
    db.seal_workspace();

    static REGISTRY: &[&dyn CodeActionProvider] = &[&OverlappingProvider];
    let targets = [FixpointTarget {
        views: vec![file_id],
        format: FormatOptions::default(),
    }];
    let snapshot = db.db().clone();
    let revision = salsa::plumbing::current_revision(&snapshot);
    let before = snapshot
        .lookup_file(file_id)
        .unwrap()
        .content(&snapshot)
        .clone();
    let type_queries = |events: &[String]| {
        events
            .iter()
            .filter(|event| event.contains("type_diagnostics("))
            .count()
    };
    analyze_full(db.db(), file_id);
    assert_eq!(type_queries(logs.lock().as_ref().unwrap()), 1);
    logs.lock().as_mut().unwrap().clear();
    let mut draft: Option<AnalysisDraft> = None;
    let (result, drafts) = recorder.observe_drafts(|| {
        CodeActionRegistry::new(REGISTRY).run_fixpoint(
            db.db(),
            &mut draft,
            &targets,
            &FixpointOptions::default(),
            analyze_full,
        )
    });
    assert_eq!(drafts.len(), 1, "two passes share a draft");
    assert_eq!(
        type_queries(&drafts[0]),
        2,
        "the two changed revisions execute diagnostics"
    );
    assert_eq!(
        type_queries(logs.lock().as_ref().unwrap()),
        0,
        "before-state diagnostics are warm"
    );
    assert_eq!(result.rounds, 2, "expected 2 passes to resolve overlap");
    assert_eq!(result.fixed_count, 2);
    assert_eq!(result.changed_files.len(), 1);
    assert_eq!(
        result.changed_files[0].final_text.as_ref(),
        "class A {\n    void f() {\n        int x = 1\n            + 1;\n    }\n}\n"
    );

    // Second run changes nothing (REQ-8882).
    let (second, drafts) = recorder.observe_drafts(|| {
        CodeActionRegistry::new(REGISTRY).run_fixpoint(
            db.db(),
            &mut draft,
            &targets,
            &FixpointOptions::default(),
            analyze_full,
        )
    });
    assert!(
        drafts.is_empty(),
        "the unchanged result creates no second draft"
    );
    assert_eq!(second.rounds, 0);
    assert_eq!(second.fixed_count, 0);
    assert!(second.changed_files.is_empty());
    assert_eq!(
        snapshot.lookup_file(file_id).unwrap().content(&snapshot),
        &before
    );
    assert_eq!(salsa::plumbing::current_revision(&snapshot), revision);
    assert_eq!(
        db.db().lookup_file(file_id).unwrap().content(db.db()),
        &before
    );
}

/// Conflicting import-bearing ReplaceText fixes must admit both site edit and
/// import as one atomic unit: a deferred second replacement must not leak its
/// import into pass 1.
struct ConflictingImportReplaceProvider;

impl CodeActionProvider for ConflictingImportReplaceProvider {
    fn handles_diagnostic_code_action(&self, data: &CodeActionData) -> bool {
        matches!(data, CodeActionData::ReplaceText { .. })
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnresolvedName]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("import-replace-test")
    }

    fn offer(
        &self,
        context: &mut CodeActionContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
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
            CodeActionData::ReplaceText {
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

    static REGISTRY: &[&dyn CodeActionProvider] = &[&ConflictingImportReplaceProvider];
    let targets = [FixpointTarget {
        views: vec![file_id],
        format: FormatOptions::default(),
    }];
    // Cap at 1 round: only `a` is accepted, so `p.HelperB` MUST NOT be imported.
    let mut draft: Option<AnalysisDraft> = None;
    let one_round = CodeActionRegistry::new(REGISTRY).run_fixpoint(
        db.db(),
        &mut draft,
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
    let round_2 = CodeActionRegistry::new(REGISTRY).run_fixpoint(
        db.db(),
        &mut draft,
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

impl CodeActionProvider for NoopSemanticFixProvider {
    fn handles_diagnostic_code_action(&self, data: &CodeActionData) -> bool {
        matches!(data, CodeActionData::ReplaceText { .. })
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnusedImport]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("noop-comment")
    }

    fn offer(
        &self,
        context: &mut CodeActionContext<'_>,
        _diagnostic: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
        let (db, file) = context.file();
        let text = file.content(db);
        if text.contains("/*touched*/") {
            return Vec::new();
        }
        let pos = text.find("class A").unwrap_or(0) as u32;
        vec![(
            "Touch comment".to_owned(),
            CodeActionData::ReplaceText {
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

    static REGISTRY: &[&dyn CodeActionProvider] = &[&NoopSemanticFixProvider];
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

impl CodeActionProvider for ErrorIntroducingProvider {
    fn handles_diagnostic_code_action(&self, data: &CodeActionData) -> bool {
        matches!(data, CodeActionData::ReplaceText { .. })
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnresolvedName]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("bad-fix")
    }

    fn offer(
        &self,
        _: &mut CodeActionContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
        vec![(
            "Broken replacement".to_owned(),
            CodeActionData::ReplaceText {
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

    static REGISTRY: &[&dyn CodeActionProvider] = &[&ErrorIntroducingProvider];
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
        analyze_full,
    );
    assert_eq!(result.rounds, 0);
    assert_eq!(result.fixed_count, 0);
    assert!(result.changed_files.is_empty());
    assert_eq!(
        draft
            .as_deref()
            .unwrap_or(db.db())
            .lookup_file(file_id)
            .unwrap()
            .content(draft.as_deref().unwrap_or(db.db()))
            .as_ref(),
        original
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

    static REGISTRY: &[&dyn CodeActionProvider] = &[&OverlappingProvider];
    let targets = [FixpointTarget {
        views: vec![file_id],
        format: FormatOptions::default(),
    }];

    // max_rounds = 0 does nothing.
    let mut draft: Option<AnalysisDraft> = None;
    let zero = CodeActionRegistry::new(REGISTRY).run_fixpoint(
        db.db(),
        &mut draft,
        &targets,
        &FixpointOptions { max_rounds: 0 },
        analyze_full,
    );
    assert_eq!(zero.rounds, 0);
    assert!(zero.changed_files.is_empty());

    // max_rounds = 1 stops after resolving only the first overlapping fix.
    let one = CodeActionRegistry::new(REGISTRY).run_fixpoint(
        db.db(),
        &mut draft,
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

/// Holding another handle to the workspace does not prevent drafting text,
/// and a panic drops that text without changing or cancelling the owner.
#[test]
fn a_panicking_draft_leaves_the_workspace_revision_and_text_intact() {
    let (db, file) = TestDb::single_java("class A {}");
    let id = file.file_id(db.db());
    let snapshot = db.db().clone();
    let revision = salsa::plumbing::current_revision(&snapshot);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut draft = AnalysisDraft::from_workspace(db.db());
        set_overlay(&mut draft, &[id], &std::sync::Arc::from("class B {}"));
        assert_eq!(
            draft
                .lookup_file(id)
                .unwrap()
                .content(draft.database())
                .as_ref(),
            "class B {}"
        );
        panic!("discard the draft");
    }));
    assert!(result.is_err());
    assert_eq!(
        snapshot
            .lookup_file(id)
            .unwrap()
            .content(&snapshot)
            .as_ref(),
        "class A {}"
    );
    assert_eq!(salsa::plumbing::current_revision(&snapshot), revision);
}

/// A warm file without an eligible fix never needs a trial revision.
#[test]
fn fixpoint_without_candidates_uses_the_warm_workspace_without_a_draft() {
    let logs = std::sync::Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
    let recorder = QueryRecorder::new(logs.clone());
    let mut db = TestDb::with_recorder(&recorder);
    let (_, file_id) = db.add_java("class A { int f() { return 1; } }");
    db.seal_workspace();
    let targets = [FixpointTarget {
        views: vec![file_id],
        format: FormatOptions::default(),
    }];
    let type_queries = |events: &[String]| {
        events
            .iter()
            .filter(|event| event.contains("type_diagnostics("))
            .count()
    };
    analyze_full(db.db(), file_id);
    assert_eq!(type_queries(logs.lock().as_ref().unwrap()), 1);
    logs.lock().as_mut().unwrap().clear();
    let mut draft = None;
    let (result, drafts) = recorder.observe_drafts(|| {
        run_fixpoint(
            db.db(),
            &mut draft,
            &targets,
            &FixpointOptions::default(),
            analyze_full,
        )
    });
    assert!(result.changed_files.is_empty());
    assert_eq!(result.fixed_count, 0);
    assert!(draft.is_none());
    assert!(drafts.is_empty());
    assert_eq!(type_queries(logs.lock().as_ref().unwrap()), 0);
}
