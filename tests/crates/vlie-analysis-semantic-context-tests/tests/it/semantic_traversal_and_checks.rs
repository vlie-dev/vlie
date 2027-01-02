// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use parking_lot::Mutex;

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_analysis_semantic_context::semantic::{
    SemanticCheck, SemanticContext, SemanticVisitor, anonymous_class_at, anonymous_classes,
    classes_in_scope, decl_simple_name, declared_erasure, enclosing_class_path, gate_open,
    header_class_id, is_header_type_parameter, is_java_type_decl, kotlin_type_parameter_at,
    run_semantic_checks, scope_ancestors, type_param_owners, type_parameter_declaration,
    type_parameter_in_scope,
};
use vlie_analysis_symbols::counters::{SEMANTIC_FILES, SEMANTIC_VISITS};
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_item_tree::{Name, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{DiagnosticsConfig, SourceFile, TestDb};
use vlie_syntax_kind::SyntaxKind;

const JAVA_LANG_STUBS: &str =
    "package java.lang; public class Object {} public final class String {}";

fn java_db(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    db.add_java(JAVA_LANG_STUBS);
    let (file, _) = db.add_java(src);
    db.seal_workspace();
    (db, file)
}

fn kotlin_db(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(src);
    db.seal_workspace();
    (db, file)
}

fn make_config(
    db: &TestDb,
    disabled_rules: &[DiagnosticKind],
    severity_overrides: &[(DiagnosticKind, Severity)],
    lint_enabled: bool,
) -> DiagnosticsConfig {
    let disabled: BTreeSet<String> = disabled_rules
        .iter()
        .map(|k| k.code().to_string())
        .collect();
    let overrides: BTreeMap<String, Severity> = severity_overrides
        .iter()
        .map(|(k, sev)| (k.code().to_string(), *sev))
        .collect();
    DiagnosticsConfig::builder(
        disabled,
        BTreeSet::new(),
        overrides,
        BTreeMap::new(),
        lint_enabled,
        None,
        None,
    )
    .new(db.db())
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct VisitEvent {
    check: &'static str,
    phase: &'static str,
    kind: Option<SyntaxKind>,
    range: Option<TextRange>,
}

struct RecordingCheck {
    name: &'static str,
    codes: &'static [DiagnosticKind],
    kinds: &'static [SyntaxKind],
    events: Arc<Mutex<Vec<VisitEvent>>>,
    instantiations: Arc<AtomicUsize>,
    emit_on_visit: Option<DiagnosticKind>,
    emit_on_finish: Option<DiagnosticKind>,
}

impl RecordingCheck {
    fn new(
        name: &'static str,
        codes: &'static [DiagnosticKind],
        kinds: &'static [SyntaxKind],
        events: Arc<Mutex<Vec<VisitEvent>>>,
        instantiations: Arc<AtomicUsize>,
    ) -> Self {
        Self {
            name,
            codes,
            kinds,
            events,
            instantiations,
            emit_on_visit: None,
            emit_on_finish: None,
        }
    }

    fn emitting(
        mut self,
        on_visit: Option<DiagnosticKind>,
        on_finish: Option<DiagnosticKind>,
    ) -> Self {
        self.emit_on_visit = on_visit;
        self.emit_on_finish = on_finish;
        self
    }
}

struct RecordingVisitor {
    name: &'static str,
    kinds: &'static [SyntaxKind],
    events: Arc<Mutex<Vec<VisitEvent>>>,
    emit_on_visit: Option<DiagnosticKind>,
    emit_on_finish: Option<DiagnosticKind>,
    first_non_empty_range: Option<TextRange>,
}

impl SemanticCheck for RecordingCheck {
    fn name(&self) -> &'static str {
        self.name
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        self.codes
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        self.instantiations.fetch_add(1, Ordering::SeqCst);
        Box::new(RecordingVisitor {
            name: self.name,
            kinds: self.kinds,
            events: Arc::clone(&self.events),
            emit_on_visit: self.emit_on_visit,
            emit_on_finish: self.emit_on_finish,
            first_non_empty_range: None,
        })
    }
}

impl SemanticVisitor for RecordingVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        self.kinds
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let range = node.text_range();
        if !range.is_empty() && self.first_non_empty_range.is_none() {
            self.first_non_empty_range = Some(range);
        }
        self.events.lock().push(VisitEvent {
            check: self.name,
            phase: "visit",
            kind: Some(node.kind()),
            range: Some(range),
        });
        if let Some(kind) = self.emit_on_visit {
            let diag = if range.is_empty() {
                Diagnostic::at_point(kind, range.start())
            } else {
                Diagnostic::new(kind, range)
            };
            out.push(diag);
        }
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        self.events.lock().push(VisitEvent {
            check: self.name,
            phase: "finish",
            kind: None,
            range: None,
        });
        if let Some(kind) = self.emit_on_finish {
            let root_range = cx.cst_root().text_range();
            let diag = match self.first_non_empty_range {
                Some(range) => Diagnostic::new(kind, range),
                None if !root_range.is_empty() => Diagnostic::new(kind, root_range),
                None => Diagnostic::at_point(kind, root_range.start()),
            };
            out.push(diag);
        }
    }
}

