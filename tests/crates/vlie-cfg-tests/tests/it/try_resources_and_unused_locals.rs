// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contract tests for Java try-with-resources flow checks (`try_resources.rs`)
//! and Java/Kotlin unused-local & dead-store liveness checks (`unused_locals.rs`)
//! through [`file_flow_diagnostics`] and [`flow_diagnostics`].

use vlie_cfg_queries::{file_flow_diagnostics, flow_diagnostics};
use vlie_diagnostics::{Category, Diagnostic, DiagnosticKind, Severity};
use vlie_gold::hir::{collect_java_functions, collect_kotlin_functions};
use vlie_salsa::{DiagnosticsConfig, SourceFile, TestDb, check_enabled};

const AUTOCLOSEABLE_STUB: &str =
    "package java.lang;\npublic interface AutoCloseable { void close() throws Exception; }\n";

const RES_PREAMBLE: &str = "\
interface Run { void run(); }
interface Tag {}
class SubTag implements Tag {}
class Res implements AutoCloseable {
    Res() {}
    Res(Res other) {}
    public void close() {}
    void close(int n) {}
    void use() {}
}
";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Finding {
    kind: DiagnosticKind,
    text: String,
    args: Vec<String>,
    reported_char: Option<char>,
}

#[derive(Default)]
struct ConfigSpec<'a> {
    off: &'a [&'a str],
    levels: &'a [(&'a str, Severity)],
    categories: &'a [(Category, Severity)],
    off_categories: &'a [Category],
}

