// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn constructor_collection_rejects_annotation_abstract_and_sealed_classes() {
    let (mut db, file) = TestDb::single_kotlin(
        "annotation class Ann\nabstract class Abstract\nsealed class Sealed\nclass Plain\ninterface Shape\nfun use() { ::Ann; ::Abstract; ::Sealed; ::Shape; ::Plain }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 5);
    for (name, kind) in [
        ("Ann", DiagnosticKind::KCallableReferenceLhsNotAClass),
        ("Abstract", DiagnosticKind::KAbstractClassInstantiated),
        ("Sealed", DiagnosticKind::KInvisibleReference),
        ("Shape", DiagnosticKind::KUnresolvedReference),
    ] {
        let target = function(&ctx, None, &[], nominal(&ctx, name), false);
        assert!(
            matches!(typed_reference(&mut ctx, name, target), InferTy::Resolved(t) if t.has_error(ctx.db)),
            "{name}"
        );
        assert_eq!(
            ctx.in_progress
                .diagnostics
                .last()
                .expect("constructor diagnostic")
                .kind,
            kind,
            "{name}"
        );
    }
    let plain = nominal(&ctx, "Plain");
    let target = function(&ctx, None, &[], plain, false);
    assert_eq!(fit(&ctx, "Plain", target), CallableRefFit::Direct(target));
    assert_eq!(
        typed_reference(&mut ctx, "Plain", target),
        InferTy::Resolved(target)
    );
    let at = reference(&ctx, "Plain");
    assert_eq!(
        ctx.kotlin_callable_refs
            .get(&at)
            .and_then(|meta| meta.property_mutable),
        None
    );
}