#[derive(Default)]
struct ContextAudit {
    resolved_types: Vec<String>,
    erasures: Vec<(String, Option<String>)>,
    local_in_scope_hits: usize,
    anon_count_in_finish: usize,
    anon_lookup_matched: bool,
    declares_self: bool,
    saw_language: Option<Language>,
    body_local_classes: usize,
    unused_import_enabled: Option<bool>,
}

struct ContextInspectingCheck {
    audit: Arc<Mutex<ContextAudit>>,
}

struct ContextInspectingVisitor {
    audit: Arc<Mutex<ContextAudit>>,
}

impl SemanticCheck for ContextInspectingCheck {
    fn name(&self) -> &'static str {
        "context-inspecting"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::TypeMismatch]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(ContextInspectingVisitor {
            audit: Arc::clone(&self.audit),
        })
    }
}

impl SemanticVisitor for ContextInspectingVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::METHOD_DECL, SyntaxKind::LOCAL_VAR_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, _out: &mut Vec<Diagnostic>) {
        let mut audit = self.audit.lock();
        audit.declares_self = cx.declares(cx.file().file_id(cx.db()));
        audit.saw_language = Some(cx.language());
        audit.unused_import_enabled = Some(cx.check_enabled(DiagnosticKind::UnusedImport));
        audit.body_local_classes = cx.body_sites().classes.len();
        match node.kind() {
            SyntaxKind::METHOD_DECL => {
                if let Some(name) = decl_simple_name(node) {
                    audit
                        .erasures
                        .push((name.to_string(), declared_erasure(cx, node)));
                }
            }
            SyntaxKind::LOCAL_VAR_DECL => {
                if cx.local_type_in_scope(node, "Helper") {
                    audit.local_in_scope_hits += 1;
                }
                if let Some(tid) =
                    cx.resolve_type_ref_at(node, &TypeRef::named([], Name::new("String")))
                {
                    audit.resolved_types.push(tid.fqn(cx.db()).display());
                }
            }
            _ => {}
        }
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let anons = anonymous_classes(cx);
        let mut audit = self.audit.lock();
        audit.anon_count_in_finish = anons.len();
        audit.anon_lookup_matched = anons
            .iter()
            .all(|a| anonymous_class_at(cx, a.at).is_some_and(|found| std::ptr::eq(found, a)));
        for anon in anons {
            out.push(Diagnostic::with_args(
                DiagnosticKind::TypeMismatch,
                anon.at,
                [SmolStr::new(anon.base_name.as_str())],
            ));
        }
    }
}