fn install_config(db: &mut TestDb, spec: &ConfigSpec<'_>) {
    let cfg = DiagnosticsConfig::new(
        db.db(),
        spec.off.iter().map(|c| (*c).to_string()).collect(),
        spec.off_categories.iter().cloned().collect(),
        spec.levels
            .iter()
            .map(|(c, s)| ((*c).to_string(), *s))
            .collect(),
        spec.categories.iter().cloned().collect(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(cfg);
}

fn map_diagnostics(diags: &[Diagnostic], src: &str) -> Vec<Finding> {
    let mut items: Vec<_> = diags
        .iter()
        .map(|d| {
            let text = src[usize::from(d.range.start())..usize::from(d.range.end())]
                .trim()
                .to_string();
            let args = d.args.iter().map(|a| a.to_string()).collect();
            let reported_char = src[usize::from(d.reported_at())..].chars().next();
            let finding = Finding {
                kind: d.kind,
                text,
                args,
                reported_char,
            };
            (d.range.start(), d.kind.code(), finding)
        })
        .collect();
    items.sort_by_key(|(start, code, _)| (*start, *code));
    items.into_iter().map(|(_, _, f)| f).collect()
}

fn setup_java(src: &str, spec: &ConfigSpec<'_>) -> (TestDb, SourceFile, String) {
    let full = format!("{RES_PREAMBLE}{src}");
    let mut db = TestDb::new();
    db.add_java(AUTOCLOSEABLE_STUB);
    let (sf, _) = db.add_java(&full);
    db.seal_workspace();
    install_config(&mut db, spec);
    (db, sf, full)
}

fn java_file_with(src: &str, spec: &ConfigSpec<'_>) -> Vec<Finding> {
    let (db, sf, full) = setup_java(src, spec);
    map_diagnostics(&file_flow_diagnostics(db.db(), sf), &full)
}

fn java_func_with(src: &str, suffix: &str, spec: &ConfigSpec<'_>) -> Vec<Finding> {
    let (db, sf, full) = setup_java(src, spec);
    let funcs = collect_java_functions(&db, sf);
    let (_, func) = funcs
        .iter()
        .find(|(label, _)| label.ends_with(suffix))
        .unwrap_or_else(|| panic!("Java function `{suffix}` not found"));
    map_diagnostics(&flow_diagnostics(db.db(), *func), &full)
}

fn kotlin_file_with(src: &str, spec: &ConfigSpec<'_>) -> Vec<Finding> {
    let mut db = TestDb::new();
    let (sf, _) = db.add_kotlin(src);
    db.seal_workspace();
    install_config(&mut db, spec);
    map_diagnostics(&file_flow_diagnostics(db.db(), sf), src)
}

fn kotlin_func_with(src: &str, suffix: &str, spec: &ConfigSpec<'_>) -> Vec<Finding> {
    let mut db = TestDb::new();
    let (sf, _) = db.add_kotlin(src);
    db.seal_workspace();
    install_config(&mut db, spec);
    let funcs = collect_kotlin_functions(&db, sf);
    let (_, func) = funcs
        .iter()
        .find(|(label, _)| label.ends_with(suffix))
        .unwrap_or_else(|| panic!("Kotlin function `{suffix}` not found"));
    map_diagnostics(&flow_diagnostics(db.db(), *func), src)
}

fn kinds_and_texts(findings: &[Finding]) -> Vec<(DiagnosticKind, &str)> {
    findings.iter().map(|f| (f.kind, f.text.as_str())).collect()
}

fn kinds_texts_args(findings: &[Finding]) -> Vec<(DiagnosticKind, &str, Vec<&str>)> {
    findings
        .iter()
        .map(|f| {
            (
                f.kind,
                f.text.as_str(),
                f.args.iter().map(String::as_str).collect(),
            )
        })
        .collect()
}

const JAVA_LIVENESS: &[(&str, Severity)] =
    &[("J50002", Severity::Warning), ("J50003", Severity::Warning)];

const KOTLIN_LIVENESS: &[(&str, Severity)] = &[
    ("K29001", Severity::Warning),
    ("K29002", Severity::Warning),
    ("K29003", Severity::Warning),
    ("K29004", Severity::Warning),
];

// ── Try-with-resources: J21010 (`TryResourceNotEffectivelyFinal`) ────────────

#[test]
fn declared_and_effectively_final_try_resources_are_valid() {
    let src = "\
class C {
    void f(boolean c, Res param) {
        try (Res r = new Res()) { r.use(); }
        final Res fin = new Res();
        try (fin) { fin.use(); }
        Res eff = new Res();
        try (eff) { eff.use(); }
        try (param) { param.use(); }
        Res branched;
        if (c) { branched = new Res(); } else { branched = new Res(); }
        try (branched) { branched.use(); }
        Res inBranch;
        if (c) { inBranch = new Res(); try (inBranch) { inBranch.use(); } }
    }
}";
    assert!(java_file_with(src, &ConfigSpec::default()).is_empty());
}

#[test]
fn non_effectively_final_local_and_param_try_resources_report_j21010() {
    use DiagnosticKind::TryResourceNotEffectivelyFinal as NotEffFinal;
    let default = ConfigSpec::default();

    for (src, name) in [
        (
            "class C { void f() { Res r = new Res(); r = new Res(); try (r) {} } }",
            "r",
        ),
        (
            "class C { void f() { Res r = new Res(); try (r) {} r = null; } }",
            "r",
        ),
        (
            "class C { void f() { Res r = new Res(); try (r) { r = null; } } }",
            "r",
        ),
        (
            "class C { void f(boolean c) { Res r; if (c) r = new Res(); r = new Res(); try (r) {} } }",
            "r",
        ),
        ("class C { void f(Res p) { p = null; try (p) {} } }", "p"),
    ] {
        assert_java_func(src, &default, &[(NotEffFinal, name, &[name])]);
    }
}

fn assert_java_func(
    src: &str,
    spec: &ConfigSpec<'_>,
    expected: &[(DiagnosticKind, &str, &[&str])],
) {
    let found = java_func_with(src, ".f", spec);
    let actual = kinds_texts_args(&found);
    let want: Vec<_> = expected
        .iter()
        .map(|(k, t, a)| (*k, *t, a.to_vec()))
        .collect();
    assert_eq!(actual, want, "for:\n{src}");
}

#[test]
fn unassigned_or_partly_assigned_try_resource_reports_j21001_not_j21010() {
    use DiagnosticKind::VariableMightNotBeInitialized as Uninit;
    let default = ConfigSpec::default();

    assert_java_func(
        "class C { void f() { Res r; try (r) {} } }",
        &default,
        &[(Uninit, "r", &["r"])],
    );
    assert_java_func(
        "class C { void f(boolean c) { Res r; if (c) { r = new Res(); } try (r) {} } }",
        &default,
        &[(Uninit, "r", &["r"])],
    );
}

#[test]
fn multiple_and_nested_try_resources_and_catch_finally_order() {
    use DiagnosticKind::TryResourceNotEffectivelyFinal as NotEffFinal;
    let default = ConfigSpec::default();

    let valid_mix = "\
class C {
    void f() {
        Res r1 = new Res();
        try (r1; Res r2 = new Res(r1)) {
            try (Res r3 = new Res(r2)) { r3.use(); }
            catch (RuntimeException e) { r1.use(); }
            finally { r2.use(); }
        }
    }
}";
    assert!(java_file_with(valid_mix, &default).is_empty());

    // Two non-effectively-final variable resources mixed with a declaration
    // report in source order, and nested reassignment of an outer resource fires.
    let multi_bad = "\
class C {
    void f() {
        Res r1 = new Res();
        Res r3 = new Res();
        r1 = new Res();
        try (r1; Res r2 = new Res(r1); r3) {
            try (Res inner = new Res(r2)) { r3 = null; inner.use(); }
        }
    }
}";
    assert_eq!(
        kinds_texts_args(&java_func_with(multi_bad, ".f", &default)),
        vec![
            (NotEffFinal, "r1", vec!["r1"]),
            (NotEffFinal, "r3", vec!["r3"]),
        ]
    );

    // Reassigning a declared try resource inside the try body is delegated to
    // attribution (J21009), so flow analysis emits no J21002/J21003/J21010.
    assert!(
        java_file_with(
            "class C { void f() { try (Res r = new Res()) { r = null; } } }",
            &default
        )
        .is_empty()
    );
}

