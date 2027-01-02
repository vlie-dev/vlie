// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contract tests for blank `final` field initialization (`field_init.rs`) and
//! class-initializer completion and reachability (`initializers.rs`) through
//! [`file_flow_diagnostics`] and [`flow_diagnostics`].

use vlie_cfg_queries::{file_flow_diagnostics, flow_diagnostics};
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::file_functions;
use vlie_salsa::{SourceFile, TestDb};

type Finding = (DiagnosticKind, String, Vec<String>);

fn java_file_findings(src: &str) -> Vec<Finding> {
    let mut db = TestDb::new();
    let (sf, _) = db.add_java(src);
    db.seal_workspace();
    collect_findings(&db, sf, src)
}

fn collect_findings(db: &TestDb, sf: SourceFile, src: &str) -> Vec<Finding> {
    let mut found: Vec<_> = file_flow_diagnostics(db.db(), sf)
        .iter()
        .map(|d| {
            let text = src[usize::from(d.range.start())..usize::from(d.range.end())]
                .trim()
                .to_string();
            let args = d.args.iter().map(|a| a.to_string()).collect();
            (d.range.start(), d.kind.code(), (d.kind, text, args))
        })
        .collect();
    found.sort_by_key(|(start, code, _)| (*start, *code));
    found.into_iter().map(|(_, _, item)| item).collect()
}

fn diag(kind: DiagnosticKind, text: &str, args: &[&str]) -> Finding {
    (
        kind,
        text.to_string(),
        args.iter().map(|a| (*a).to_string()).collect(),
    )
}

fn assert_java(src: &str, expected: &[Finding]) {
    assert_eq!(java_file_findings(src), expected, "for:\n{src}");
}

fn assert_java_ok(src: &str) {
    let found = java_file_findings(src);
    assert!(found.is_empty(), "unexpected for:\n{src}\ngot: {found:?}");
}

// ── Blank final instance fields: basic initialization paths ──────────────────

#[test]
fn blank_final_instance_field_valid_assignments_report_nothing() {
    for src in [
        "class C { final int x = 1; }",
        "class C { final int x; { x = 1; } }",
        "class C { final int x; C() { x = 1; } }",
        "class C { final int x; C() { x = 1; } C(int v) { x = v; } }",
        "class C { final int x; { x = 1; } C() {} C(int v) {} }",
        "class C { final int x; int y = (x = 1); }",
        "class C { final int a, b; { a = 1; } C() { b = 2; } }",
    ] {
        assert_java_ok(src);
    }
}

#[test]
fn blank_final_instance_field_missing_in_default_and_explicit_constructors() {
    use DiagnosticKind::{
        FinalFieldNotInitializedInDefaultConstructor as DefaultUninit,
        VariableMightNotBeInitialized as Uninit,
    };

    assert_java(
        "class C { final int x; }",
        &[diag(DefaultUninit, "x", &["x"])],
    );
    assert_java(
        "class C { final int a, b; }",
        &[
            diag(DefaultUninit, "a", &["a"]),
            diag(DefaultUninit, "b", &["b"]),
        ],
    );
    // Missing in one of two overloaded constructors.
    assert_java(
        "class C { final int x; C() { x = 1; } C(int v) {} }",
        &[diag(Uninit, "}", &["x"])],
    );
    // Missing one of two blank final fields declared together.
    assert_java(
        "class C { final int a, b; C() { a = 1; } }",
        &[diag(Uninit, "}", &["b"])],
    );
    // Missing in both overloaded constructors reports once per constructor.
    assert_java(
        "class C { final int x; C() {} C(int v) {} }",
        &[diag(Uninit, "}", &["x"]), diag(Uninit, "}", &["x"])],
    );
}

// ── Constructor delegation `this(...)` and early construction ────────────────

