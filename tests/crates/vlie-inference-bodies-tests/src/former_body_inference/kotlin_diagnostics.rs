// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn inline_self_recursion_flags_ek1101() {
    let (mut db, sf) = TestDb::single_kotlin("inline fun f() { f() }");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::KRecursionInInline)),
        "`inline fun f() {{ f() }}` must fire K11001, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

#[test]
fn inline_method_self_recursion_flags_ek1101() {
    let (mut db, sf) = TestDb::single_kotlin("class C {\n    inline fun f() { f() }\n}");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::KRecursionInInline)),
        "an inline class method calling itself must fire K11001"
    );
}

#[test]
fn non_inline_self_recursion_no_ek1101() {
    let (mut db, sf) = TestDb::single_kotlin("fun f() { f() }");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::KRecursionInInline)),
        "a non-inline recursive function must not fire K11001"
    );
}

#[test]
fn inline_calling_other_no_ek1101() {
    let (mut db, sf) = TestDb::single_kotlin("fun g() {}\ninline fun f() { g() }");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::KRecursionInInline)),
        "an inline function calling a different function must not fire K11001"
    );
}

fn has_arity_diag(db: &dyn Db, sf: vlie_salsa::SourceFile) -> bool {
    type_diagnostics(db, sf).iter().any(|d| {
        matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KInvalidArgumentCount
        )
    })
}

#[test]
fn kt_arity_too_few_flags_ek1102() {
    let (mut db, sf) =
        TestDb::single_kotlin("class C {\n    fun g(x: Int) {}\n    fun f() { g() }\n}");
    db.seal_workspace();
    assert!(
        has_arity_diag(db.db(), sf),
        "g() against g(x: Int) must fire K11002"
    );
}

#[test]
fn kt_arity_too_many_flags_ek1102() {
    let (mut db, sf) =
        TestDb::single_kotlin("class C {\n    fun g(x: Int) {}\n    fun f() { g(1, 2, 3) }\n}");
    db.seal_workspace();
    assert!(
        has_arity_diag(db.db(), sf),
        "g(1,2,3) against g(x: Int) must fire K11002"
    );
}

#[test]
fn kt_arity_correct_no_diagnostic() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class C {\n    fun g(x: Int, y: Int) {}\n    fun f() { g(1, 2) }\n}",
    );
    db.seal_workspace();
    assert!(
        !has_arity_diag(db.db(), sf),
        "a correct-arity call must not fire K11002"
    );
}

#[test]
fn kt_arity_default_param_no_diagnostic() {
    let (mut db, sf) =
        TestDb::single_kotlin("class C {\n    fun g(x: Int = 0) {}\n    fun f() { g() }\n}");
    db.seal_workspace();
    assert!(
        !has_arity_diag(db.db(), sf),
        "a call omitting a defaulted param must not fire K11002"
    );
}

#[test]
fn kt_arity_vararg_no_diagnostic() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class C {\n    fun v(vararg xs: Int) {}\n    fun f() { v(1, 2, 3) }\n}",
    );
    db.seal_workspace();
    assert!(
        !has_arity_diag(db.db(), sf),
        "a vararg call must not fire K11002"
    );
}

#[test]
fn kt_arity_trailing_lambda_no_diagnostic() {
    let (mut db, sf) =
        TestDb::single_kotlin("class C {\n    fun h(b: () -> Unit) {}\n    fun f() { h { } }\n}");
    db.seal_workspace();
    assert!(
        !has_arity_diag(db.db(), sf),
        "a trailing-lambda call must not fire K11002"
    );
}

#[test]
fn kt_arity_top_level_wrong_flags_ek1102() {
    let (mut db, sf) = TestDb::single_kotlin("fun g(x: Int) {}\nfun f() { g() }");
    db.seal_workspace();
    assert!(
        has_arity_diag(db.db(), sf),
        "a wrong-arity top-level function call must fire K11002"
    );
}

