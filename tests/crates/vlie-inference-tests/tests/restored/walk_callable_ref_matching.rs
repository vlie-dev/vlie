// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Callable reference attribution through the body walk.

#[test]
fn unbound_extension_ref_rejects_unrelated_first_param() {
    let (mut ok_db, ok_sf) = vlie_test_mocks::TestDb::single_kotlin(
        "open class Base\n\
             class SubA : Base\n\
             class SubB : Base\n\
             fun Base.ext(): SubA = SubA()\n\
             fun use() { val f: (SubA) -> SubA = SubA::ext }",
    );
    ok_db.seal_workspace();
    let ok_diags = crate::infer_compat::type_diagnostics(ok_db.db(), ok_sf);
    assert!(
        ok_diags.is_empty(),
        "expected no diagnostics, got {ok_diags:?}"
    );

    let (mut bad_db, bad_sf) = vlie_test_mocks::TestDb::single_kotlin(
        "open class Base\n\
             class SubA : Base\n\
             class SubB : Base\n\
             fun Base.ext(): SubA = SubA()\n\
             fun use() { val f: (SubB) -> SubA = SubA::ext }",
    );
    bad_db.seal_workspace();
    let bad_diags = crate::infer_compat::type_diagnostics(bad_db.db(), bad_sf);
    assert!(
        bad_diags
            .iter()
            .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KTypeMismatch),
        "expected SubA::ext to reject (SubB) -> SubA, got {bad_diags:?}"
    );
}

#[test]
fn unparameterized_list_member_ref_rejects_nullable_receiver() {
    let (mut ok_db, ok_sf) = vlie_test_mocks::TestDb::single_kotlin(
        "class Item\n\
             class Size\n\
             interface BoxList<out E> { val size: Size }\n\
             fun use() { val f: (BoxList<Item>) -> Size = BoxList::size }",
    );
    ok_db.seal_workspace();
    let ok_diags = crate::infer_compat::type_diagnostics(ok_db.db(), ok_sf);
    assert!(
        ok_diags.is_empty(),
        "expected no diagnostics, got {ok_diags:?}"
    );

    let (mut bad_db, bad_sf) = vlie_test_mocks::TestDb::single_kotlin(
        "class Item\n\
             class Size\n\
             interface BoxList<out E> { val size: Size }\n\
             fun use() { val f: (BoxList<Item>?) -> Size = BoxList::size }",
    );
    bad_db.seal_workspace();
    let bad_diags = crate::infer_compat::type_diagnostics(bad_db.db(), bad_sf);
    assert!(
        bad_diags
            .iter()
            .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KTypeMismatch),
        "expected BoxList::size to reject (BoxList<Item>?) -> Size, got {bad_diags:?}"
    );
}

#[test]
fn bound_nullable_receiver_prefers_nullable_extension() {
    let (mut ok_db, ok_sf) = vlie_test_mocks::TestDb::single_kotlin(
        "class Target\n\
             class ResA\n\
             class ResB\n\
             fun Target?.ext(): ResA = ResA()\n\
             fun Target.ext(): ResB = ResB()\n\
             fun use(s: Target?) { val f: () -> ResA = s::ext }",
    );
    ok_db.seal_workspace();
    let ok_diags = crate::infer_compat::type_diagnostics(ok_db.db(), ok_sf);
    assert!(
        ok_diags.is_empty(),
        "expected no diagnostics, got {ok_diags:?}"
    );

    let (mut bad_db, bad_sf) = vlie_test_mocks::TestDb::single_kotlin(
        "class Target\n\
             class ResA\n\
             class ResB\n\
             fun Target?.ext(): ResA = ResA()\n\
             fun Target.ext(): ResB = ResB()\n\
             fun use(s: Target?) { val f: () -> ResB = s::ext }",
    );
    bad_db.seal_workspace();
    let bad_diags = crate::infer_compat::type_diagnostics(bad_db.db(), bad_sf);
    assert!(
        bad_diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KTypeMismatch
                | vlie_diagnostics::DiagnosticKind::KInapplicableCandidate
        )),
        "expected nullable s::ext to reject () -> ResB (resolving only Target?.ext), got {bad_diags:?}"
    );
}

#[test]
fn annotation_class_with_same_named_function_resolves_callable_candidate() {
    let (mut ok_db, ok_sf) = vlie_test_mocks::TestDb::single_kotlin(
        "annotation class Foo\n\
             fun Foo(): Int = 1\n\
             fun use(): Int { val f: () -> Int = ::Foo; return f() }",
    );
    ok_db.seal_workspace();
    let ok_diags = crate::infer_compat::type_diagnostics(ok_db.db(), ok_sf);
    assert!(
        ok_diags.is_empty(),
        "expected ::Foo to resolve fun Foo() without K06012, got {ok_diags:?}"
    );

    let (mut bad_db, bad_sf) = vlie_test_mocks::TestDb::single_kotlin(
        "annotation class Ann\n\
             class Outer { annotation class NestedAnn }\n\
             fun use() { val a = ::Ann; val b = Outer::NestedAnn }",
    );
    bad_db.seal_workspace();
    let k06012_count = crate::infer_compat::type_diagnostics(bad_db.db(), bad_sf)
        .iter()
        .filter(|d| d.kind == vlie_diagnostics::DiagnosticKind::KCallableReferenceLhsNotAClass)
        .count();
    assert_eq!(k06012_count, 2);
}