#[test]
fn constructor_delegation_valid_duplicate_unassigned_and_cyclic() {
    use DiagnosticKind::{
        FinalVariableMightAlreadyBeAssigned as AlreadyAssigned,
        VariableMightNotBeInitialized as Uninit,
    };

    // Target constructor assigns field: valid.
    assert_java_ok("class C { final int x; C() { this(1); } C(int v) { x = v; } }");
    // Delegating constructor also assigns field after `this(...)`: duplicate.
    assert_java(
        "class C { final int x; C() { this(1); x = 2; } C(int v) { x = v; } }",
        &[diag(AlreadyAssigned, "x = 2", &["x"])],
    );
    // Prologue assignment before `this(...)` conflicts at the `this(...)` call.
    assert_java(
        "class C { final int x; C() { x = 1; this(2); } C(int v) { x = v; } }",
        &[diag(AlreadyAssigned, "this(2)", &["x"])],
    );
    // Target does not assign and delegating does not assign: target reports J21001.
    assert_java(
        "class C { final int x; C() { this(1); } C(int v) {} }",
        &[diag(Uninit, "}", &["x"])],
    );
    // Cyclic `this(...)` delegation terminates cleanly without hanging.
    assert_java_ok("class C { final int x; C() { this(1); } C(int v) { this(); } }");
}

#[test]
fn constructor_prologue_before_super_and_early_construction_read() {
    use DiagnosticKind::{
        FinalVariableMightAlreadyBeAssigned as AlreadyAssigned,
        VariableMightNotBeInitialized as Uninit,
    };

    assert_java_ok(
        "class Base {} class Sub extends Base { final int x; Sub() { x = 1; super(); } }",
    );
    assert_java(
        "class Base {} class Sub extends Base { final int x; { x = 2; } Sub() { x = 1; super(); } }",
        &[diag(AlreadyAssigned, "x = 2", &["x"])],
    );
    // Early construction read before `super()` is left to J24002, not J21001.
    assert_java_ok(
        "class Base {} class Sub extends Base { final int x; Sub() { int y = x; super(); x = 1; } }",
    );
    // A read after `super()` before assignment IS reported as J21001.
    assert_java(
        "class Base {} class Sub extends Base { final int x; Sub() { super(); int y = x; x = 1; } }",
        &[diag(Uninit, "x", &["x"])],
    );
}

// ── Double assignments, loops, branches, and abrupt exits ────────────────────

#[test]
fn double_assignment_and_declaration_initialized_finals() {
    use DiagnosticKind::FinalVariableMightAlreadyBeAssigned as AlreadyAssigned;

    // Non-blank `final` fields are excluded from `field_init` lowering;
    // reassigning them belongs to attribution rather than flow analysis.
    assert_java_ok("class C { final int x = 1; C() { x = 2; } }");
    assert_java_ok("class C { final int x = 1; { x = 2; } }");

    assert_java(
        "class C { final int x; { x = 1; } C() { x = 2; } }",
        &[diag(AlreadyAssigned, "x = 2", &["x"])],
    );
    assert_java(
        "class C { final int x; { x = 1; } { x = 2; } }",
        &[diag(AlreadyAssigned, "x = 2", &["x"])],
    );
    assert_java(
        "class C { final int x; C() { x = 1; x = 2; } }",
        &[diag(AlreadyAssigned, "x = 2", &["x"])],
    );
}

#[test]
fn blank_final_assigned_in_loop_and_constant_loop_folding() {
    use DiagnosticKind::{
        FinalVariableAssignedInLoop as InLoop, VariableMightNotBeInitialized as Uninit,
    };

    assert_java(
        "class C { final int x; C(int n) { for (int i = 0; i < n; i++) { x = i; } } }",
        &[diag(InLoop, "x = i", &["x"]), diag(Uninit, "}", &["x"])],
    );
    // Unconditional `while (true)` and constant `ON == true` with `break` assign once.
    assert_java_ok("class C { final int x; C() { while (true) { x = 1; break; } } }");
    assert_java_ok(
        "class C { static final boolean ON = true; final int x; C() { while (ON) { x = 1; break; } } }",
    );
}