#[test]
fn kt_arity_top_level_default_no_diagnostic() {
    let (mut db, sf) = TestDb::single_kotlin("fun g(x: Int = 0) {}\nfun f() { g() }");
    db.seal_workspace();
    assert!(
        !has_arity_diag(db.db(), sf),
        "a top-level call omitting a defaulted param must not fire K11002"
    );
}

fn has_nullability_diag(db: &dyn Db, sf: vlie_salsa::SourceFile) -> bool {
    type_diagnostics(db, sf).iter().any(|d| {
        matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KNullabilityMismatch
        )
    })
}

#[test]
fn kotlin_inaccessible_member_via_param_flags_kinvisiblereference_not_java_code() {
    // check_member_visible is a shared (both-language) inference-walk check;
    // it used to always emit the Java code (InaccessibleMember) regardless of
    // the accessing file's language. A Kotlin file must get the Kotlin code
    // (KInvisibleReference), never the Java one — the two languages carry
    // fully separate diagnostic sets even for the same underlying condition.
    let mut db = TestDb::new();
    db.add_kotlin("class A { private val secret: Int = 0 }");
    let (sf, _) = db.add_kotlin("fun use(a: A) = a.secret");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KInvisibleReference
        )),
        "expected KInvisibleReference, got {diags:?}"
    );
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::InaccessibleMember)),
        "must never emit the Java-only code for a Kotlin file, got {diags:?}"
    );
}

#[test]
fn java_bare_use_of_an_inaccessible_static_import_is_unresolved() {
    // A static import binds only the members the file can access (JLS
    // 7.5.3), so javac reports the import and then finds no symbol where
    // the name is used.
    let mut db = TestDb::new();
    db.add_java("package a; public class Owner { static int hidden; }");
    let (sf, _) = db.add_java(
        "package b; import static a.Owner.hidden; class User { int f() { return hidden; } }",
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    let kinds: Vec<_> = diags.iter().map(|d| d.kind).collect();
    assert_eq!(kinds, [vlie_diagnostics::DiagnosticKind::UnresolvedName]);
}

#[test]
fn java_call_picks_type_applicable_overload_over_first_declared_same_arity_sibling() {
    // The receiver's member lookup used to scan a class's members in
    // declaration order and take the *first* same-name, same-arity method
    // as the resolved candidate, ignoring the actual argument types
    // entirely. When a private overload happened to be declared before its
    // public sibling of the same arity (a common real-world pattern, e.g.
    // javaparser's `SourceFileInfoExtractor.solve(Node)` /
    // `solve(Path)`), a legal call passing the *public* overload's
    // parameter type resolved to the *private* one instead, and
    // `check_member_visible` correctly-but-wrongly flagged the call as
    // inaccessible (J04001) even though the actually-intended public
    // overload was perfectly callable.
    let mut db = TestDb::new();
    db.add_java(
            "class Node {}\nclass Path {}\nclass Extractor {\n    private void solve(Node node) {}\n    public void solve(Path path) {}\n}",
        );
    let (sf, _) = db.add_java(
        "class Caller {\n    void run(Extractor e, Path p) {\n        e.solve(p);\n    }\n}",
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::InaccessibleMember)),
        "call passing a Path must resolve to the public solve(Path) overload, \
             not the earlier-declared private solve(Node) one, got {diags:?}"
    );
}

#[test]
fn java_non_leading_qualifier_segment_of_inaccessible_type_flags_inaccessible_type() {
    // classify_qualifier resolves a non-leading qualifier segment (here,
    // `Hidden` in the fully-qualified chain `a.Hidden.field`) via
    // vlie_declaration_index::resolve_type_id directly, which never filters by
    // visibility — so before this fix, a package-private type reached this
    // way resolved silently with no diagnostic at all. (The *leading*
    // segment of a single-segment path is already covered by infer_path's
    // own bare-type fallback, so it is deliberately left unreported here —
    // see the comment in classify_qualifier.)
    let mut db = TestDb::new();
    db.add_java("package a; class Hidden { static int field; }");
    let (sf, _) = db.add_java("package b; class User { int f() { return a.Hidden.field; } }");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert_eq!(
        diags
            .iter()
            .filter(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::InaccessibleType))
            .count(),
        1,
        "expected exactly one InaccessibleType, got {diags:?}"
    );
}