#[test]
fn kind_specific_dispatch_routes_only_interested_kinds_and_high_discriminants() {
    let (db, file) =
        java_db("class Alpha { int f1; String f2; void m1() {} void m2() {} } class Beta {}");
    let events = Arc::new(Mutex::new(Vec::new()));
    let c1_inst = Arc::new(AtomicUsize::new(0));
    let c2_inst = Arc::new(AtomicUsize::new(0));
    let c3_inst = Arc::new(AtomicUsize::new(0));
    let checks: Vec<Box<dyn SemanticCheck>> = vec![
        Box::new(RecordingCheck::new(
            "only-class",
            &[DiagnosticKind::TypeMismatch],
            &[SyntaxKind::CLASS_DECL],
            Arc::clone(&events),
            Arc::clone(&c1_inst),
        )),
        Box::new(RecordingCheck::new(
            "method-and-field",
            &[DiagnosticKind::TypeMismatch],
            &[SyntaxKind::METHOD_DECL, SyntaxKind::FIELD_DECL],
            Arc::clone(&events),
            Arc::clone(&c2_inst),
        )),
        Box::new(RecordingCheck::new(
            "never-matches",
            &[DiagnosticKind::TypeMismatch],
            &[SyntaxKind::ENUM_DECL, SyntaxKind::KT_BACKING_FIELD],
            Arc::clone(&events),
            Arc::clone(&c3_inst),
        )),
    ];
    assert!(run_semantic_checks(db.db(), file, &checks).is_empty());
    assert_eq!(c1_inst.load(Ordering::SeqCst), 1);
    assert_eq!(c2_inst.load(Ordering::SeqCst), 1);
    assert_eq!(c3_inst.load(Ordering::SeqCst), 1);
    let log = events.lock();
    let class_visits: Vec<_> = log
        .iter()
        .filter(|e| e.check == "only-class" && e.phase == "visit")
        .collect();
    assert_eq!(class_visits.len(), 2);
    assert!(
        class_visits
            .iter()
            .all(|e| e.kind == Some(SyntaxKind::CLASS_DECL))
    );
    let mf_visits: Vec<_> = log
        .iter()
        .filter(|e| e.check == "method-and-field" && e.phase == "visit")
        .map(|e| e.kind.expect("visit kind"))
        .collect();
    assert_eq!(
        mf_visits,
        vec![
            SyntaxKind::FIELD_DECL,
            SyntaxKind::FIELD_DECL,
            SyntaxKind::METHOD_DECL,
            SyntaxKind::METHOD_DECL,
        ]
    );
    assert_eq!(
        log.iter()
            .filter(|e| e.check == "never-matches" && e.phase == "visit")
            .count(),
        0
    );
    assert_eq!(
        log.iter()
            .filter(|e| e.check == "never-matches" && e.phase == "finish")
            .count(),
        1
    );
    let (kt_db, kt_file) = kotlin_db("class KtBox { val x: Int = 1\n fun f() {} }");
    let kt_events = Arc::new(Mutex::new(Vec::new()));
    let kt_inst = Arc::new(AtomicUsize::new(0));
    let kt_checks: Vec<Box<dyn SemanticCheck>> = vec![
        Box::new(RecordingCheck::new(
            "kt-high-discriminants",
            &[DiagnosticKind::TypeMismatch],
            &[
                SyntaxKind::KT_CLASS_DECL,
                SyntaxKind::KT_PROPERTY_DECL,
                SyntaxKind::KT_FUN_DECL,
                SyntaxKind::KT_BACKING_FIELD,
            ],
            Arc::clone(&kt_events),
            Arc::clone(&kt_inst),
        )),
        Box::new(RecordingCheck::new(
            "low-max-kind-only",
            &[DiagnosticKind::TypeMismatch],
            &[SyntaxKind::CLASS_DECL],
            Arc::clone(&kt_events),
            Arc::clone(&kt_inst),
        )),
    ];
    assert!(run_semantic_checks(kt_db.db(), kt_file, &kt_checks).is_empty());
    let kt_log = kt_events.lock();
    let kt_kinds: Vec<_> = kt_log
        .iter()
        .filter(|e| e.check == "kt-high-discriminants" && e.phase == "visit")
        .map(|e| e.kind.expect("kt kind"))
        .collect();
    assert_eq!(
        kt_kinds,
        vec![
            SyntaxKind::KT_CLASS_DECL,
            SyntaxKind::KT_PROPERTY_DECL,
            SyntaxKind::KT_FUN_DECL
        ]
    );
}