#[test]
fn local_value_does_not_become_a_declared_function_reference() {
    let (mut db, file) = TestDb::single_kotlin("fun use() { val local = 1; ::local }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let local = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find(|(_, b)| b.name == "local")
        .expect("local")
        .0;
    let int = ctx.value_type(PrimitiveType::Int);
    ctx.binding_types.insert(local, InferTy::Resolved(int));
    let at = reference(&ctx, "local");
    assert!(!callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, at));
    let target = function(&ctx, None, &[], int, false);
    assert_eq!(fit(&ctx, "local", target), CallableRefFit::Unknown);
    assert!(
        matches!(typed_reference(&mut ctx, "local", target), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    assert!(ctx.in_progress.method_ref_resolutions.get(at).is_none());
}

#[test]
fn callable_reference_reports_constructor_failures() {
    let (mut db, file) = TestDb::single_kotlin(
        "annotation class Ann\nabstract class Abstract\nsealed class Sealed { fun inside() { ::Sealed } }\nfun use() { ::Ann; ::Abstract }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    for (name, kind) in [
        ("Ann", DiagnosticKind::KCallableReferenceLhsNotAClass),
        ("Abstract", DiagnosticKind::KAbstractClassInstantiated),
    ] {
        let target = function(&ctx, None, &[], nominal(&ctx, name), false);
        assert!(
            matches!(typed_reference(&mut ctx, name, target), InferTy::Resolved(t) if t.has_error(ctx.db))
        );
        let diagnostic = ctx
            .in_progress
            .diagnostics
            .last()
            .expect("constructor diagnostic");
        assert_eq!(diagnostic.kind, kind);
    }
    let inner = vlie_hir_queries::file_functions(ctx.db, file).into_iter().find(|func| {
        vlie_hir_queries::function_body(ctx.db, *func).body.exprs.iter().any(|(_, expr)| matches!(expr, Expr::MethodRef { method_name, .. } if method_name == "Sealed"))
    }).expect("reference in sealed class");
    let mut inner_ctx = vlie_test_mocks::inference::context_for_function(ctx.db, file, inner);
    let target = function(&inner_ctx, None, &[], nominal(&inner_ctx, "Sealed"), false);
    assert!(
        matches!(typed_reference(&mut inner_ctx, "Sealed", target), InferTy::Resolved(t) if t.has_error(inner_ctx.db))
    );
    assert_eq!(
        inner_ctx
            .in_progress
            .diagnostics
            .last()
            .expect("sealed constructor diagnostic")
            .kind,
        DiagnosticKind::KSealedClassInstantiated
    );
}

#[test]
fn annotation_class_reference_selects_same_named_function_and_rejects_nested_annotation() {
    let (mut db, file) = TestDb::single_kotlin(
        "annotation class Foo\nfun Foo(): Int = 1\nclass Outer { annotation class NestedAnn }\nfun use() { ::Foo; Outer::NestedAnn }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    let int = ctx.value_type(PrimitiveType::Int);
    let target = function(&ctx, None, &[], int, false);
    assert_eq!(
        typed_reference(&mut ctx, "Foo", target),
        InferTy::Resolved(target)
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
    let nested = reference(&ctx, "NestedAnn");
    if let Expr::MethodRef {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[nested]
    {
        let owner = class(&ctx, "Outer");
        let outer = nominal(&ctx, "Outer");
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(outer));
        ctx.in_progress.record_type_name(receiver, owner);
    }
    assert!(
        matches!(infer_reference(&mut ctx, "NestedAnn", Expected::Nothing), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    assert_eq!(
        ctx.in_progress
            .diagnostics
            .last()
            .expect("annotation constructor diagnostic")
            .kind,
        DiagnosticKind::KCallableReferenceLhsNotAClass
    );
}

#[test]
fn local_reference_requires_attributed_non_generic_binding_and_keeps_generic_bound() {
    use vlie_name_resolution::ResolvedName;

    let (mut db, file) = TestDb::single_kotlin(
        r#"
open class Base
class Sub : Base()
class Other
fun use() {
    fun regular(a:Base): Sub = Sub()
    fun <T:Base> generic(a:T): T = a
    fun <T:Missing> broken(a:T): T = a
    ::regular; ::generic; ::broken
}
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    let base = nominal(&ctx, "Base");
    let sub = nominal(&ctx, "Sub");
    let other = nominal(&ctx, "Other");
    let target = function(&ctx, None, &[sub], base, false);
    let at = reference(&ctx, "regular");
    let names = callable_ref_mod::referenced_names(&ctx, at, "regular");
    let [ResolvedName::Local(binding)] = names.as_slice() else {
        panic!("local declaration: {names:?}")
    };
    let binding = *binding;
    assert!(!callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, at));
    assert_eq!(fit(&ctx, "regular", target), CallableRefFit::Unknown);
    let regular = function(&ctx, None, &[base], sub, false);
    ctx.binding_types
        .insert(binding, InferTy::Resolved(regular));
    assert!(callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, at));
    assert_eq!(
        fit(&ctx, "regular", target),
        CallableRefFit::Direct(regular)
    );
    assert_eq!(
        typed_reference(&mut ctx, "regular", target),
        InferTy::Resolved(regular)
    );
    assert_eq!(ctx.in_progress.method_ref_resolutions.get(at), None);
    assert!(
        !ctx.kotlin_callable_refs
            .get(&at)
            .expect("local reference facts")
            .adapted
    );
    // Generic local references resolve their own type parameters from the
    // declaration without requiring the fallback attributed function type.
    let chosen = function(&ctx, None, &[sub], sub, false);
    assert!(callable_ref_mod::is_judgeable::<InferenceWalk>(
        &ctx,
        reference(&ctx, "generic")
    ));
    assert_eq!(fit(&ctx, "generic", target), CallableRefFit::Direct(chosen));
    assert_eq!(
        typed_reference(&mut ctx, "generic", target),
        InferTy::Resolved(chosen)
    );
    assert_eq!(
        fit(
            &ctx,
            "generic",
            function(&ctx, None, &[other], other, false)
        ),
        CallableRefFit::Inapplicable
    );
    assert!(!callable_ref_mod::is_judgeable::<InferenceWalk>(
        &ctx,
        reference(&ctx, "broken")
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn captured_function_reference_reads_lexical_binding_from_declaring_body() {
    use vlie_inference_context::context::LivePclaFrame;
    use vlie_name_resolution::ResolvedName;

    let (mut db, file) = TestDb::single_kotlin(
        r#"
class Input
class Result
class Wrong
fun use() {
    fun local(a:Input): Result = Result()
    class Nested { fun reference() { ::local } }
    Nested()
}
"#,
    );
    db.seal_workspace();
    let outer = context(&db, file, 3);
    let binding = outer
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name == "local").then_some(id))
        .expect("outer function binding");
    let nested = vlie_hir_queries::file_functions(outer.db, file).into_iter().find(|func| {
        vlie_hir_queries::function_body(outer.db, *func).body.exprs.iter().any(|(_, e)| matches!(e, Expr::MethodRef { method_name, .. } if method_name == "local"))
    }).expect("nested function body");
    let mut ctx = vlie_test_mocks::inference::context_for_function(outer.db, file, nested);
    let at = reference(&ctx, "local");
    assert_eq!(
        callable_ref_mod::referenced_names(&ctx, at, "local").as_slice(),
        &[ResolvedName::Captured {
            owner: outer.func,
            binding
        }]
    );
    let input = nominal(&ctx, "Input");
    let result = nominal(&ctx, "Result");
    let wrong = nominal(&ctx, "Wrong");
    let actual = function(&ctx, None, &[input], result, false);
    let inner_class = nested.inner_class(ctx.db).expect("local class");
    ctx.live_pcla_ancestors.insert(
        outer.func,
        Arc::new(LivePclaFrame {
            bindings: [(binding, actual)].into_iter().collect(),
            receivers: Default::default(),
            class: inner_class,
            facts: Default::default(),
            aliases: Default::default(),
            implicit_params: None,
        }),
    );
    assert!(callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, at));
    assert_eq!(
        fit(&ctx, "local", function(&ctx, None, &[wrong], result, false)),
        CallableRefFit::Inapplicable
    );
    assert_eq!(fit(&ctx, "local", actual), CallableRefFit::Direct(actual));
    assert_eq!(
        typed_reference(&mut ctx, "local", actual),
        InferTy::Resolved(actual)
    );
    assert!(ctx.kotlin_callable_refs.contains_key(&at));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn coverage_api_hidden_reference_reports_unresolved_even_with_incomplete_receiver() {
    use std::collections::BTreeMap;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};

    let mut db = TestDb::new();
    let (file, id) = db.add_kotlin(
        r#"
open class Parent {
    @SinceKotlin("2.1") fun future(): Int=1
    fun available(): Int=1
}
class Child: Parent(), Missing()
fun use(c:Child) { c::future; c::available; c::missing }
"#,
    );
    let compilation = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([(id, compilation.clone())]),
        BTreeMap::from([(
            compilation,
            Compilation {
                kotlinc: Some(Arc::new(KotlincOptions::parse(
                    &["-api-version=2.0".into()],
                ))),
                ..Compilation::default()
            },
        )]),
    );
    db.db_mut().set_file_compilations(compilations);
    db.seal_workspace();
    let mut ctx = context(&db, file, 2);
    let child = nominal(&ctx, "Child");
    let target = function(&ctx, None, &[], ctx.value_type(PrimitiveType::Int), false);
    for name in ["future", "available", "missing"] {
        seed_reference_receiver(&mut ctx, name, child, None);
        assert!(!callable_ref_mod::is_judgeable::<InferenceWalk>(
            &ctx,
            reference(&ctx, name)
        ));
    }
    assert_eq!(fit(&ctx, "future", target), CallableRefFit::Unknown);
    assert!(
        matches!(typed_reference(&mut ctx, "future", target), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KUnresolvedReference
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.selected_name_range(reference(&ctx, "future"))
    );
    assert_eq!(
        typed_reference(&mut ctx, "available", target),
        InferTy::Resolved(target)
    );
    assert!(
        matches!(typed_reference(&mut ctx, "missing", target), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    assert_eq!(
        ctx.in_progress.diagnostics.len(),
        1,
        "incomplete hierarchy cannot establish a missing name"
    );
}

#[test]
fn coverage_local_extension_and_nonfunction_attribution_remain_unjudgeable() {
    use vlie_name_resolution::ResolvedName;

    let (mut db, file) = TestDb::single_kotlin(
        r#"
class Value
fun use() {
    fun Value.extension(): Value = this
    fun regular(): Value = Value()
    ::extension; ::regular
}
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 1);
    let value = nominal(&ctx, "Value");
    let target = function(&ctx, None, &[], value, false);
    for name in ["extension", "regular"] {
        let at = reference(&ctx, name);
        let names = callable_ref_mod::referenced_names(&ctx, at, name);
        let [ResolvedName::Local(binding)] = names.as_slice() else {
            panic!("local declaration: {names:?}");
        };
        ctx.binding_types.insert(
            *binding,
            InferTy::Resolved(if name == "extension" { target } else { value }),
        );
        assert!(!callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, at));
        assert_eq!(fit(&ctx, name, target), CallableRefFit::Unknown);
        assert!(
            matches!(typed_reference(&mut ctx, name, target), InferTy::Resolved(t) if t.has_error(ctx.db))
        );
        assert!(!ctx.kotlin_callable_refs.contains_key(&at));
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn coverage_more_hidden_class_and_constructor_are_diagnosed_inside_incomplete_scope() {
    use std::collections::BTreeMap;
    use vlie_inference_context::context::LambdaReceiver;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};

    let mut db = TestDb::new();
    let (file, id) = db.add_kotlin(
        r#"
@SinceKotlin("2.1") typealias Hidden = Available
class FutureCtor @SinceKotlin("2.1") constructor()
class Available
class Receiver: Missing() {
    class FutureNested @SinceKotlin("2.1") constructor()
}
fun use() { scope { ::Hidden; ::FutureCtor; ::Available; ::unknown; Receiver::FutureNested } }
"#,
    );
    let compilation = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([(id, compilation.clone())]),
        BTreeMap::from([(
            compilation,
            Compilation {
                kotlinc: Some(Arc::new(KotlincOptions::parse(
                    &["-api-version=2.0".into()],
                ))),
                ..Compilation::default()
            },
        )]),
    );
    db.db_mut().set_file_compilations(compilations);
    db.seal_workspace();
    let mut ctx = context(&db, file, 4);
    let receiver = nominal(&ctx, "Receiver");
    let owner = class(&ctx, "Receiver");
    let at = reference(&ctx, "Hidden");
    let lambda = expression(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let scope = ctx.bwsm.scopes.expr_scopes[&at];
    let lambda_scope = ctx
        .bwsm
        .scopes
        .lambda_scopes(scope)
        .next()
        .expect("lambda scope");
    ctx.lambda_receiver_scopes.insert(
        lambda_scope,
        LambdaReceiver {
            lambda,
            ty: receiver,
        },
    );
    seed_reference_receiver(&mut ctx, "FutureNested", receiver, Some(owner));
    let available = nominal(&ctx, "Available");
    let target = function(&ctx, None, &[], available, false);
    for name in ["Hidden", "FutureCtor", "FutureNested"] {
        let at = reference(&ctx, name);
        assert!(!callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, at));
        assert_eq!(fit(&ctx, name, target), CallableRefFit::Unknown);
        let before = ctx.in_progress.diagnostics.len();
        let actual = typed_reference(&mut ctx, name, target);
        assert!(
            matches!(actual, InferTy::Resolved(t) if t.has_error(ctx.db)),
            "{name}: {actual:?}"
        );
        assert_eq!(ctx.in_progress.diagnostics.len(), before + 1, "{name}");
        let diagnostic = &ctx.in_progress.diagnostics[before];
        assert_eq!(diagnostic.kind, DiagnosticKind::KUnresolvedReference);
        assert_eq!(diagnostic.range, ctx.selected_name_range(at));
    }
    assert_eq!(
        typed_reference(&mut ctx, "Available", target),
        InferTy::Resolved(target)
    );
    assert!(
        matches!(typed_reference(&mut ctx, "unknown", target), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 3);
}

#[test]
fn coverage_more_nested_constructor_reference_uses_outer_only_for_inner_class() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
class Outer {
    inner class Bound(val x:Int)
    inner class Unbound(val x:Int)
    inner class Nullable(val x:Int)
    class Nested(val x:Int)
    class Wrong(val x:Int)
}
fun use(o:Outer, nullable:Outer?) { o::Bound; Outer::Unbound; Outer::Nested; o::Wrong; nullable::Nullable }
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 1);
    let outer = nominal(&ctx, "Outer");
    let owner = class(&ctx, "Outer");
    let nullable = outer.with_top_nullability(ctx.db, Nullability::Nullable);
    let int = ctx.value_type(PrimitiveType::Int);
    for (name, receiver, classifier, valid, inner, inputs) in [
        ("Bound", outer, None, true, true, vec![int]),
        ("Unbound", outer, Some(owner), true, true, vec![outer, int]),
        ("Nested", outer, Some(owner), true, false, vec![int]),
        ("Wrong", outer, None, false, false, vec![int]),
        ("Nullable", nullable, None, false, true, vec![int]),
    ] {
        seed_reference_receiver(&mut ctx, name, receiver, classifier);
        let nested =
            vlie_declaration_index::declared_nested_type_id_in(ctx.db, ctx.view, owner, name)
                .expect("nested declaration");
        let constructed = Type::new(
            ctx.db,
            TypeKind::Applied {
                base: nested,
                outer: inner.then_some(outer),
                args: Box::new([]),
            },
            Nullability::NotNull,
        );
        let target = function(&ctx, None, &inputs, constructed, false);
        if valid {
            assert_eq!(
                fit(&ctx, name, target),
                CallableRefFit::Direct(target),
                "{name}"
            );
            assert_eq!(
                typed_reference(&mut ctx, name, target),
                InferTy::Resolved(target)
            );
            let at = reference(&ctx, name);
            let (selected_owner, _) = ctx
                .in_progress
                .method_ref_resolutions
                .get(at)
                .and_then(|resolved| *resolved)
                .expect("explicit constructor");
            assert_eq!(selected_owner, nested);
        } else {
            assert_eq!(fit(&ctx, name, target), CallableRefFit::Unknown, "{name}");
            assert!(!callable_ref_mod::is_judgeable::<InferenceWalk>(
                &ctx,
                reference(&ctx, name)
            ));
        }
    }
}