#[test]
fn blank_final_conditional_assignment_and_abrupt_exits() {
    use DiagnosticKind::{
        FinalVariableMightAlreadyBeAssigned as AlreadyAssigned,
        VariableMightNotBeInitialized as Uninit,
    };

    assert_java(
        "class C { final int x; C(boolean c) { if (c) { x = 1; } int y = x; } }",
        &[diag(Uninit, "x", &["x"]), diag(Uninit, "}", &["x"])],
    );
    assert_java(
        "class C { final int x; C(boolean c) { if (c) { x = 1; } x = 2; } }",
        &[diag(AlreadyAssigned, "x = 2", &["x"])],
    );
    assert_java_ok("class C { final int x; C(boolean c) { if (c) { x = 1; } else { x = 2; } } }");
    assert_java_ok("class C { final int x; C() { throw new RuntimeException(); } }");
    assert_java_ok(
        "class C { final int x; C(boolean c) { if (c) throw new RuntimeException(); x = 1; } }",
    );
    assert_java(
        "class C { final int x; C(boolean c) { if (c) return; x = 1; } }",
        &[diag(Uninit, "}", &["x"])],
    );
}

// ── `this.x` vs bare `x` and parameter shadowing ─────────────────────────────

#[test]
fn this_qualified_vs_bare_assignment_and_shadowed_parameter() {
    use DiagnosticKind::{
        FinalVariableMightAlreadyBeAssigned as AlreadyAssigned,
        VariableMightNotBeInitialized as Uninit,
    };

    assert!(java_file_findings("class C { final int x; C() { this.x = 1; } }").is_empty());
    assert!(java_file_findings("class C { final int x; C() { x = 1; } }").is_empty());
    // Parameter `x` shadows field `x`: `this.x = x` assigns field from param.
    assert!(java_file_findings("class C { final int x; C(int x) { this.x = x; } }").is_empty());

    // Assigning the shadowed parameter `x = 1` leaves field `x` unassigned.
    assert_eq!(
        java_file_findings("class C { final int x; C(int x) { x = 1; } }"),
        vec![diag(Uninit, "}", &["x"])]
    );

    // Duplicate `this.x` assignment reports at the second assignment.
    assert_eq!(
        java_file_findings("class C { final int x; C(int x) { this.x = x; this.x = 2; } }"),
        vec![diag(AlreadyAssigned, "this.x = 2", &["x"])]
    );

    // Instance initializer assigns field `x` in field scope even when a
    // constructor declares a parameter with the same name.
    assert!(
        java_file_findings("class C { final int x; { x = 1; } C(int x) { int y = x; } }")
            .is_empty()
    );
}

// ── Blank final static fields ────────────────────────────────────────────────

#[test]
fn blank_final_static_field_valid_missing_double_branch_loop_and_read() {
    use DiagnosticKind::{
        FinalVariableAssignedInLoop as InLoop,
        FinalVariableMightAlreadyBeAssigned as AlreadyAssigned,
        VariableMightNotBeInitialized as Uninit,
    };

    assert!(java_file_findings("class C { static final int X = 1; }").is_empty());
    assert!(java_file_findings("class C { static final int X; static { X = 1; } }").is_empty());
    assert!(
        java_file_findings(
            "class C { static boolean f; static final int X; static { if (f) X = 1; else X = 2; } }"
        )
        .is_empty()
    );

    // Missing with no `static {}` block and with a non-assigning `static {}` block.
    assert_eq!(
        java_file_findings("class C { static final int X; }"),
        vec![diag(Uninit, "X", &["X"])]
    );
    assert_eq!(
        java_file_findings("class C { static final int X; static { int y = 1; } }"),
        vec![diag(Uninit, "X", &["X"])]
    );

    // Double assignment across two `static {}` blocks.
    assert_eq!(
        java_file_findings("class C { static final int X; static { X = 1; } static { X = 2; } }"),
        vec![diag(AlreadyAssigned, "X = 2", &["X"])]
    );

    // Conditional assignment without `else` in `static {}`.
    assert_eq!(
        java_file_findings(
            "class C { static boolean flag; static final int X; static { if (flag) X = 1; } }"
        ),
        vec![diag(Uninit, "X", &["X"])]
    );

    // Loop assignment inside `static {}`: J21001 reports at the field declaration
    // (earlier offset), then J21005 at the loop write.
    assert_eq!(
        java_file_findings(
            "class C { static final int X; static { for (int i = 0; i < 2; i++) X = i; } }"
        ),
        vec![diag(Uninit, "X", &["X"]), diag(InLoop, "X = i", &["X"])]
    );

    // Read before assignment inside `static {}`.
    assert_eq!(
        java_file_findings("class C { static final int X; static { int y = X; X = 1; } }"),
        vec![diag(Uninit, "X", &["X"])]
    );
}