#[test]
fn universal_dispatch_visits_every_cst_node_in_preorder_before_kind_specific() {
    let (db, file) = java_db("class PreOrder { int a = 1; void f() { int b = 2; } }");
    let expected_nodes: Vec<(SyntaxKind, TextRange)> = SemanticContext::new(db.db(), file)
        .cst_root()
        .descendants()
        .map(|n| (n.kind(), n.text_range()))
        .collect();
    let events = Arc::new(Mutex::new(Vec::new()));
    let inst = Arc::new(AtomicUsize::new(0));
    let checks: Vec<Box<dyn SemanticCheck>> = vec![
        Box::new(RecordingCheck::new(
            "specific-first-registered",
            &[DiagnosticKind::TypeMismatch],
            &[SyntaxKind::CLASS_DECL, SyntaxKind::METHOD_DECL],
            Arc::clone(&events),
            Arc::clone(&inst),
        )),
        Box::new(RecordingCheck::new(
            "universal",
            &[DiagnosticKind::TypeMismatch],
            &[],
            Arc::clone(&events),
            Arc::clone(&inst),
        )),
    ];
    let _ = run_semantic_checks(db.db(), file, &checks);
    let log = events.lock();
    let universal_nodes: Vec<(SyntaxKind, TextRange)> = log
        .iter()
        .filter(|e| e.check == "universal" && e.phase == "visit")
        .map(|e| (e.kind.expect("kind"), e.range.expect("range")))
        .collect();
    assert_eq!(universal_nodes, expected_nodes);
    for kind in [SyntaxKind::CLASS_DECL, SyntaxKind::METHOD_DECL] {
        let visit_order: Vec<&str> = log
            .iter()
            .filter(|e| e.phase == "visit" && e.kind == Some(kind))
            .map(|e| e.check)
            .collect();
        assert_eq!(visit_order, vec!["universal", "specific-first-registered"]);
    }
}

#[test]
fn multiple_checks_preserve_registration_order_during_visit_and_finish() {
    let (db, file) = java_db("class OrderTest { void first() {} void second() {} }");
    let events = Arc::new(Mutex::new(Vec::new()));
    let inst = Arc::new(AtomicUsize::new(0));
    let checks: Vec<Box<dyn SemanticCheck>> = vec![
        Box::new(
            RecordingCheck::new(
                "check-A",
                &[DiagnosticKind::TypeMismatch, DiagnosticKind::UnusedImport],
                &[SyntaxKind::METHOD_DECL],
                Arc::clone(&events),
                Arc::clone(&inst),
            )
            .emitting(
                Some(DiagnosticKind::TypeMismatch),
                Some(DiagnosticKind::UnusedImport),
            ),
        ),
        Box::new(
            RecordingCheck::new(
                "check-B",
                &[DiagnosticKind::KPlatformTypeCoercion],
                &[SyntaxKind::METHOD_DECL],
                Arc::clone(&events),
                Arc::clone(&inst),
            )
            .emitting(
                Some(DiagnosticKind::KPlatformTypeCoercion),
                Some(DiagnosticKind::KPlatformTypeCoercion),
            ),
        ),
        Box::new(
            RecordingCheck::new(
                "check-C",
                &[DiagnosticKind::TypeMismatch],
                &[SyntaxKind::METHOD_DECL],
                Arc::clone(&events),
                Arc::clone(&inst),
            )
            .emitting(None, Some(DiagnosticKind::TypeMismatch)),
        ),
    ];
    let diags = run_semantic_checks(db.db(), file, &checks);
    let log = events.lock();
    let sequence: Vec<(&str, &str)> = log.iter().map(|e| (e.check, e.phase)).collect();
    assert_eq!(
        sequence,
        vec![
            ("check-A", "visit"),
            ("check-B", "visit"),
            ("check-C", "visit"),
            ("check-A", "visit"),
            ("check-B", "visit"),
            ("check-C", "visit"),
            ("check-A", "finish"),
            ("check-B", "finish"),
            ("check-C", "finish"),
        ]
    );
    let diag_kinds: Vec<DiagnosticKind> = diags.iter().map(|d| d.kind).collect();
    assert_eq!(
        diag_kinds,
        vec![
            DiagnosticKind::TypeMismatch,
            DiagnosticKind::KPlatformTypeCoercion,
            DiagnosticKind::TypeMismatch,
            DiagnosticKind::KPlatformTypeCoercion,
            DiagnosticKind::UnusedImport,
            DiagnosticKind::KPlatformTypeCoercion,
            DiagnosticKind::TypeMismatch,
        ]
    );
}