#[test]
fn captured_outer_local_in_anonymous_class_try_resource() {
    let default = ConfigSpec::default();

    let valid_outer = "\
class C {
    void f() {
        Res r = new Res();
        Run task = new Run() { public void run() { try (r) { r.use(); } } };
    }
}";
    assert!(java_file_with(valid_outer, &default).is_empty());

    // Non-effectively-final outer local used as try-resource in an anonymous
    // class reports J21010 (and suppresses duplicate J21007 capture error).
    let mutated_outer = "\
class C {
    void f() {
        Res r = new Res();
        r = new Res();
        Run task = new Run() { public void run() { try (r) {} } };
    }
}";
    assert_eq!(
        kinds_texts_args(&java_file_with(mutated_outer, &default)),
        vec![(
            DiagnosticKind::TryResourceNotEffectivelyFinal,
            "r",
            vec!["r"],
        )]
    );
}

#[test]
fn field_and_qualified_try_resources_require_final_and_anchor_on_dot() {
    use DiagnosticKind::TryResourceNotEffectivelyFinal as NotEffFinal;
    let default = ConfigSpec::default();

    let valid_fields = "\
class Holder {
    final Res finField = new Res();
    static final Res FIN_STATIC = new Res();
    void f(Holder h) {
        try (finField) {}
        try (this.finField) {}
        try (h.finField) {}
        try (FIN_STATIC) {}
        try (Holder.FIN_STATIC) {}
    }
}";
    assert!(java_file_with(valid_fields, &default).is_empty());

    let mutable_fields = "\
class Holder {
    Res mutField = new Res();
    static Res MUT_STATIC = new Res();
    void f(Holder h) {
        try (mutField) {}
        try (this.mutField) {}
        try (h.mutField) {}
        try (MUT_STATIC) {}
        try (Holder.MUT_STATIC) {}
    }
}";
    let found = java_func_with(mutable_fields, ".f", &default);
    assert_eq!(
        kinds_texts_args(&found),
        vec![
            (NotEffFinal, "mutField", vec!["mutField"]),
            (NotEffFinal, "this.mutField", vec!["mutField"]),
            (NotEffFinal, "h.mutField", vec!["mutField"]),
            (NotEffFinal, "MUT_STATIC", vec!["MUT_STATIC"]),
            (NotEffFinal, "Holder.MUT_STATIC", vec!["MUT_STATIC"]),
        ]
    );
    // Qualified field accesses report at their `.` selection token.
    assert_eq!(found[1].reported_char, Some('.'));
    assert_eq!(found[2].reported_char, Some('.'));
    assert_eq!(found[4].reported_char, Some('.'));
}

// ── Try-with-resources: J32003 (`ExplicitCloseOfTryResource`) ────────────────