// ── Initializer ordering, forward references, lambdas, and deduplication ─────

#[test]
fn field_initializer_ordering_and_forward_references_for_blank_finals() {
    use DiagnosticKind::VariableMightNotBeInitialized as Uninit;

    // Simple-name forward reference to a later blank final instance field.
    assert_eq!(
        java_file_findings("class C { int a = b; final int b; C() { b = 1; } }"),
        vec![diag(Uninit, "b", &["b"])]
    );

    // Simple-name forward reference to a later blank final static field.
    assert_eq!(
        java_file_findings("class C { static int a = B; static final int B; static { B = 1; } }"),
        vec![diag(Uninit, "B", &["B"])]
    );

    // Qualified static forward reference (`ClassName.B`) is not flagged here.
    assert!(
        java_file_findings("class C { static int a = C.B; static final int B; static { B = 1; } }")
            .is_empty()
    );

    // Qualified `this.later` on a non-blank field produces no field-init diagnostic.
    assert!(java_file_findings("class C { int a = this.later; final int later = 1; }").is_empty());

    // Simple-name LHS assignment in an initializer block before the field declaration.
    assert!(java_file_findings("class C { { later = 1; } final int later; }").is_empty());

    // Reference to an earlier blank final field after its initializer block assigns it.
    assert!(
        java_file_findings("class C { final int first; { first = 1; } int second = first; }")
            .is_empty()
    );

    // Static initializer referencing earlier assigned vs later unassigned static field.
    assert!(
        java_file_findings(
            "class C { static final int A; static { A = 1; } static final int B; static { B = A; } }"
        )
        .is_empty()
    );
    assert_eq!(
        java_file_findings(
            "class C { static final int A; static { A = B; } static final int B; static { B = 1; } }"
        ),
        vec![diag(Uninit, "B", &["B"])]
    );

    // Forward reference inside a lambda or anonymous class body is not flagged.
    let in_lambda_and_anon = "\
interface R { int get(); }
class C {
    R lam = () -> later;
    R anon = new R() { public int get() { return later; } };
    final int later;
    C() { later = 1; }
}";
    assert!(java_file_findings(in_lambda_and_anon).is_empty());
}

#[test]
fn initializer_block_diagnostic_is_deduplicated_across_multiple_constructors() {
    let src = "class C { final int x; { int y = x; } C() { x = 1; } C(int a) { x = a; } }";
    assert_eq!(
        java_file_findings(src),
        vec![diag(
            DiagnosticKind::VariableMightNotBeInitialized,
            "x",
            &["x"]
        )]
    );
}

// ── Nested, local, anonymous classes, records, and enums ─────────────────────

#[test]
fn nested_member_local_and_anonymous_classes_check_blank_finals() {
    use DiagnosticKind::{
        FinalFieldNotInitializedInDefaultConstructor as DefaultUninit,
        VariableMightNotBeInitialized as Uninit,
    };

    // Nested member class at depth 2.
    assert_eq!(
        java_file_findings("class Outer { static class Mid { class Inner { final int x; } } }"),
        vec![diag(DefaultUninit, "x", &["x"])]
    );

    // Local class inside a method with an explicit constructor.
    assert_eq!(
        java_file_findings("class Outer { void m() { class Local { final int k; Local() {} } } }"),
        vec![diag(Uninit, "}", &["k"])]
    );

    // Anonymous class: unassigned vs assigned in instance initializer.
    assert_eq!(
        java_file_findings("class Base {} class C { Base b = new Base() { final int k; }; }"),
        vec![diag(DefaultUninit, "k", &["k"])]
    );
    assert!(
        java_file_findings(
            "class Base {} class C { Base b = new Base() { final int k; { k = 1; } }; }"
        )
        .is_empty()
    );
}