#[test]
fn gate_open_and_run_semantic_checks_respect_diagnostics_config() {
    let (mut db, file) = java_db("class Gated { void f() {} }");
    let file_id = file.file_id(db.db());
    assert!(gate_open(db.db(), file_id, &[DiagnosticKind::UnusedImport]));
    assert!(gate_open(db.db(), file_id, &[DiagnosticKind::TypeMismatch]));
    assert!(gate_open(
        db.db(),
        file_id,
        &[DiagnosticKind::KPlatformTypeCoercion]
    ));
    let disable_unused = make_config(&db, &[DiagnosticKind::UnusedImport], &[], true);
    db.db_mut().set_diagnostics_config(disable_unused);
    assert!(!gate_open(
        db.db(),
        file_id,
        &[DiagnosticKind::UnusedImport]
    ));
    assert!(gate_open(
        db.db(),
        file_id,
        &[DiagnosticKind::UnusedImport, DiagnosticKind::TypeMismatch]
    ));
    assert!(gate_open(
        db.db(),
        file_id,
        &[
            DiagnosticKind::UnusedImport,
            DiagnosticKind::KPlatformTypeCoercion
        ]
    ));
    let events = Arc::new(Mutex::new(Vec::new()));
    let disabled_inst = Arc::new(AtomicUsize::new(0));
    let mixed_hard_inst = Arc::new(AtomicUsize::new(0));
    let mixed_cfg_inst = Arc::new(AtomicUsize::new(0));
    let only_disabled: Vec<Box<dyn SemanticCheck>> = vec![Box::new(
        RecordingCheck::new(
            "disabled-only",
            &[DiagnosticKind::UnusedImport],
            &[SyntaxKind::CLASS_DECL],
            Arc::clone(&events),
            Arc::clone(&disabled_inst),
        )
        .emitting(Some(DiagnosticKind::UnusedImport), None),
    )];
    assert!(run_semantic_checks(db.db(), file, &only_disabled).is_empty());
    assert_eq!(disabled_inst.load(Ordering::SeqCst), 0);
    assert!(events.lock().is_empty());
    let mixed_checks: Vec<Box<dyn SemanticCheck>> = vec![
        Box::new(RecordingCheck::new(
            "still-disabled",
            &[DiagnosticKind::UnusedImport],
            &[SyntaxKind::CLASS_DECL],
            Arc::clone(&events),
            Arc::clone(&disabled_inst),
        )),
        Box::new(
            RecordingCheck::new(
                "mixed-with-hard",
                &[DiagnosticKind::UnusedImport, DiagnosticKind::TypeMismatch],
                &[SyntaxKind::CLASS_DECL],
                Arc::clone(&events),
                Arc::clone(&mixed_hard_inst),
            )
            .emitting(Some(DiagnosticKind::TypeMismatch), None),
        ),
        Box::new(
            RecordingCheck::new(
                "mixed-with-enabled-cfg",
                &[
                    DiagnosticKind::UnusedImport,
                    DiagnosticKind::KPlatformTypeCoercion,
                ],
                &[SyntaxKind::CLASS_DECL],
                Arc::clone(&events),
                Arc::clone(&mixed_cfg_inst),
            )
            .emitting(Some(DiagnosticKind::KPlatformTypeCoercion), None),
        ),
    ];
    let mixed_out = run_semantic_checks(db.db(), file, &mixed_checks);
    assert_eq!(disabled_inst.load(Ordering::SeqCst), 0);
    assert_eq!(mixed_hard_inst.load(Ordering::SeqCst), 1);
    assert_eq!(mixed_cfg_inst.load(Ordering::SeqCst), 1);
    assert_eq!(mixed_out.len(), 2);
    let disable_both = make_config(
        &db,
        &[
            DiagnosticKind::UnusedImport,
            DiagnosticKind::KPlatformTypeCoercion,
        ],
        &[],
        true,
    );
    db.db_mut().set_diagnostics_config(disable_both);
    assert!(!gate_open(
        db.db(),
        file_id,
        &[
            DiagnosticKind::UnusedImport,
            DiagnosticKind::KPlatformTypeCoercion
        ]
    ));
    let lint_off = make_config(&db, &[], &[], false);
    db.db_mut().set_diagnostics_config(lint_off);
    assert!(!gate_open(
        db.db(),
        file_id,
        &[DiagnosticKind::UnusedImport]
    ));
    assert!(!gate_open(
        db.db(),
        file_id,
        &[DiagnosticKind::KPlatformTypeCoercion]
    ));
    assert!(gate_open(db.db(), file_id, &[DiagnosticKind::TypeMismatch]));
    let lint_off_override = make_config(
        &db,
        &[],
        &[(DiagnosticKind::UnusedImport, Severity::Warning)],
        false,
    );
    db.db_mut().set_diagnostics_config(lint_off_override);
    assert!(gate_open(db.db(), file_id, &[DiagnosticKind::UnusedImport]));
    assert!(!gate_open(
        db.db(),
        file_id,
        &[DiagnosticKind::KPlatformTypeCoercion]
    ));
}