#[test]
fn explicit_close_of_try_resource_is_off_by_default_and_checks_rules_when_on() {
    let src = "\
class NotCloseable { void close() {} }
class C {
    void f() {
        try (Res r = new Res()) {
            r.close();
            r.close(1);
            r.use();
            Res alias = r;
            alias.close();
            Run lam = () -> r.close();
            Run anon = new Run() { public void run() { r.close(); } };
        }
        Res outer = new Res();
        try (outer) { outer.close(); }
        try (NotCloseable nc = new NotCloseable()) { nc.close(); }
        try (Res r = new Res()) {
            Run shadowed = new Run() {
                Res r = new Res();
                public void run() { r.close(); }
            };
        }
    }
}";
    // Off by default.
    assert!(java_file_with(src, &ConfigSpec::default()).is_empty());

    // Enabled: flags direct `r.close()`, lambda `r.close()`, and anonymous
    // class `r.close()`, skipping `r.close(1)`, `r.use()`, alias, expression
    // resource, non-AutoCloseable, and shadowed field.
    let spec = ConfigSpec {
        levels: &[("J32003", Severity::Warning)],
        ..ConfigSpec::default()
    };
    let found = java_file_with(src, &spec);
    assert_eq!(
        kinds_and_texts(&found),
        vec![
            (DiagnosticKind::ExplicitCloseOfTryResource, ".close"),
            (DiagnosticKind::ExplicitCloseOfTryResource, ".close"),
            (DiagnosticKind::ExplicitCloseOfTryResource, ".close"),
        ]
    );
}

// ── Try-with-resources: J32004 (`UnusedTryResource`) ─────────────────────────

#[test]
fn unreferenced_try_resource_is_off_by_default_and_tracks_all_reference_forms() {
    use DiagnosticKind::UnusedTryResource as UnusedRes;

    let src = "\
class C {
    void f() {
        try (Res unused1 = new Res(); Res unused2 = new Res()) {}
        try (Res _ = new Res()) {}
        try (Res usedBody = new Res()) { usedBody.use(); }
        try (Res r1 = new Res(); Res r2 = new Res(r1)) { r2.use(); }
        Res exprRes = new Res();
        try (exprRes) {}
        try (Res inLambda = new Res()) { Run lam = () -> inLambda.use(); }
        try (Res inAnon = new Res()) {
            Run anon = new Run() { public void run() { inAnon.use(); } };
        }
        try (Res inLocal = new Res()) {
            class Local { void go() { inLocal.use(); } }
        }
        try (Res onlyAssigned = new Res()) { onlyAssigned = null; }
        Res shadow = new Res();
        try (Res outOfScope = new Res()) {}
        catch (RuntimeException e) { shadow.use(); }
        finally { shadow.use(); }
    }
}";
    // Off by default.
    assert!(java_file_with(src, &ConfigSpec::default()).is_empty());

    // Enabled: reports `unused1`, `unused2`, `onlyAssigned`, and `outOfScope`
    // in source order, skipping `_`, expression resources, and all references.
    let spec = ConfigSpec {
        levels: &[("J32004", Severity::Warning)],
        ..ConfigSpec::default()
    };
    assert_eq!(
        kinds_texts_args(&java_file_with(src, &spec)),
        vec![
            (UnusedRes, "unused1", vec!["unused1"]),
            (UnusedRes, "unused2", vec!["unused2"]),
            (UnusedRes, "onlyAssigned", vec!["onlyAssigned"]),
            (UnusedRes, "outOfScope", vec!["outOfScope"]),
        ]
    );
}

#[test]
fn kotlin_try_blocks_are_unaffected_by_java_try_resource_checks() {
    let spec = ConfigSpec {
        levels: &[("J32003", Severity::Warning), ("J32004", Severity::Warning)],
        ..ConfigSpec::default()
    };
    let src = "class R { fun close() {} }\nfun f(r: R) { try { r.close() } catch (e: Exception) {} finally {} }\n";
    assert!(kotlin_file_with(src, &spec).is_empty());
}

// ── Unused locals and dead stores: Java (`J50002`, `J50003`) ─────────────────

#[test]
fn java_unused_local_variants_and_exclusions() {
    use DiagnosticKind::UnusedLocalVariable as Unused;

    let spec = ConfigSpec {
        levels: JAVA_LIVENESS,
        ..ConfigSpec::default()
    };
    let src = "\
class C {
    int compute() { return 1; }
    int f(int param, int[] arr, Tag obj) {
        int lit = 1;
        int fromCall = compute();
        int uninit;
        int multi = 1;
        multi = 2;
        int _ = 99;
        int _ignored = 100;
        for (int item : arr) {}
        try (Res r = new Res()) {}
        catch (RuntimeException caught) {}
        if (obj instanceof SubTag pat) {}
        int captured = 5;
        Run anon = new Run() { public void run() { int z = captured; } };
        int used = 7;
        return used + anon.hashCode();
    }
}";
    assert_eq!(
        kinds_texts_args(&java_func_with(src, ".f", &spec)),
        vec![
            (Unused, "lit", vec!["lit"]),
            (Unused, "fromCall", vec!["fromCall"]),
            (Unused, "uninit", vec!["uninit"]),
            (Unused, "multi", vec!["multi"]),
        ]
    );
}

