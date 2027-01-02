// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn unbound_receiver_signature_preserves_incomplete_inherited_projection() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
class Known
open class Box<T> { fun item(): Known = Known() }
class Good : Box<Known>()
class Bad : Box<Missing>()
fun use() { Box::item }
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 4);
    let known = nominal(&ctx, "Known");
    let raw = nominal(&ctx, "Box");
    let owner = class(&ctx, "Box");
    seed_reference_receiver(&mut ctx, "item", raw, Some(owner));
    let good = nominal(&ctx, "Good");
    let good_target = function(&ctx, None, &[good], known, false);
    let instantiated = applied(&ctx, "Box", &[known]);
    assert_eq!(
        fit(&ctx, "item", good_target),
        CallableRefFit::Direct(function(&ctx, None, &[instantiated], known, false))
    );
    let bad = nominal(&ctx, "Bad");
    let bad_target = function(&ctx, None, &[bad], known, false);
    assert_eq!(fit(&ctx, "item", bad_target), CallableRefFit::Unknown);
    // Attribution can still recover the real member. The unbound parameter is
    // the projected Box<Missing>, carrying an error independently of the
    // declaration's known return and empty value parameter list.
    let InferTy::Resolved(actual) = typed_reference(&mut ctx, "item", bad_target) else {
        panic!("recovered reference")
    };
    let TypeKind::Function { params, ret, .. } = actual.kind(ctx.db) else {
        panic!("recovered callable signature")
    };
    assert_eq!(*ret, known);
    let [receiver] = params.as_ref() else {
        panic!("unbound receiver only")
    };
    let TypeKind::Applied { base, args, .. } = receiver.kind(ctx.db) else {
        panic!("projected receiver type")
    };
    assert_eq!(*base, owner);
    let [TypeArg::Invariant(arg)] = args.as_ref() else {
        panic!("projected receiver argument")
    };
    assert!(arg.has_error(ctx.db));
    assert!(receiver.has_error(ctx.db));
    let (selected_owner, index) = ctx
        .in_progress
        .method_ref_resolutions
        .get(reference(&ctx, "item"))
        .and_then(|resolved| *resolved)
        .expect("recovered member");
    assert_eq!(selected_owner, owner);
    assert_eq!(
        ctx.type_decl(owner)
            .member(ctx.db, index)
            .expect("selected member")
            .name
            .as_str(),
        "item"
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn unparameterized_property_reference_recovers_type_argument_but_rejects_nullable_receiver() {
    let (mut db, file) = TestDb::single_kotlin(
        "class Item\nclass Size\ninterface BoxList<out E> { val size: Size }\nfun use() { BoxList::size }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    let at = reference(&ctx, "size");
    let base = class(&ctx, "BoxList");
    let item = nominal(&ctx, "Item");
    let size = nominal(&ctx, "Size");
    if let Expr::MethodRef {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[at]
    {
        let raw = vlie_test_mocks::inference::nominal(ctx.db, base, Nullability::NotNull);
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(raw));
        ctx.in_progress.record_type_name(receiver, base);
    }
    let parameterized = Type::new(
        ctx.db,
        TypeKind::Applied {
            base,
            outer: None,
            args: Box::new([TypeArg::Invariant(item)]),
        },
        Nullability::NotNull,
    );
    let target = function(&ctx, None, &[parameterized], size, false);
    assert_eq!(fit(&ctx, "size", target), CallableRefFit::Direct(target));
    let nullable = parameterized.with_top_nullability(ctx.db, Nullability::Nullable);
    assert_eq!(
        fit(&ctx, "size", function(&ctx, None, &[nullable], size, false)),
        CallableRefFit::Inapplicable
    );
}

#[test]
fn overloaded_nullable_receiver_selects_nullable_extension_only() {
    let (mut db, file) = TestDb::single_kotlin(
        "class Target\nclass ResA\nclass ResB\nfun Target?.ext(): ResA = ResA()\nfun Target.ext(): ResB = ResB()\nfun use(s: Target?) { s::ext }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 5);
    let at = reference(&ctx, "ext");
    let Expr::MethodRef {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[at]
    else {
        panic!("bound receiver")
    };
    let nullable = nominal(&ctx, "Target").with_top_nullability(ctx.db, Nullability::Nullable);
    ctx.in_progress
        .record_expr(receiver, InferTy::Resolved(nullable));
    let good = function(&ctx, None, &[], nominal(&ctx, "ResA"), false);
    let bad = function(&ctx, None, &[], nominal(&ctx, "ResB"), false);
    assert_eq!(fit(&ctx, "ext", good), CallableRefFit::Direct(good));
    assert!(!matches!(fit(&ctx, "ext", bad), CallableRefFit::Direct(_)));
    assert_eq!(
        typed_reference(&mut ctx, "ext", good),
        InferTy::Resolved(good)
    );
    assert!(
        ctx.kotlin_callable_refs
            .get(&at)
            .is_some_and(|meta| meta.accepts_nullable_receiver)
    );
}

#[test]
fn bound_generic_member_reference_projects_receiver_and_method_bounds() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
open class Value
class DerivedValue : Value()
class Other
open class Container<T> {
    fun replace(value:T): T = value
    fun <U:T> constrained(value:U): U = value
}
class DerivedContainer : Container<Value>()
fun use(receiver:DerivedContainer) { receiver::replace; receiver::constrained }
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 5);
    let value = nominal(&ctx, "Value");
    let derived = nominal(&ctx, "DerivedValue");
    let other = nominal(&ctx, "Other");
    let receiver = nominal(&ctx, "DerivedContainer");
    let owner = class(&ctx, "Container");
    ctx.record_lowering_facts = true;
    for name in ["replace", "constrained"] {
        seed_reference_receiver(&mut ctx, name, receiver, None);
        let at = reference(&ctx, name);
        assert!(
            callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, at),
            "{name}"
        );
        let wrong = function(&ctx, None, &[other], other, false);
        assert_eq!(
            fit(&ctx, name, wrong),
            CallableRefFit::Inapplicable,
            "{name}"
        );
        let target = function(&ctx, None, &[derived], value, false);
        let expected = if name == "replace" {
            function(&ctx, None, &[value], value, false)
        } else {
            function(&ctx, None, &[derived], derived, false)
        };
        assert_eq!(
            fit(&ctx, name, target),
            CallableRefFit::Direct(expected),
            "{name}"
        );
        assert_eq!(
            typed_reference(&mut ctx, name, target),
            InferTy::Resolved(expected),
            "{name}"
        );
        let (actual_owner, index) = ctx
            .in_progress
            .method_ref_resolutions
            .get(at)
            .and_then(|resolved| *resolved)
            .expect("projected inherited declaration");
        assert_eq!(actual_owner, owner);
        assert_eq!(
            ctx.type_decl(owner)
                .member(ctx.db, index)
                .expect("selected declaration")
                .name
                .as_str(),
            name
        );
        assert_eq!(
            ctx.kotlin_reference_sites.get(&at),
            Some(&(Some(receiver), true, name.into()))
        );
        assert!(
            !ctx.kotlin_callable_refs
                .get(&at)
                .expect("reference metadata")
                .adapted
        );
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
}

fn attach_binary_fixtures(db: &mut TestDb, names: &[&str]) {
    use std::path::Path;
    use vlie_salsa::{ClasspathInput, ContentHash, JarEntry};
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-binary-library-tests/tests/fixtures");
    let jars: Vec<_> = names
        .iter()
        .map(|name| {
            let path = root.join(name);
            let bytes = std::fs::read(&path).expect("committed fixture jar");
            let hash = ContentHash::of_bytes(&bytes);
            JarEntry::new(path, *hash.as_bytes())
        })
        .collect();
    let classpath = ClasspathInput::new(db.db(), jars.into());
    db.db_mut().set_classpath(classpath);
}

#[test]
fn binary_callable_reference_uses_metadata_projected_signature_and_member_identity() {
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(
        r#"
import lib.calls.Box
import lib.calls.launch
class Value
class Other
fun use(b:Box<Value>) { b::member; b::item; ::launch }
"#,
    );
    // The class-file hierarchy explicitly names java.lang.Object. Supply
    // that root locally to keep the fixture independent of an installed JDK.
    db.add_java("package java.lang; public class Object {}");
    attach_binary_fixtures(&mut db, &["kotlin-callables.jar", "stdlib-slice.jar"]);
    db.seal_workspace();
    let mut ctx = context(&db, file, 2);
    let value = nominal(&ctx, "Value");
    let other = nominal(&ctx, "Other");
    let owner =
        vlie_declaration_index::classpath_type_id_from(ctx.db, ctx.file, "lib.calls", "Box")
            .expect("binary Box");
    assert_eq!(owner.origin(ctx.db), DeclOrigin::Bytecode);
    let box_ty = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: owner,
            args: Box::new([TypeArg::Invariant(value)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let target = function(&ctx, None, &[], value, false);
    for (name, property) in [("member", None), ("item", Some(false))] {
        seed_reference_receiver(&mut ctx, name, box_ty, None);
        let at = reference(&ctx, name);
        assert!(
            callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, at),
            "{name}"
        );
        assert_eq!(
            fit(&ctx, name, target),
            CallableRefFit::Direct(target),
            "{name}"
        );
        assert_eq!(
            fit(&ctx, name, function(&ctx, None, &[], other, false)),
            CallableRefFit::Inapplicable,
            "{name}"
        );
        assert_eq!(
            typed_reference(&mut ctx, name, target),
            InferTy::Resolved(target)
        );
        let (selected_owner, index) = ctx
            .in_progress
            .method_ref_resolutions
            .get(at)
            .and_then(|resolved| *resolved)
            .expect("binary member resolution");
        assert_eq!(selected_owner, owner);
        assert_eq!(
            ctx.type_decl(owner)
                .member(ctx.db, index)
                .expect("binary declaration")
                .name
                .as_str(),
            name
        );
        assert_eq!(
            ctx.kotlin_callable_refs
                .get(&at)
                .expect("reference metadata")
                .property_mutable,
            property
        );
    }
    let int = ctx.value_type(PrimitiveType::Int);
    let target = function(&ctx, None, &[int], int, false);
    assert_eq!(fit(&ctx, "launch", target), CallableRefFit::Direct(target));
    assert_eq!(
        typed_reference(&mut ctx, "launch", target),
        InferTy::Resolved(target)
    );
    let facade = vlie_declaration_index::classpath_type_id_from(
        ctx.db,
        ctx.file,
        "lib.calls",
        "CallablesKt",
    )
    .expect("binary facade");
    let (owner, index) = ctx
        .in_progress
        .method_ref_resolutions
        .get(reference(&ctx, "launch"))
        .and_then(|resolved| *resolved)
        .expect("binary top-level function");
    assert_eq!(owner, facade);
    assert_eq!(
        ctx.type_decl(owner)
            .member(ctx.db, index)
            .expect("binary function declaration")
            .name
            .as_str(),
        "launch"
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn coverage_qualified_java_member_references_distinguish_static_and_instance_receivers() {
    let mut db = TestDb::new();
    db.add_java("public class Bean { public static int staticRead() { return 0; } public static int staticOther() { return 0; } public int read() { return 0; } public final int fixed=0; public int varying=0; public int getSize() { return 0; } public void setSize(int value) {} public int getLength() { return 0; } }");
    let (file, _) = db.add_kotlin("fun use(bean: Bean) { Bean::staticRead; bean::staticOther; Bean::read; bean::fixed; bean::varying; bean::size; Bean::length }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let bean = nominal(&ctx, "Bean");
    let owner = class(&ctx, "Bean");
    let int = ctx.value_type(PrimitiveType::Int);
    for (name, classifier, params, property, actual_name) in [
        ("staticRead", Some(owner), vec![], None, "staticRead"),
        ("read", Some(owner), vec![bean], None, "read"),
        ("fixed", None, vec![], Some(false), "fixed"),
        ("varying", None, vec![], Some(true), "varying"),
        ("size", None, vec![], Some(true), "getSize"),
        ("length", Some(owner), vec![bean], Some(false), "getLength"),
    ] {
        seed_reference_receiver(&mut ctx, name, bean, classifier);
        let target = function(&ctx, None, &params, int, false);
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
        let (actual_owner, index) = ctx
            .in_progress
            .method_ref_resolutions
            .get(at)
            .and_then(|resolved| *resolved)
            .expect("Java member identity");
        assert_eq!(actual_owner, owner);
        assert_eq!(
            ctx.type_decl(owner)
                .member(ctx.db, index)
                .expect("Java declaration")
                .name
                .as_str(),
            actual_name
        );
        assert_eq!(ctx.kotlin_callable_refs[&at].property_mutable, property);
    }
    seed_reference_receiver(&mut ctx, "staticOther", bean, None);
    assert_eq!(
        fit(&ctx, "staticOther", function(&ctx, None, &[], int, false)),
        CallableRefFit::Unknown
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn coverage_qualified_extension_property_and_singleton_bind_their_receivers() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
class Value
class Holder
var Holder.ext: Value
    get() = Value()
    set(value) {}
object Singleton { fun get(): Value = Value() }
fun use(h:Holder) { h::ext; Singleton::get }
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 4);
    let holder = nominal(&ctx, "Holder");
    let singleton = nominal(&ctx, "Singleton");
    let singleton_owner = class(&ctx, "Singleton");
    let value = nominal(&ctx, "Value");
    let target = function(&ctx, None, &[], value, false);
    seed_reference_receiver(&mut ctx, "ext", holder, None);
    seed_reference_receiver(&mut ctx, "get", singleton, Some(singleton_owner));
    for (name, mutable) in [("ext", Some(true)), ("get", None)] {
        assert_eq!(fit(&ctx, name, target), CallableRefFit::Direct(target));
        assert_eq!(
            typed_reference(&mut ctx, name, target),
            InferTy::Resolved(target)
        );
        assert_eq!(
            ctx.kotlin_callable_refs[&reference(&ctx, name)].property_mutable,
            mutable
        );
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn coverage_unresolved_qualifier_suppresses_name_diagnostic_until_receiver_is_known() {
    let (mut db, file) = TestDb::single_kotlin(
        "class Value { fun member(): Value=this }\nfun use(v:Value) { v::member; v::missing }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 1);
    let value = nominal(&ctx, "Value");
    let target = function(&ctx, None, &[], value, false);
    for name in ["member", "missing"] {
        let at = reference(&ctx, name);
        assert_eq!(fit(&ctx, name, target), CallableRefFit::Unknown);
        assert!(!callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, at));
        assert!(
            matches!(typed_reference(&mut ctx, name, target), InferTy::Resolved(t) if t.has_error(ctx.db))
        );
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
    for name in ["member", "missing"] {
        seed_reference_receiver(&mut ctx, name, value, None);
    }
    assert_eq!(fit(&ctx, "member", target), CallableRefFit::Direct(target));
    assert_eq!(
        typed_reference(&mut ctx, "member", target),
        InferTy::Resolved(target)
    );
    assert!(
        matches!(typed_reference(&mut ctx, "missing", target), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KUnresolvedReference
    );
}

#[test]
fn coverage_more_lambda_receiver_selects_member_and_shadows_top_level_name() {
    use vlie_inference_context::context::LambdaReceiver;

    let (mut db, file) = TestDb::single_kotlin(
        r#"
class Result
class Other
class Receiver {
    fun choose(): Result = Result()
    var property: Result = Result()
}
fun choose(): Other = Other()
fun use() { scope { ::choose; ::property; ::missing } }
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 4);
    let receiver = nominal(&ctx, "Receiver");
    let owner = class(&ctx, "Receiver");
    let result = nominal(&ctx, "Result");
    let other = nominal(&ctx, "Other");
    let target = function(&ctx, None, &[], result, false);
    let wrong = function(&ctx, None, &[], other, false);
    let at = reference(&ctx, "choose");
    let lambda = expression(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let scope = ctx.bwsm.scopes.expr_scopes[&at];
    let lambda_scope = ctx
        .bwsm
        .scopes
        .lambda_scopes(scope)
        .next()
        .expect("lambda scope");
    assert_eq!(fit(&ctx, "choose", wrong), CallableRefFit::Direct(wrong));
    assert_eq!(fit(&ctx, "property", target), CallableRefFit::Unknown);
    ctx.lambda_receiver_scopes.insert(
        lambda_scope,
        LambdaReceiver {
            lambda,
            ty: receiver,
        },
    );
    for (name, mutable) in [("choose", None), ("property", Some(true))] {
        assert_eq!(fit(&ctx, name, target), CallableRefFit::Direct(target));
        assert_eq!(fit(&ctx, name, wrong), CallableRefFit::Inapplicable);
        assert_eq!(
            typed_reference(&mut ctx, name, target),
            InferTy::Resolved(target)
        );
        let at = reference(&ctx, name);
        let (actual_owner, index) = ctx
            .in_progress
            .method_ref_resolutions
            .get(at)
            .and_then(|resolved| *resolved)
            .expect("implicit receiver's member");
        assert_eq!(actual_owner, owner);
        assert_eq!(
            ctx.type_decl(owner)
                .member(ctx.db, index)
                .expect("selected member")
                .name
                .as_str(),
            name
        );
        assert_eq!(ctx.kotlin_callable_refs[&at].property_mutable, mutable);
    }
    assert_eq!(fit(&ctx, "missing", target), CallableRefFit::Unknown);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn coverage_more_java_array_receiver_uses_kotlin_array_member_declarations() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass IntArray { fun lengthHint(): Int = 0 }");
    let (file, _) = db.add_kotlin("fun use(array:IntArray) { array::lengthHint; array::missing }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let int = ctx.value_type(PrimitiveType::Int);
    let raw = Type::new(ctx.db, TypeKind::Array(int), Nullability::NotNull);
    let owner =
        vlie_declaration_index::resolve_type_id(ctx.db, "kotlin", "IntArray").expect("array class");
    let target = function(&ctx, None, &[], int, false);
    for name in ["lengthHint", "missing"] {
        seed_reference_receiver(&mut ctx, name, raw, None);
    }
    assert!(callable_ref_mod::is_judgeable::<InferenceWalk>(
        &ctx,
        reference(&ctx, "lengthHint")
    ));
    assert_eq!(
        fit(&ctx, "lengthHint", target),
        CallableRefFit::Direct(target)
    );
    assert_eq!(
        typed_reference(&mut ctx, "lengthHint", target),
        InferTy::Resolved(target)
    );
    let at = reference(&ctx, "lengthHint");
    let (actual_owner, index) = ctx
        .in_progress
        .method_ref_resolutions
        .get(at)
        .and_then(|resolved| *resolved)
        .expect("normalized array member");
    assert_eq!(actual_owner, owner);
    assert_eq!(
        ctx.type_decl(owner)
            .member(ctx.db, index)
            .expect("member")
            .name
            .as_str(),
        "lengthHint"
    );
    assert_eq!(fit(&ctx, "missing", target), CallableRefFit::Unknown);
    assert!(
        matches!(typed_reference(&mut ctx, "missing", target), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KUnresolvedReference
    );
}

#[test]
fn coverage_more_mapped_kotlin_receiver_projects_java_method_and_getter() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String {}");
    db.add_java("package java.lang; public class Throwable { public void printStackTrace() {} public String getLocalizedMessage() { return null; } }");
    db.add_kotlin("package kotlin\nopen class Throwable\nclass String");
    let (file, _) =
        db.add_kotlin("fun use(t:Throwable) { t::printStackTrace; t::localizedMessage }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let kotlin_owner = vlie_declaration_index::resolve_type_id(ctx.db, "kotlin", "Throwable")
        .expect("Kotlin Throwable");
    let java_owner = vlie_declaration_index::resolve_type_id(ctx.db, "java.lang", "Throwable")
        .expect("Java Throwable");
    let string_owner =
        vlie_declaration_index::resolve_type_id(ctx.db, "kotlin", "String").expect("Kotlin String");
    let receiver = vlie_test_mocks::inference::nominal(ctx.db, kotlin_owner, Nullability::NotNull);
    let string = vlie_test_mocks::inference::nominal(ctx.db, string_owner, Nullability::Nullable);
    let unit = ctx.unit_type();
    for (name, ret, getter) in [
        ("printStackTrace", unit, false),
        ("localizedMessage", string, true),
    ] {
        seed_reference_receiver(&mut ctx, name, receiver, None);
        let target = function(&ctx, None, &[], ret, false);
        let CallableRefFit::Direct(matched) = fit(&ctx, name, target) else {
            panic!("mapped Java callable: {name}");
        };
        let TypeKind::Function {
            receiver,
            params,
            ret: actual_ret,
            ..
        } = matched.kind(ctx.db)
        else {
            panic!("mapped callable signature");
        };
        assert_eq!(*receiver, None);
        assert!(params.is_empty());
        assert!(!actual_ret.has_error(ctx.db));
        if !getter {
            assert_eq!(*actual_ret, unit);
        }
        assert_eq!(
            typed_reference(&mut ctx, name, target),
            InferTy::Resolved(matched)
        );
        let at = reference(&ctx, name);
        let (owner, index) = ctx
            .in_progress
            .method_ref_resolutions
            .get(at)
            .and_then(|resolved| *resolved)
            .expect("mapped Java declaration");
        assert_eq!(owner, java_owner);
        assert_eq!(
            ctx.type_decl(owner)
                .member(ctx.db, index)
                .expect("Java declaration")
                .name
                .as_str(),
            if getter {
                "getLocalizedMessage"
            } else {
                "printStackTrace"
            }
        );
        assert_eq!(
            ctx.kotlin_callable_refs[&at].property_mutable,
            getter.then_some(false)
        );
    }
    let wrong = function(
        &ctx,
        None,
        &[],
        ctx.value_type(PrimitiveType::Boolean),
        false,
    );
    assert_eq!(
        fit(&ctx, "localizedMessage", wrong),
        CallableRefFit::Inapplicable
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
}