#[test]
fn run_semantic_checks_handles_java_kotlin_empty_and_comment_only_files() {
    for (source, lang, expected_root) in [
        ("", Language::Java, SyntaxKind::SOURCE_FILE),
        (
            "// line\n/* block */\n",
            Language::Java,
            SyntaxKind::SOURCE_FILE,
        ),
        ("", Language::Kotlin, SyntaxKind::KT_SOURCE_FILE),
        (
            "// kt comment\n/* kt */\n",
            Language::Kotlin,
            SyntaxKind::KT_SOURCE_FILE,
        ),
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_lang(source, lang);
        db.seal_workspace();
        let no_checks: Vec<Box<dyn SemanticCheck>> = Vec::new();
        assert!(run_semantic_checks(db.db(), file, &no_checks).is_empty());
        let events = Arc::new(Mutex::new(Vec::new()));
        let inst = Arc::new(AtomicUsize::new(0));
        let checks: Vec<Box<dyn SemanticCheck>> = vec![Box::new(
            RecordingCheck::new(
                "universal-edge",
                &[DiagnosticKind::TypeMismatch],
                &[],
                Arc::clone(&events),
                Arc::clone(&inst),
            )
            .emitting(None, Some(DiagnosticKind::TypeMismatch)),
        )];
        let diags = run_semantic_checks(db.db(), file, &checks);
        assert_eq!(inst.load(Ordering::SeqCst), 1);
        assert_eq!(diags.len(), 1);
        let log = events.lock();
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].phase, "visit");
        assert_eq!(log[0].kind, Some(expected_root));
        assert_eq!(log[1].phase, "finish");
    }
}

#[test]
fn visitor_uses_semantic_context_during_visit_and_finish() {
    let src = r#"
package audit;
import java.lang.String;
public class Subject {
    String greet() {
        class Helper {}
        String s = "";
        Object a = new Object() {};
        Object b = new Object() {};
        return s;
    }
    int count() { return 1; }
}
"#;
    let (db, file) = java_db(src);
    let audit = Arc::new(Mutex::new(ContextAudit::default()));
    let checks: Vec<Box<dyn SemanticCheck>> = vec![Box::new(ContextInspectingCheck {
        audit: Arc::clone(&audit),
    })];
    let diags = run_semantic_checks(db.db(), file, &checks);
    assert_eq!(diags.len(), 2);
    assert!(diags.iter().all(|d| d.kind == DiagnosticKind::TypeMismatch));
    assert!(
        diags
            .iter()
            .all(|d| d.args.as_ref() == [SmolStr::new("Object")])
    );
    let snap = audit.lock();
    assert!(snap.declares_self);
    assert_eq!(snap.saw_language, Some(Language::Java));
    assert_eq!(snap.unused_import_enabled, Some(true));
    assert_eq!(snap.body_local_classes, 1);
    assert_eq!(snap.local_in_scope_hits, 3);
    assert_eq!(snap.anon_count_in_finish, 2);
    assert!(snap.anon_lookup_matched);
    assert_eq!(
        snap.erasures,
        vec![
            ("greet".to_string(), Some("java.lang.String".to_string())),
            ("count".to_string(), Some("int".to_string())),
        ]
    );
    assert_eq!(snap.resolved_types.len(), 3);
    assert!(snap.resolved_types.iter().all(|t| t == "java.lang.String"));
}