#[test]
fn records_canonical_and_compact_constructors_and_enums() {
    use DiagnosticKind::{
        FinalFieldNotInitializedInDefaultConstructor as DefaultUninit,
        VariableMightNotBeInitialized as Uninit,
    };

    // Canonical constructor assigning all components vs omitting one.
    assert!(
        java_file_findings(
            "record R(int a, int b) { R(int a, int b) { this.a = a; this.b = b; } }"
        )
        .is_empty()
    );
    assert_eq!(
        java_file_findings("record R(int a, int b) { R(int a, int b) { this.a = a; } }"),
        vec![diag(Uninit, "}", &["b"])]
    );

    // Compact constructor leaving components alone vs assigning on one path only.
    assert!(java_file_findings("record R(int a, int b) { R {} }").is_empty());
    assert_eq!(
        java_file_findings("record R(int a) { R { if (a > 0) this.a = 1; } }"),
        vec![diag(Uninit, "}", &["a"])]
    );

    // Enum blank final field assigned in constructor vs omitted in one constructor.
    assert!(
        java_file_findings(
            "enum Color { RED(1), BLUE(2); final int code; Color(int c) { code = c; } }"
        )
        .is_empty()
    );
    assert_eq!(
        java_file_findings(
            "enum Color { RED(1), BLUE; final int code; Color(int c) { code = c; } Color() {} }"
        ),
        vec![diag(Uninit, "}", &["code"])]
    );

    // Enum constant anonymous class body with an unassigned blank final field.
    assert_eq!(
        java_file_findings("enum E { A { final int k; }; }"),
        vec![diag(DefaultUninit, "k", &["k"])]
    );
}

// ── Switches in field initializers and constructors ──────────────────────────

#[test]
fn switches_in_constructors_drive_exhaustive_and_uncovered_field_init() {
    use DiagnosticKind::VariableMightNotBeInitialized as Uninit;

    // Exhaustive switch expression over an enum assigns `x` on every exit.
    let exhaustive_expr = "\
enum E { A, B }
class C {
    final int x;
    C(E e) { int v = switch (e) { case A -> { x = 1; yield 1; } case B -> { x = 2; yield 2; } }; }
}";
    assert!(java_file_findings(exhaustive_expr).is_empty());

    // Non-exhaustive switch expression over an enum reports
    // `NonExhaustiveSwitchExpression` without a duplicate unassigned error.
    let uncovered_expr = "\
enum E { A, B }
class C {
    final int x;
    C(E e) { int v = switch (e) { case A -> { x = 1; yield 1; } }; }
}";
    let uncovered = java_file_findings(uncovered_expr);
    assert!(
        uncovered
            .iter()
            .any(|(k, _, _)| *k == DiagnosticKind::NonExhaustiveSwitchExpression),
        "expected NonExhaustiveSwitchExpression for uncovered switch expression, got {uncovered:?}"
    );

    // Non-exhaustive switch statement over an enum leaves `x` unassigned
    // (exercises `synthetic_uncovered_groups`).
    let uncovered_stmt = "\
enum E { A, B }
class C {
    final int x;
    C(E e) { switch (e) { case A -> x = 1; } }
}";
    let uncovered_s = java_file_findings(uncovered_stmt);
    assert!(
        uncovered_s
            .iter()
            .any(|(k, text, args)| *k == Uninit && text == "}" && args.as_slice() == ["x"]),
        "expected unassigned field diagnostic for uncovered switch statement, got {uncovered_s:?}"
    );

    // Switch statement with pattern or `null` label plus `default` is exhaustive.
    let pattern_switch = "\
interface I {} class A implements I {}
class C { final int x; C(I o) { switch (o) { case A a -> x = 1; default -> x = 2; } } }";
    assert!(java_file_findings(pattern_switch).is_empty());

    let null_switch = "class A {} class C { final int x; C(A a) { switch (a) { case null -> x = 1; default -> x = 2; } } }";
    assert!(java_file_findings(null_switch).is_empty());

    // Sealed-hierarchy pattern switch statement without `default` is exhaustive.
    let sealed_switch = "\
sealed interface S permits A, B {}
final class A implements S {}
final class B implements S {}
class C { final int x; C(S s) { switch (s) { case A a -> x = 1; case B b -> x = 2; } } }";
    assert!(java_file_findings(sealed_switch).is_empty());

    // Classic non-enhanced switch statement over enum without `default` is not
    // exhaustive, so `x` may remain unassigned (`pending` lookup path).
    let non_enhanced_enum_stmt = "\
enum E { A, B }
class C { final int x; C(E e) { switch (e) { case A: x = 1; break; case B: x = 2; break; } } }";
    assert_eq!(
        java_file_findings(non_enhanced_enum_stmt),
        vec![diag(Uninit, "}", &["x"])]
    );
}