#[test]
fn kotlin_non_leading_qualifier_segment_of_inaccessible_type_flags_inaccessible_type() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "package a\nprivate class Hidden { companion object { const val field: Int = 0 } }",
    );
    let (sf, _) = db.add_kotlin("package b\nfun f(): Int = a.Hidden.field");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert_eq!(
        diags
            .iter()
            .filter(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::KInaccessibleType))
            .count(),
        1,
        "expected exactly one KInaccessibleType, got {diags:?}"
    );
}

#[test]
fn kt_nullable_call_to_nonnull_flags_ek1201() {
    let (mut db, sf) =
        TestDb::single_kotlin("fun g(): String? = null\nfun f() { val x: String = g() }");
    db.seal_workspace();
    assert!(
        has_nullability_diag(db.db(), sf),
        "a nullable call result assigned to a non-null slot must fire K12001"
    );
}

#[test]
fn kt_nullable_call_elvis_no_diagnostic() {
    let (mut db, sf) =
        TestDb::single_kotlin("fun g(): String? = null\nfun f() { val x: String = g() ?: \"\" }");
    db.seal_workspace();
    assert!(
        !has_nullability_diag(db.db(), sf),
        "an elvis-guarded call must not fire K12001"
    );
}

#[test]
fn kt_nullable_call_nullable_target_no_diagnostic() {
    let (mut db, sf) =
        TestDb::single_kotlin("fun g(): String? = null\nfun f() { val x: String? = g() }");
    db.seal_workspace();
    assert!(
        !has_nullability_diag(db.db(), sf),
        "a nullable declared type must not fire K12001"
    );
}

#[test]
fn kt_nonnull_call_no_diagnostic() {
    let (mut db, sf) =
        TestDb::single_kotlin("fun g(): String = \"\"\nfun f() { val x: String = g() }");
    db.seal_workspace();
    assert!(
        !has_nullability_diag(db.db(), sf),
        "a non-null call result must not fire K12001"
    );
}

#[test]
fn kt_nullable_stable_ref_no_diagnostic() {
    // A stable reference (not a call) is excluded — Kotlin may smart-cast it, and
    // this sound subset under-reports rather than risk a false positive.
    let (mut db, sf) =
        TestDb::single_kotlin("fun f(s: String?) { when { s != null -> { val x: String = s } } }");
    db.seal_workspace();
    assert!(
        !has_nullability_diag(db.db(), sf),
        "a stable-reference RHS must not fire K12001 (call-only subset)"
    );
}

fn has_null_for_nonnull_diag(db: &dyn Db, sf: vlie_salsa::SourceFile) -> bool {
    type_diagnostics(db, sf).iter().any(|d| {
        matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KNullForNonNullType
        )
    })
}

#[test]
fn kt_null_literal_for_nonnull_local_flags_ek1202() {
    let (mut db, sf) = TestDb::single_kotlin("fun f() { val s: String = null }");
    db.add_kotlin("package kotlin\nclass String");
    db.seal_workspace();
    assert!(
        has_null_for_nonnull_diag(db.db(), sf),
        "a null literal assigned to a non-null local must fire K12002"
    );
}

#[test]
fn kt_null_literal_for_nonnull_primitive_flags_ek1202() {
    let (mut db, sf) = TestDb::single_kotlin("fun f() { val n: Int = null }");
    db.seal_workspace();
    assert!(
        has_null_for_nonnull_diag(db.db(), sf),
        "a null literal assigned to a non-null primitive slot must fire K12002"
    );
}