#[test]
fn reexported_scope_helpers_java_integration() {
    assert!(is_java_type_decl(SyntaxKind::CLASS_DECL));
    assert!(is_java_type_decl(SyntaxKind::INTERFACE_DECL));
    assert!(is_java_type_decl(SyntaxKind::ENUM_DECL));
    assert!(is_java_type_decl(SyntaxKind::RECORD_DECL));
    assert!(!is_java_type_decl(SyntaxKind::ANNOTATION_DECL));
    assert!(!is_java_type_decl(SyntaxKind::METHOD_DECL));
    assert!(!is_java_type_decl(SyntaxKind::KT_CLASS_DECL));
    let src = r#"
package scopes;
@interface Mark {}
class Base<X> {}
@Mark
class Outer<T extends Base<T>> extends Base<T> {
    interface Mid {
        enum Inner { A }
        record Pair(int a, int b) {}
        <M> void run(M m) {}
        class Sub<U> extends Base<U> { @Mark <K> Sub(K k) {} }
    }
}
"#;
    let (db, file) = java_db(src);
    let file_id = file.file_id(db.db());
    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let find_named = |kind: SyntaxKind, name: &str| {
        root.descendants()
            .find(|n| n.kind() == kind && decl_simple_name(n).is_some_and(|s| s == name))
            .unwrap_or_else(|| panic!("missing {kind:?} {name}"))
    };
    let outer = find_named(SyntaxKind::CLASS_DECL, "Outer");
    let mid = find_named(SyntaxKind::INTERFACE_DECL, "Mid");
    let inner = find_named(SyntaxKind::ENUM_DECL, "Inner");
    let pair = find_named(SyntaxKind::RECORD_DECL, "Pair");
    let run = find_named(SyntaxKind::METHOD_DECL, "run");
    let sub = find_named(SyntaxKind::CLASS_DECL, "Sub");
    let sub_ctor = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CONSTRUCTOR_DECL)
        .expect("Sub ctor");
    assert_eq!(decl_simple_name(&root), None);
    assert_eq!(decl_simple_name(&outer).as_deref(), Some("Outer"));
    assert_eq!(decl_simple_name(&mid).as_deref(), Some("Mid"));
    assert_eq!(decl_simple_name(&inner).as_deref(), Some("Inner"));
    assert_eq!(decl_simple_name(&pair).as_deref(), Some("Pair"));
    let sub_super = sub
        .children()
        .find(|c| c.kind() == SyntaxKind::SUPER_CLASS)
        .expect("Sub SUPER_CLASS");
    let outer_mods = outer
        .children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .expect("Outer MODIFIER_LIST");
    let outer_super = outer
        .children()
        .find(|c| c.kind() == SyntaxKind::SUPER_CLASS)
        .expect("Outer SUPER_CLASS");
    let ctor_mods = sub_ctor
        .children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .expect("ctor MODIFIER_LIST");
    assert_eq!(
        enclosing_class_path(db.db(), file_id, &inner),
        vec![
            SmolStr::new("Outer"),
            SmolStr::new("Mid"),
            SmolStr::new("Inner")
        ]
    );
    assert_eq!(
        enclosing_class_path(db.db(), file_id, &sub_super),
        vec![SmolStr::new("Outer"), SmolStr::new("Mid")]
    );
    assert!(enclosing_class_path(db.db(), file_id, &root).is_empty());
    let in_scope_sub_super: Vec<SmolStr> = classes_in_scope(&sub_super)
        .filter_map(|c| decl_simple_name(&c))
        .collect();
    assert_eq!(
        in_scope_sub_super,
        vec![SmolStr::new("Mid"), SmolStr::new("Outer")]
    );
    assert!(scope_ancestors(&sub_super).all(|a| a != sub));
    assert!(scope_ancestors(&sub_ctor).any(|a| a == sub));
    assert!(is_header_type_parameter(&outer_super, "T"));
    assert!(is_header_type_parameter(&sub_super, "U"));
    assert!(!is_header_type_parameter(&outer_mods, "T"));
    assert!(!is_header_type_parameter(&mid, "T"));
    assert!(type_parameter_declaration(&outer, "T").is_some());
    assert!(type_parameter_declaration(&outer, "Missing").is_none());
    assert!(type_parameter_declaration(&run, "M").is_some());
    assert!(type_parameter_declaration(&sub_ctor, "K").is_some());
    assert!(type_parameter_in_scope(&run, "M"));
    assert!(type_parameter_in_scope(&run, "T"));
    assert!(!type_parameter_in_scope(&outer_mods, "T"));
    assert!(!type_parameter_in_scope(&ctor_mods, "K"));
    assert!(type_parameter_in_scope(&ctor_mods, "U"));
    let owners_at_ctor: Vec<SyntaxKind> = type_param_owners(&sub_ctor)
        .map(|(decl, _)| decl.kind())
        .collect();
    assert_eq!(
        owners_at_ctor,
        vec![
            SyntaxKind::CONSTRUCTOR_DECL,
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::CLASS_DECL,
        ]
    );
    assert_eq!(
        header_class_id(db.db(), &cx.import_map(), &sub_super, &[]),
        None
    );
}