#[test]
fn java_dead_store_overwrites_branches_compound_and_increments() {
    use DiagnosticKind::DeadStore;
    let spec = ConfigSpec {
        levels: JAVA_LIVENESS,
        ..ConfigSpec::default()
    };

    type DeadStoreExpect<'a> = (DiagnosticKind, &'a str, &'a [&'a str]);
    let cases: &[(&str, &[DeadStoreExpect<'_>])] = &[
        (
            "class C { int f() { int x; x = 1; x = 2; return x; } }",
            &[(DeadStore, "x", &["x"])],
        ),
        (
            "class C { int f() { int x = 1; int y = x; x = 2; return y; } }",
            &[(DeadStore, "x", &["x"])],
        ),
        (
            "class C { int f(boolean c) { int x = 0; if (c) { x = 1; } return x; } }",
            &[],
        ),
        (
            "class C { int f(boolean c) { int x = 0; if (c) { x = 1; } else { x = 2; } return x; } }",
            &[(DeadStore, "0", &["x"])],
        ),
        (
            "class C { void f() { int x = 1; x += 2; } }",
            &[(DeadStore, "x", &["x"])],
        ),
        (
            "class C { int f() { int x = 0; int y = x++; return y; } }",
            &[(DeadStore, "x", &["x"])],
        ),
        (
            "class C { int f() { int x = 0; int y = ++x; return y; } }",
            &[(DeadStore, "x", &["x"])],
        ),
        (
            "class C { int f() { int x = 0; int y = x++; return x + y; } }",
            &[],
        ),
        ("class C { void f() { int unused = 1; int bad = ; } }", &[]),
    ];
    for &(src, expected) in cases {
        assert_java_func(src, &spec, expected);
    }
}

// ── Unused locals and dead stores: Kotlin (`K29001`–`K29004`) ────────────────

#[test]
fn kotlin_liveness_codes_distinguish_all_four_kinds_and_underscore_rules() {
    use DiagnosticKind::{
        KAssignedValueIsNeverRead as AssignedUnread, KUnusedVariable as Unused,
        KVariableInitializerIsRedundant as RedundantInit, KVariableNeverRead as NeverRead,
    };

    let spec = ConfigSpec {
        levels: KOTLIN_LIVENESS,
        ..ConfigSpec::default()
    };
    let src = "\
class Pair2(val a: Int, val b: Int) {
    operator fun component1() = a
    operator fun component2() = b
}
class Del { operator fun getValue(t: Any?, p: Any?): Int = 1 }
fun f(param: Int, xs: List<Int>, p: Pair2): Int {
    val unread = 1
    val _named = 2
    var neverRead = 1
    neverRead = 2
    var redundantInit = 10
    redundantInit = 20
    var trailing = 3
    val snap = trailing
    trailing = 4
    val (deadComp, liveComp) = p
    val (_, usedComp) = p
    val delegated by Del()
    for (item in xs) {}
    try {} catch (e: Exception) {}
    return redundantInit + snap + liveComp + usedComp
}";
    assert_eq!(
        kinds_texts_args(&kotlin_func_with(src, "f", &spec)),
        vec![
            (Unused, "unread", vec!["unread"]),
            (Unused, "_named", vec!["_named"]),
            (NeverRead, "neverRead", vec!["neverRead"]),
            (AssignedUnread, "neverRead", vec!["neverRead"]),
            (RedundantInit, "10", vec!["redundantInit"]),
            (AssignedUnread, "trailing", vec!["trailing"]),
            (Unused, "deadComp", vec!["deadComp"]),
        ]
    );

    // Malformed Kotlin body suppresses all four liveness codes.
    let broken = "fun f() { val unused = 1\n val bad = \n}\n";
    let found = kotlin_func_with(broken, "f", &spec);
    assert!(
        found
            .iter()
            .all(|f| !matches!(f.kind, Unused | NeverRead | AssignedUnread | RedundantInit)),
        "broken Kotlin body must not emit liveness diagnostics: {found:?}"
    );
}

// ── `DiagnosticsConfig` / `check_enabled` toggling ───────────────────────────