// ── Class-initializer completion & reachability (`initializers.rs`) ──────────

#[test]
fn normal_completing_initializers_report_nothing() {
    let src = "\
class C {
    static boolean cond;
    static int s = 1;
    static { if (cond) throw new RuntimeException(); }
    static int s2 = 2;
    int a = 1;
    { if (cond) throw new RuntimeException(); }
    int b = 2;
}";
    assert!(java_file_findings(src).is_empty());
}

#[test]
fn non_completing_static_initializer_and_following_members() {
    use DiagnosticKind::{
        InitializerCannotCompleteNormally as NoComplete, UnreachableStatement as Unreachable,
    };

    // Non-completing static block reports J20002; first declarator of the next
    // static field reports J20001 (not the second declarator).
    assert_eq!(
        java_file_findings(
            "class C { static { throw new RuntimeException(); } static int a = 1, b = 2; }"
        ),
        vec![
            diag(NoComplete, "static { throw new RuntimeException(); }", &[]),
            diag(Unreachable, "a", &[]),
        ]
    );

    // After a following completing block is marked J20001, subsequent members
    // become reachable again.
    assert_eq!(
        java_file_findings(
            "class C { static { throw new RuntimeException(); } static { int x = 1; } static int y = 2; }"
        ),
        vec![
            diag(NoComplete, "static { throw new RuntimeException(); }", &[]),
            diag(Unreachable, "static { int x = 1; }", &[]),
        ]
    );

    // Two consecutive non-completing static blocks: second gets J20001 only
    // (one diagnostic at a position) and leaves the next field unreachable.
    assert_eq!(
        java_file_findings(
            "class C { static { throw new RuntimeException(); } static { throw new RuntimeException(); } static int x = 1; }"
        ),
        vec![
            diag(NoComplete, "static { throw new RuntimeException(); }", &[]),
            diag(Unreachable, "static { throw new RuntimeException(); }", &[]),
            diag(Unreachable, "x", &[]),
        ]
    );
}

#[test]
fn non_completing_instance_cross_phase_and_nested_initializers() {
    use DiagnosticKind::{
        InitializerCannotCompleteNormally as NoComplete, UnreachableStatement as Unreachable,
    };

    // Non-completing instance initializer (`while (true) {}`) makes next field unreachable.
    assert_eq!(
        java_file_findings("class C { { while (true) {} } int f = 1; }"),
        vec![
            diag(NoComplete, "{ while (true) {} }", &[]),
            diag(Unreachable, "f", &[]),
        ]
    );

    // Liveness carries from a trailing dead static initializer into the first
    // instance member (matching javac's `AliveAnalyzer.visitClassDef`).
    assert_eq!(
        java_file_findings("class C { static { throw new RuntimeException(); } int x = 1; }"),
        vec![
            diag(NoComplete, "static { throw new RuntimeException(); }", &[]),
            diag(Unreachable, "x", &[]),
        ]
    );

    // Non-completing static initializer satisfies blank-final completion
    // (no J21001) while still reporting J20002.
    assert_eq!(
        java_file_findings(
            "class C { static final int X; static { throw new RuntimeException(); } }"
        ),
        vec![diag(
            NoComplete,
            "static { throw new RuntimeException(); }",
            &[]
        )]
    );

    // Nested and anonymous classes are walked via `root.descendants()`.
    let nested_and_anon = "\
class Base {}
class Outer {
    static class Inner { static { throw new RuntimeException(); } }
    void m() { Base b = new Base() { { while (true) {} } }; }
}";
    assert_eq!(
        java_file_findings(nested_and_anon),
        vec![
            diag(NoComplete, "static { throw new RuntimeException(); }", &[]),
            diag(NoComplete, "{ while (true) {} }", &[]),
        ]
    );
}