#[test]
fn reexported_scope_helpers_kotlin_integration() {
    let src = r#"
package kt.scopes
open class Base<X>
class Outer<T> {
    inner class Capturing : Base<T>() { fun f(x: T) {} }
    class NonCapturing { fun g() {} }
}
"#;
    let (db, file) = kotlin_db(src);
    let file_id = file.file_id(db.db());
    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let imports = cx.import_map();
    let find_kt = |kind: SyntaxKind, name: &str| {
        root.descendants()
            .find(|n| {
                n.kind() == kind
                    && n.children()
                        .find(|c| c.kind() == SyntaxKind::KT_NAME)
                        .is_some_and(|id| id.text().to_string().trim() == name)
            })
            .unwrap_or_else(|| panic!("missing Kotlin {kind:?} {name}"))
    };
    let capturing = find_kt(SyntaxKind::KT_CLASS_DECL, "Capturing");
    let fn_f = find_kt(SyntaxKind::KT_FUN_DECL, "f");
    let fn_g = find_kt(SyntaxKind::KT_FUN_DECL, "g");
    let super_user_type = capturing
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_USER_TYPE && n.text().to_string().contains("Base"))
        .expect("Base<T> in Capturing supertype list");
    let header_path = enclosing_class_path(db.db(), file_id, &super_user_type);
    assert_eq!(header_path, vec![SmolStr::new("Outer")]);
    let hdr_tid = header_class_id(db.db(), &imports, &super_user_type, &header_path)
        .expect("Kotlin header_class_id in supertype list");
    assert_eq!(hdr_tid.fqn(db.db()).display(), "kt.scopes.Outer.Capturing");
    let body_path = enclosing_class_path(db.db(), file_id, &fn_f);
    assert_eq!(
        body_path,
        vec![SmolStr::new("Outer"), SmolStr::new("Capturing")]
    );
    assert_eq!(header_class_id(db.db(), &imports, &fn_f, &body_path), None);
    let t_ref = TypeRef::named([], Name::new("T"));
    let t_dnn = TypeRef::DefinitelyNonNull(Box::new(t_ref.clone()));
    let qualified_t = TypeRef::named([Name::new("Outer")], Name::new("T"));
    assert!(kotlin_type_parameter_at(&fn_f, &t_ref));
    assert!(kotlin_type_parameter_at(&fn_f, &t_dnn));
    assert!(!kotlin_type_parameter_at(&fn_f, &qualified_t));
    assert!(!kotlin_type_parameter_at(&fn_g, &t_ref));
    assert!(type_param_owners(&fn_f).count() > type_param_owners(&fn_g).count());
}

#[test]
fn run_semantic_checks_bumps_semantic_counters_monotonically_when_enabled() {
    let (mut db, file) = java_db("class CounterTest { int a = 1; void f() {} }");
    let expected_nodes = SemanticContext::new(db.db(), file)
        .cst_root()
        .descendants()
        .count() as u64;
    assert!(expected_nodes > 0);
    let events = Arc::new(Mutex::new(Vec::new()));
    let inst = Arc::new(AtomicUsize::new(0));
    let enabled_checks: Vec<Box<dyn SemanticCheck>> = vec![Box::new(RecordingCheck::new(
        "counter-universal",
        &[DiagnosticKind::TypeMismatch],
        &[],
        Arc::clone(&events),
        Arc::clone(&inst),
    ))];
    let files_before = SEMANTIC_FILES.get();
    let visits_before = SEMANTIC_VISITS.get();
    assert!(run_semantic_checks(db.db(), file, &enabled_checks).is_empty());
    assert!(SEMANTIC_FILES.get() > files_before);
    assert!(SEMANTIC_VISITS.get() >= visits_before + expected_nodes);
    let disable_unused = make_config(&db, &[DiagnosticKind::UnusedImport], &[], true);
    db.db_mut().set_diagnostics_config(disable_unused);
    let disabled_inst = Arc::new(AtomicUsize::new(0));
    let disabled_checks: Vec<Box<dyn SemanticCheck>> = vec![Box::new(RecordingCheck::new(
        "counter-disabled",
        &[DiagnosticKind::UnusedImport],
        &[],
        Arc::clone(&events),
        Arc::clone(&disabled_inst),
    ))];
    assert!(run_semantic_checks(db.db(), file, &disabled_checks).is_empty());
    assert_eq!(disabled_inst.load(Ordering::SeqCst), 0);
}