#[test]
fn kt_null_literal_for_nullable_type_no_diagnostic() {
    let (mut db, sf) = TestDb::single_kotlin("fun f() { val s: String? = null }");
    db.seal_workspace();
    assert!(
        !has_null_for_nonnull_diag(db.db(), sf),
        "a null literal assigned to a nullable type must not fire K12002"
    );
}

#[test]
fn kt_null_literal_for_inferred_type_no_diagnostic() {
    // No explicit declared type — nothing to reconcile against.
    let (mut db, sf) = TestDb::single_kotlin("fun f() { val s = null }");
    db.seal_workspace();
    assert!(
        !has_null_for_nonnull_diag(db.db(), sf),
        "a null literal with an inferred type must not fire K12002"
    );
}

#[test]
fn kt_return_null_for_nonnull_return_type_flags_ek1202() {
    let (mut db, sf) = TestDb::single_kotlin("fun f(): String { return null }");
    db.add_kotlin("package kotlin\nclass String");
    db.seal_workspace();
    assert!(
        has_null_for_nonnull_diag(db.db(), sf),
        "`return null` against a non-null declared return type must fire K12002"
    );
}

#[test]
fn kt_null_expression_body_for_nonnull_return_type_flags_ek1202() {
    let (mut db, sf) = TestDb::single_kotlin("fun g(): Int = null");
    db.seal_workspace();
    assert!(
        has_null_for_nonnull_diag(db.db(), sf),
        "a `= null` expression body against a non-null return type must fire K12002"
    );
}

#[test]
fn kt_return_null_from_method_flags_ek1202() {
    let (mut db, sf) = TestDb::single_kotlin("class A { fun h(): String { return null } }");
    db.add_kotlin("package kotlin\nclass String");
    db.seal_workspace();
    assert!(
        has_null_for_nonnull_diag(db.db(), sf),
        "`return null` from a member with a non-null return type must fire K12002"
    );
}

#[test]
fn kt_return_null_for_nullable_return_type_no_diagnostic() {
    let (mut db, sf) = TestDb::single_kotlin("fun f(): String? { return null }");
    db.seal_workspace();
    assert!(
        !has_null_for_nonnull_diag(db.db(), sf),
        "`return null` against a nullable return type must not fire K12002"
    );
}

#[test]
fn kt_return_null_for_inferred_return_type_no_diagnostic() {
    // No explicit declared return type — nothing to reconcile against.
    let (mut db, sf) = TestDb::single_kotlin("fun g() = null");
    db.seal_workspace();
    assert!(
        !has_null_for_nonnull_diag(db.db(), sf),
        "a null expression body with an inferred return type must not fire K12002"
    );
}

fn has_unexpected_safe_call_diag(db: &dyn Db, sf: vlie_salsa::SourceFile) -> bool {
    type_diagnostics(db, sf).iter().any(|d| {
        matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KUnexpectedSafeCall
        )
    })
}

#[test]
fn kt_super_safe_call_flags_ek1203() {
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Base { open val id: Int = 0 }\nclass Derived : Base() { fun f() { val x = super?.id } }",
    );
    db.seal_workspace();
    assert!(
        has_unexpected_safe_call_diag(db.db(), sf),
        "`super?.` must fire K12003"
    );
}

#[test]
fn kt_this_safe_call_no_ek1203() {
    let (mut db, sf) =
        TestDb::single_kotlin("class Box { val id: Int = 0\nfun f() { val x = this?.id } }");
    db.seal_workspace();
    assert!(
        !has_unexpected_safe_call_diag(db.db(), sf),
        "`this?.` must not fire K12003 (the guard is super-specific)"
    );
}

#[test]
fn kt_nullable_safe_call_no_ek1203() {
    let (mut db, sf) = TestDb::single_kotlin("fun f(s: String?) = s?.length");
    db.seal_workspace();
    assert!(
        !has_unexpected_safe_call_diag(db.db(), sf),
        "a legitimate `?.` on a nullable value must not fire K12003"
    );
}