#[test]
fn malformed_initializer_block_and_kotlin_isolation() {
    // An initializer block containing `Expr::Missing` is treated as completing.
    let broken = "class C { static { int x = ; throw new RuntimeException(); } static int y = 1; }";
    let findings = java_file_findings(broken);
    assert!(
        findings
            .iter()
            .all(|(k, ..)| *k != DiagnosticKind::InitializerCannotCompleteNormally),
        "malformed initializer must not emit J20002: {findings:?}"
    );

    // Kotlin files do not run Java field-init or initializer diagnostics.
    let mut db = TestDb::new();
    let (kt_sf, _) =
        db.add_kotlin("class K { val x: Int = 1\n init { throw RuntimeException() } }");
    db.seal_workspace();
    assert!(file_flow_diagnostics(db.db(), kt_sf).is_empty());

    // `flow_diagnostics` on a constructor checks body rules; blank-final checks
    // live on `file_flow_diagnostics`.
    let (java_db, java_sf) = TestDb::single_java("class C { final int x; C() {} }");
    for func in file_functions(java_db.db(), java_sf) {
        assert!(flow_diagnostics(java_db.db(), func).is_empty());
    }
    assert_eq!(file_flow_diagnostics(java_db.db(), java_sf).len(), 1);
}

// ── Incremental updates ──────────────────────────────────────────────────────

#[test]
fn incremental_edits_update_field_init_and_initializer_diagnostics() {
    use DiagnosticKind::{
        FinalFieldNotInitializedInDefaultConstructor as DefaultUninit,
        FinalVariableMightAlreadyBeAssigned as AlreadyAssigned,
        InitializerCannotCompleteNormally as NoComplete, VariableMightNotBeInitialized as Uninit,
    };

    let mut db = TestDb::new();
    let s1 = "class C { final int x; C() {} }";
    let (sf, _) = db.add_java(s1);
    db.seal_workspace();
    assert_eq!(
        collect_findings(&db, sf, s1),
        vec![diag(Uninit, "}", &["x"])]
    );

    let s2 = "class C { final int x; C() { x = 1; } }";
    db.set_file_text(sf, s2);
    assert!(collect_findings(&db, sf, s2).is_empty());

    let s3 = "class C { final int x; { x = 1; } C() { x = 2; } }";
    db.set_file_text(sf, s3);
    assert_eq!(
        collect_findings(&db, sf, s3),
        vec![diag(AlreadyAssigned, "x = 2", &["x"])]
    );

    let s4 = "class C { final int x; }";
    db.set_file_text(sf, s4);
    assert_eq!(
        collect_findings(&db, sf, s4),
        vec![diag(DefaultUninit, "x", &["x"])]
    );

    let s5 = "class C { static { throw new RuntimeException(); } }";
    db.set_file_text(sf, s5);
    assert_eq!(
        collect_findings(&db, sf, s5),
        vec![diag(
            NoComplete,
            "static { throw new RuntimeException(); }",
            &[]
        )]
    );

    let s6 = "class C { static { int y = 1; } }";
    db.set_file_text(sf, s6);
    assert!(collect_findings(&db, sf, s6).is_empty());
}