#[test]
fn diagnostics_config_toggles_unused_local_dead_store_and_try_lints() {
    use DiagnosticKind::{
        DeadStore, ExplicitCloseOfTryResource as ExplicitClose, UnusedLocalVariable as UnusedLocal,
        UnusedTryResource as UnusedRes,
    };

    let src = "\
class C {
    int f() {
        int unused = 1;
        int x = 1;
        x = 2;
        try (Res r = new Res()) { r.close(); }
        try (Res unref = new Res()) {}
        return x;
    }
}";
    let full = format!("{RES_PREAMBLE}{src}");
    let mut db = TestDb::new();
    db.add_java(AUTOCLOSEABLE_STUB);
    let (sf, file_id) = db.add_java(&full);
    db.seal_workspace();

    let run = |db: &TestDb, sf: SourceFile| -> Vec<DiagnosticKind> {
        let mut kinds: Vec<_> = file_flow_diagnostics(db.db(), sf)
            .iter()
            .map(|d| d.kind)
            .collect();
        kinds.sort_by_key(|k| k.code());
        kinds
    };

    // Default config: all configurable liveness and try lint checks are off.
    for kind in [UnusedLocal, DeadStore, ExplicitClose, UnusedRes] {
        assert!(!check_enabled(db.db(), file_id, kind));
    }
    assert!(run(&db, sf).is_empty());

    // Toggle individual codes on, then combine, then explicitly disable two.
    let set_levels = |db: &mut TestDb, off: &[&str], levels: &[(&str, Severity)]| {
        install_config(
            db,
            &ConfigSpec {
                off,
                levels,
                ..ConfigSpec::default()
            },
        );
    };

    set_levels(&mut db, &[], &[("J50002", Severity::Warning)]);
    assert!(check_enabled(db.db(), file_id, UnusedLocal));
    assert!(!check_enabled(db.db(), file_id, DeadStore));
    assert_eq!(run(&db, sf), vec![UnusedLocal]);

    set_levels(&mut db, &[], &[("J50003", Severity::Warning)]);
    assert!(!check_enabled(db.db(), file_id, UnusedLocal));
    assert!(check_enabled(db.db(), file_id, DeadStore));
    assert_eq!(run(&db, sf), vec![DeadStore]);

    set_levels(
        &mut db,
        &[],
        &[
            ("J50002", Severity::Warning),
            ("J50003", Severity::Warning),
            ("J32003", Severity::Warning),
            ("J32004", Severity::Warning),
        ],
    );
    assert_eq!(
        run(&db, sf),
        vec![ExplicitClose, UnusedRes, UnusedLocal, DeadStore]
    );

    set_levels(
        &mut db,
        &["J50002", "J32003"],
        &[("J50003", Severity::Warning), ("J32004", Severity::Warning)],
    );
    assert!(!check_enabled(db.db(), file_id, UnusedLocal));
    assert!(!check_enabled(db.db(), file_id, ExplicitClose));
    assert_eq!(run(&db, sf), vec![UnusedRes, DeadStore]);
}

#[test]
fn diagnostics_config_toggles_individual_kotlin_liveness_codes() {
    let src = "fun f(): Int { val a = 1; var b = 1; b = 2; var c = 1; c = 2; return c }\n";
    let only_k29004 = ConfigSpec {
        levels: &[("K29004", Severity::Warning)],
        ..ConfigSpec::default()
    };
    assert_eq!(
        kinds_and_texts(&kotlin_func_with(src, "f", &only_k29004)),
        vec![(DiagnosticKind::KVariableInitializerIsRedundant, "1")]
    );

    let only_k29003 = ConfigSpec {
        levels: &[("K29003", Severity::Warning)],
        ..ConfigSpec::default()
    };
    assert_eq!(
        kinds_and_texts(&kotlin_func_with(src, "f", &only_k29003)),
        vec![(DiagnosticKind::KAssignedValueIsNeverRead, "b")]
    );

    // Explicitly enabling a code outranks a disabled category.
    let code_over_off_category = ConfigSpec {
        levels: &[("K29001", Severity::Warning)],
        off_categories: &[Category::UnusedAndRedundantCodeWarnings],
        ..ConfigSpec::default()
    };
    assert_eq!(
        kinds_and_texts(&kotlin_func_with(src, "f", &code_over_off_category)),
        vec![(DiagnosticKind::KUnusedVariable, "a")]
    );
}
