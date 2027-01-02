// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::ExprId;
use vlie_item_tree::{Name, TypeRef, Visibility};

fn find_class<'db>(ctx: &InferenceContext<'db>, package: &str, name: &str) -> TypeId<'db> {
    vlie_declaration_index::resolve_type_id_in_view(ctx.db, ctx.view, package, name)
        .expect("declared class")
}

fn member_index(ctx: &InferenceContext<'_>, owner: TypeId<'_>, name: &str) -> u32 {
    ctx.type_decl(owner)
        .members(ctx.db)
        .iter()
        .find(|member| member.name.as_str() == name)
        .expect("declared member")
        .member_index
}

fn expr<'db>(ctx: &InferenceContext<'db>, pred: impl Fn(&Expr<'db>) -> bool) -> ExprId<'db> {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| pred(e).then_some(id))
        .expect("modeled expression")
}

fn named(name: &str) -> TypeRef {
    TypeRef::named([], Name::new(name))
}

fn at<'db>(
    fixture: &'db TestDb,
    file: SourceFile,
    loc: ItemLoc,
    member: u32,
) -> InferenceContext<'db> {
    let db = fixture.db();
    let func = FunctionLoc::of_member(db, file.file_id(db), loc, member);
    InferenceContext::new(
        db,
        func,
        vlie_hir_queries::function_body(db, func),
        vlie_name_resolution::file_import_map(db, file),
    )
}

#[test]
fn branch_scope_enclosing_type_substitutes_outer_arguments_and_leaves_other_variables() {
    let (mut fixture, file) =
        TestDb::single_java("class Outer<T> { class Inner<U> {} void f() {} } class Value {} ");
    fixture.seal_workspace();
    let ctx = at(&fixture, file, ItemLoc::top_level(0), 1);
    let db = ctx.db;
    let outer = find_class(&ctx, "", "Outer");
    let inner = vlie_declaration_index::declared_nested_type_id_in(db, ctx.view, outer, "Inner")
        .expect("inner");
    let value = applied(db, find_class(&ctx, "", "Value"), vec![]);
    let enclosing = applied(db, outer, vec![TypeArg::Invariant(value)]);
    let receiver = Type::new(
        db,
        TypeKind::Applied {
            base: inner,
            args: Box::new([TypeArg::Star]),
            outer: Some(enclosing),
        },
        Nullability::Unknown,
    );
    let variable = |owner| {
        Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::Unknown,
        )
    };
    let outer_variable = variable(outer);
    let own_variable = variable(inner);
    let types = scope::EnclosingTypes::of(&ctx, inner, receiver);
    assert_eq!(
        types.substitute(db, outer_variable).kind(db),
        value.kind(db)
    );
    assert_eq!(types.substitute(db, own_variable), own_variable);
    assert_eq!(
        scope::EnclosingTypes::default().substitute(db, outer_variable),
        outer_variable
    );
    let error = Type::new_error(db);
    assert_eq!(
        scope::EnclosingTypes::of(&ctx, inner, error).substitute(db, outer_variable),
        outer_variable
    );
}

#[test]
fn branch_scope_bare_inner_classes_distinguish_generic_raw_outer_and_identity_outer() {
    let (mut fixture, file) = TestDb::single_java(
        "class Outer<T> { class Plain {} class Generic<U> {} static class Static {} void f() {} }",
    );
    fixture.seal_workspace();
    let ctx = at(&fixture, file, ItemLoc::top_level(0), 3);
    let db = ctx.db;
    let outer = find_class(&ctx, "", "Outer");
    let nested = |name| {
        vlie_declaration_index::declared_nested_type_id_in(db, ctx.view, outer, name)
            .expect("nested class")
    };
    let plain = nested("Plain");
    let generic = nested("Generic");
    let static_ = nested("Static");
    let read = |id| scope::bare_class_type_in_body(&ctx, id, Nullability::Nullable);
    let plain_type = read(plain);
    let TypeKind::Applied {
        base,
        args,
        outer: Some(identity),
    } = plain_type.kind(db)
    else {
        panic!("plain inner type")
    };
    assert_eq!(*base, plain);
    assert!(args.is_empty());
    assert!(
        matches!(identity.kind(db),TypeKind::Applied{base,args,..} if *base==outer && args.len()==1)
    );
    assert_eq!(plain_type.nullability(db), Nullability::Nullable);
    let generic_type = read(generic);
    assert!(
        matches!(generic_type.kind(db),TypeKind::Applied{base,args,outer:Some(raw)} if *base==generic && args.is_empty() && matches!(raw.kind(db),TypeKind::Applied{base,args,..} if *base==outer && args.is_empty()))
    );
    assert!(
        matches!(read(static_).kind(db),TypeKind::Applied{base,outer:None,..} if *base==static_)
    );
}

#[test]
fn branch_scope_class_name_records_resolution_even_for_unknown_classifier() {
    let (mut fixture, file) =
        TestDb::single_java("class A { void f() { A.class.getName(); unknown(); } }");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let a = find_class(&ctx, "", "A");
    let first = expr(&ctx, |e| matches!(e, Expr::ClassLiteral(_)));
    assert_eq!(
        scope::class_name_type(&mut ctx, first, a),
        InferTy::Resolved(applied(fixture.db(), a, vec![]))
    );
    assert_eq!(ctx.in_progress.type_name(first), Some(a));
    let missing = TypeId::new(
        ctx.db,
        vlie_salsa::DeclOrigin::Error,
        vlie_salsa::FqName::from_segments("", &["Missing"]),
    );
    let unknown = expr(
        &ctx,
        |e| matches!(e,Expr::Call{method_name,..} if method_name=="unknown"),
    );
    let result = scope::class_name_type(&mut ctx, unknown, missing);
    assert!(matches!(result,InferTy::Resolved(t) if t.has_error(fixture.db())));
    assert_eq!(ctx.in_progress.type_name(unknown), Some(missing));
}

#[test]
fn branch_scope_bounds_require_every_declared_component_to_resolve() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    let (file, _) = fixture
        .add_java("class A {} class B extends Missing {} class C<T extends A> { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 2);
    let db = ctx.db;
    let a = applied(db, find_class(&ctx, "", "A"), vec![]);
    let b = applied(db, find_class(&ctx, "", "B"), vec![]);
    let c = find_class(&ctx, "", "C");
    let var = |index| {
        Type::new(
            db,
            TypeKind::TypeParam { owner: c, index },
            Nullability::Unknown,
        )
    };
    assert!(scope::bounds_fully_resolved(&ctx, a));
    assert!(!scope::bounds_fully_resolved(&ctx, b));
    assert!(scope::bounds_fully_resolved(&ctx, var(0)));
    assert!(!scope::bounds_fully_resolved(&ctx, var(1)));
    let intersection = |parts| Type::new(db, TypeKind::Intersection(parts), Nullability::Unknown);
    assert!(scope::bounds_fully_resolved(
        &ctx,
        intersection(Box::new([a, var(0)]))
    ));
    assert!(!scope::bounds_fully_resolved(
        &ctx,
        intersection(Box::new([a, b]))
    ));
    assert!(!scope::bounds_fully_resolved(
        &ctx,
        Type::new(db, TypeKind::Array(a), Nullability::Unknown)
    ));
}

#[test]
fn branch_scope_top_level_visibility_respects_declaring_file_and_language() {
    let mut fixture = TestDb::new();
    let (declaration,_)=fixture.add_kotlin("private fun hidden() {}\ninternal fun moduleVisible() {}\nfun visible() {}\nclass Holder\nfun within() { hidden() }");
    let (kotlin, _) = fixture.add_kotlin("fun use() { hidden() }");
    let (java, _) = fixture.add_java("class J { void f() { hidden(); } }");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, kotlin, 0);
    let file = declaration.file_id(ctx.db);
    let call = expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    for index in [1, 2, 3, u32::MAX] {
        scope::check_top_level_visible(&mut ctx, file, index, call);
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
    scope::check_top_level_visible(&mut ctx, file, 0, call);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KInvisibleReference
    );
    let mut within = context(&fixture, declaration, 4);
    let call = expr(&within, |e| matches!(e, Expr::Call { .. }));
    scope::check_top_level_visible(&mut within, file, 0, call);
    assert!(within.in_progress.diagnostics.is_empty());
    let mut java = context(&fixture, java, 0);
    let call = expr(&java, |e| matches!(e, Expr::Call { .. }));
    scope::check_top_level_visible(&mut java, file, 1, call);
    assert!(java.in_progress.diagnostics.is_empty());
    scope::check_top_level_visible(&mut java, file, 0, call);
    assert_eq!(
        java.in_progress.diagnostics[0].kind,
        DiagnosticKind::InaccessibleMember
    );
}

#[test]
fn branch_scope_read_candidates_distinguish_local_functions_members_and_errors() {
    let mut fixture = TestDb::new();
    fixture.add_java(
        "@interface Marker { int value(); } class Java { int field; int method() { return 1; } }",
    );
    let (file,_)=fixture.add_kotlin("class Holder { val property = 1; fun method() {} }\nfun f() { fun local() {} ; val value=1; local(); }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 1);
    let local = |name| {
        ResolvedName::Local(
            ctx.bwsm
                .body
                .bindings
                .iter()
                .find_map(|(id, b)| (b.name.as_str() == name).then_some(id))
                .expect("local"),
        )
    };
    assert!(scope::is_local_read(&ctx, &local("value")));
    assert!(!scope::is_local_read(&ctx, &local("local")));
    assert!(scope::is_read_candidate(&ctx, &local("value")));
    assert!(!scope::is_read_candidate(&ctx, &local("local")));
    assert!(!scope::is_read_candidate(&ctx, &ResolvedName::Error));
    let java = find_class(&ctx, "", "Java");
    let holder = find_class(&ctx, "", "Holder");
    let marker = find_class(&ctx, "", "Marker");
    for (owner, name, read, property) in [
        (java, "field", true, false),
        (java, "method", false, false),
        (holder, "property", true, true),
        (holder, "method", false, false),
        (marker, "value", true, false),
    ] {
        let index = member_index(&ctx, owner, name);
        assert_eq!(
            scope::is_read_candidate(
                &ctx,
                &ResolvedName::Member {
                    owner,
                    member_index: index
                }
            ),
            read,
            "{name}"
        );
        assert_eq!(
            scope::is_kotlin_property(&ctx, owner, index),
            property,
            "{name}"
        );
    }
    assert!(!scope::is_kotlin_property(&ctx, holder, u32::MAX));
    assert!(scope::is_read_candidate(&ctx, &ResolvedName::Type(holder)));
    assert!(!scope::is_read_candidate(
        &ctx,
        &ResolvedName::Member {
            owner: holder,
            member_index: u32::MAX
        }
    ));
}

#[test]
fn branch_scope_value_candidate_prefers_value_member_among_callable_alternatives() {
    let (mut fixture, file) =
        TestDb::single_java("class A { int value; int method(){return 1;} void f(){} }");
    fixture.seal_workspace();
    let ctx = at(&fixture, file, ItemLoc::top_level(0), 2);
    let a = find_class(&ctx, "", "A");
    let method = ResolvedName::Member {
        owner: a,
        member_index: member_index(&ctx, a, "method"),
    };
    let value = ResolvedName::Member {
        owner: a,
        member_index: member_index(&ctx, a, "value"),
    };
    assert_eq!(
        scope::value_candidate(&ctx, &[method.clone(), value.clone()]),
        value
    );
    assert_eq!(
        scope::value_candidate(&ctx, std::slice::from_ref(&method)),
        method
    );
}

#[test]
fn branch_scope_local_class_visibility_ends_at_block_boundary() {
    let (mut fixture, file) = TestDb::single_java(
        "class Box<T> {} class A { void f() { before(); { class Local {} inside(); } after(); } }",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 1);
    let call = |name| {
        expr(
            &ctx,
            |e| matches!(e,Expr::Call{method_name,..} if method_name==name),
        )
    };
    let before = ctx.expr_position(call("before"));
    let inside = ctx.expr_position(call("inside"));
    let after = ctx.expr_position(call("after"));
    assert!(before.is_some() && inside.is_some() && after.is_some());
    assert_eq!(scope::local_class_type_id(&ctx, "Local", before), None);
    let local = scope::local_class_type_id(&ctx, "Local", inside).expect("local class");
    assert!(matches!(
        local.origin(ctx.db),
        vlie_salsa::DeclOrigin::Local { .. }
    ));
    assert_eq!(scope::local_class_type_id(&ctx, "Local", after), None);
    let nested = TypeRef::Named {
        qualifier: Box::new([]),
        name: Name::new("Box"),
        type_args: Box::new([named("Local")]),
        qualifier_args: Box::new([]),
        nullable: Nullability::Unknown,
    };
    assert!(scope::mentions_local_class(&ctx, &nested, inside));
    assert!(!scope::mentions_local_class(&ctx, &nested, after));
    let resolved = scope::resolve_in_method_scope(&ctx, &nested, true, inside);
    assert!(
        matches!(resolved.kind(ctx.db),TypeKind::Applied{args,..} if matches!(args.as_ref(),[TypeArg::Invariant(inner)] if matches!(inner.kind(ctx.db),TypeKind::Applied{base,..} if *base==local)))
    );
    assert!(scope::resolve_in_method_scope(&ctx, &nested, false, inside).has_error(ctx.db));
    assert!(scope::resolve_in_method_scope(&ctx, &nested, true, after).has_error(ctx.db));
}

#[test]
fn branch_scope_catch_and_member_resolution_prefer_nested_type_over_package_name() {
    let (mut fixture, file) =
        TestDb::single_java("class ErrorType {} class A { static class ErrorType {} void f() {} }");
    fixture.seal_workspace();
    let ctx = at(&fixture, file, ItemLoc::top_level(1), 1);
    let a = find_class(&ctx, "", "A");
    let inner =
        vlie_declaration_index::declared_nested_type_id_in(ctx.db, ctx.view, a, "ErrorType")
            .expect("nested");
    let top = find_class(&ctx, "", "ErrorType");
    assert_ne!(inner, top);
    assert_eq!(
        scope::resolve_qualifier_as_type_id(&ctx, "ErrorType", None),
        Some(inner)
    );
    assert_eq!(
        scope::resolve_callable_name_as_type_id(&ctx, "ErrorType", None),
        Some(inner)
    );
    let catch = scope::resolve_catch_type_ref(&ctx, &named("ErrorType"), None);
    assert!(matches!(catch.kind(ctx.db),TypeKind::Applied{base,..} if *base==inner));
    assert_eq!(catch.nullability(ctx.db), Nullability::NotNull);
    let member = scope::resolve_member_type_ref(&ctx, a, ctx.fim(), &named("ErrorType"));
    assert!(matches!(member.kind(ctx.db),TypeKind::Applied{base,..} if *base==inner));
    assert!(scope::resolve_catch_type_ref(&ctx, &named("Missing"), None).has_error(ctx.db));
    let qualified = TypeRef::named([Name::new("A")], Name::new("ErrorType"));
    assert!(
        matches!(scope::resolve_catch_type_ref(&ctx,&qualified,None).kind(ctx.db),TypeKind::Applied{base,..} if *base==inner)
    );
}

#[test]
fn branch_scope_type_variable_qualifier_uses_member_offering_bound() {
    let (mut fixture, file) = TestDb::single_java(
        "interface First { void first(); } interface Second { void second(); } class A<T extends First & Second> { void f() { T.first(); T.second(); T.missing(); } }",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 2);
    for name in ["first", "second", "missing"] {
        let call = expr(
            &ctx,
            |e| matches!(e,Expr::Call{method_name,..} if method_name==name),
        );
        let Expr::Call {
            receiver: Some(receiver),
            ..
        } = ctx.bwsm.body.exprs[call]
        else {
            panic!("qualified call")
        };
        let expected = match name {
            "first" => Some(find_class(&ctx, "", "First")),
            "second" => Some(find_class(&ctx, "", "Second")),
            _ => None,
        };
        assert_eq!(
            scope::type_var_qualifier_bound(&ctx, receiver, "T"),
            expected,
            "{name}"
        );
        assert_eq!(
            scope::type_var_qualifier_bound(&ctx, receiver, "Missing"),
            None
        );
    }
}

#[test]
fn branch_scope_narrower_bound_preserves_language_nullability_and_rigid_parameters() {
    use vlie_inference_context::utils::{CaptureMode, Narrower};
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    let (file, _) = fixture.add_java(
        "class A {} class B extends A {} class C {} class Generic<T extends A> { void f() {} }",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 3);
    let a = applied(ctx.db, find_class(&ctx, "", "A"), vec![]);
    let b = applied(ctx.db, find_class(&ctx, "", "B"), vec![]);
    let c = applied(ctx.db, find_class(&ctx, "", "C"), vec![]);
    let owner = find_class(&ctx, "", "Generic");
    let nullable_b = b.with_top_nullability(ctx.db, Nullability::Nullable);
    assert_eq!(
        scope::narrower_bound(&ctx, owner, b, a, CaptureMode::Java),
        Some(Narrower::Written)
    );
    assert_eq!(
        scope::narrower_bound(&ctx, owner, a, b, CaptureMode::Java),
        Some(Narrower::Declared)
    );
    assert_eq!(
        scope::narrower_bound(&ctx, owner, a, c, CaptureMode::Java),
        None
    );
    assert_eq!(
        scope::narrower_bound(&ctx, owner, nullable_b, a, CaptureMode::Java),
        Some(Narrower::Written)
    );
    assert_eq!(
        scope::narrower_bound(&ctx, owner, Type::new_error(ctx.db), a, CaptureMode::Java),
        Some(Narrower::Written)
    );
    let (mut kotlin, file) = TestDb::single_kotlin("class B\nfun f() {} ");
    kotlin.seal_workspace();
    let ctx = context(&kotlin, file, 1);
    let owner = find_class(&ctx, "", "B");
    let b = applied(ctx.db, owner, vec![]);
    let nullable = b.with_top_nullability(ctx.db, Nullability::Nullable);
    assert_eq!(
        scope::narrower_bound(&ctx, owner, nullable, b, CaptureMode::Kotlin),
        Some(Narrower::Declared)
    );
}

#[test]
fn branch_scope_reports_inaccessible_nested_type_and_instance_field_only_when_applicable() {
    let (mut fixture, file) = TestDb::single_java(
        "class Outer { private static class Hidden {} int instance; static int staticValue; } class Use { void f(Outer x) { int value = (x).instance; } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 1);
    let outer = find_class(&ctx, "", "Outer");
    let hidden =
        vlie_declaration_index::declared_nested_type_id_in(ctx.db, ctx.view, outer, "Hidden")
            .expect("nested class");
    let field = expr(&ctx, |e| matches!(e, Expr::FieldAccess { .. }));
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[field] else {
        panic!("field access")
    };
    let index = member_index(&ctx, outer, "instance");
    let static_index = member_index(&ctx, outer, "staticValue");
    scope::report_instance_field_through_type(&mut ctx, field, receiver, outer, index, "instance");
    assert!(ctx.in_progress.diagnostics.is_empty());
    ctx.in_progress.record_type_name(receiver, outer);
    scope::report_instance_field_through_type(
        &mut ctx,
        field,
        receiver,
        outer,
        static_index,
        "staticValue",
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
    scope::report_instance_field_through_type(&mut ctx, field, receiver, outer, index, "instance");
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::NonStaticReferenceFromStaticContext
    );
    scope::report_inaccessible_enclosing_type(&mut ctx, outer, field);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    scope::report_inaccessible_enclosing_type(&mut ctx, hidden, field);
    assert_eq!(
        ctx.in_progress.diagnostics[1].kind,
        DiagnosticKind::InaccessibleEnclosingType
    );
    scope::report_inaccessible_member(&mut ctx, field, outer, Visibility::Private, "secret".into());
    assert_eq!(
        ctx.in_progress.diagnostics[2].kind,
        DiagnosticKind::InaccessibleMember
    );
}

#[test]
fn branch_scope_qualified_super_reports_no_override_on_redundant_qualifier() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    let (file,_)=fixture.add_java("interface Root { default void f() {} } interface First extends Root {} interface Second extends First { default void f() {} } class A implements First,Second { void run() { First.super.f(); } }");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 3);
    let root = find_class(&ctx, "", "Root");
    let first = find_class(&ctx, "", "First");
    let first_ty = applied(ctx.db, first, vec![]);
    let call = expr(
        &ctx,
        |e| matches!(e,Expr::Call{method_name,..} if method_name=="f"),
    );
    let root_method = member_index(&ctx, root, "f");
    scope::report_overridden_default_super_call(&mut ctx, call, first_ty, (root, root_method));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn missing_method_declaration_mints_no_error_type_param_owner() {
    let (mut db, sf) = TestDb::single_java(
        "class Empty {
             int field = 0;
             void host() {
                 class Local { int f = 1; void ok() {} }
                 new Local().ok();
             }
         }",
    );
    db.seal_workspace();
    let db_ref = db.db();
    let file_id = sf.file_id(db_ref);
    let default_ctor = FunctionLoc::new(
        db_ref,
        file_id,
        Some(vlie_declaration_types::ItemLoc::top_level(0)),
        vlie_salsa::BodyOwner::DefaultConstructor,
        None,
    );
    let ctx_for_loc = |func| {
        let bwsm = vlie_hir_queries::function_body(db_ref, func);
        let fim = vlie_name_resolution::file_import_map(db_ref, sf);
        InferenceContext::new(db_ref, func, bwsm, fim)
    };
    let default_ctx = ctx_for_loc(default_ctor);
    assert!(
        vlie_inference_context::utils::declaring_method_type_param_owner(&default_ctx).is_none()
    );
    assert!(scope::own_type_param_owner(&default_ctx).is_none());

    // A field body and an out-of-range FunctionLoc member slot also return None.
    let field_loc = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    assert!(
        vlie_inference_context::utils::declaring_method_type_param_owner(&ctx_for_loc(field_loc))
            .is_none()
    );
    let stale_loc = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(0),
        99,
    );
    assert!(
        vlie_inference_context::utils::declaring_method_type_param_owner(&ctx_for_loc(stale_loc))
            .is_none()
    );

    // Local/anonymous class validation via HIR rejects fields and out-of-range slots.
    let host_loc = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(0),
        1,
    );
    let host_body = &vlie_hir_queries::function_body(db_ref, host_loc).body;
    let local_tid = vlie_hir_queries::local_class_type_id(db_ref, host_body, host_loc, 0)
        .expect("host declares Local");
    assert!(vlie_hir_queries::method_type_param_owner(db_ref, file_id, local_tid, 0).is_none());
    assert!(vlie_hir_queries::method_type_param_owner(db_ref, file_id, local_tid, 99).is_none());
    assert!(vlie_hir_queries::method_type_param_owner(db_ref, file_id, local_tid, 1).is_some());
}

#[test]
fn object_expression_method_owners_use_canonical_collector_slots() {
    use vlie_hir_queries::{InnerClass, InnerMember, InnerStep};
    let (mut fixture, file) = TestDb::single_kotlin(
        "open class Base\nopen class Other\nfun caller() {
             val obj = object {
                 fun <T : Base> pick(x: T): T = x
                 val separator: Int = 0
                 fun <T : Other> pick(tag: Int, x: T): T = x
             }
         }",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 2);
    let db = ctx.db;
    let class = InnerClass::Anonymous(0);
    let receiver = vlie_hir_queries::anonymous_class_type_id(db, ctx.func, 0);
    let mut owners = vec![];
    for (method, slot) in [(0, 0), (1, 2)] {
        let func = ctx.func.child(
            db,
            InnerStep {
                class,
                member: InnerMember::Method(method),
            },
        );
        let member_ctx = InferenceContext::new(
            db,
            func,
            vlie_hir_queries::function_body(db, func),
            vlie_name_resolution::file_import_map(db, file),
        );
        let expected =
            vlie_hir_queries::method_type_param_owner(db, file.file_id(db), receiver, slot)
                .expect("declared method owner");
        let actual = scope::own_type_param_owner(&member_ctx).expect("own type parameter owner");
        assert_eq!(actual, expected, "collector slot {slot}");
        assert!(
            matches!(actual.origin(db), vlie_salsa::DeclOrigin::InnerMethodTypeParams { member_index, .. } if member_index == slot)
        );
        owners.push(actual);
    }
    assert_ne!(owners[0], owners[1]);
}

#[test]
fn classifier_ambiguity_is_hidden_by_body_class_but_not_qualifier_type_parameter() {
    let mut fixture = TestDb::new();
    fixture.add_kotlin("package first\nclass Shared\nclass Unique");
    fixture.add_kotlin("package second\nclass Shared");
    let (file, _) = fixture.add_kotlin("import first.*\nimport second.*\nfun direct() { Shared(); Unique() }\nfun <Shared> generic() {}\nfun local() { class Shared; Shared() }");
    fixture.seal_workspace();
    let direct = context(&fixture, file, 0);
    assert!(scope::denotes_several_classifiers(&direct, "Shared", None));
    assert!(!scope::denotes_several_classifiers(&direct, "Unique", None));
    assert!(!scope::denotes_several_classifiers(
        &direct, "Missing", None
    ));
    let generic = context(&fixture, file, 1);
    assert!(scope::denotes_several_classifiers(&generic, "Shared", None));
    let local = context(&fixture, file, 2);
    let call = expr(
        &local,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "Shared"),
    );
    assert!(!scope::denotes_several_classifiers(
        &local,
        "Shared",
        local.expr_position(call)
    ));
}

#[test]
fn member_alias_expansion_respects_local_class_and_method_type_parameter_shadowing() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Target\nclass Owner { typealias Alias = Target; fun direct() { Alias() } fun <Alias> generic() {} fun local() { class Alias; Alias() } }",
    );
    fixture.seal_workspace();
    let direct = at(&fixture, file, ItemLoc::top_level(1), 1);
    let alias = named("Alias");
    let expanded = scope::member_alias_in_body(&direct, &alias, None).expect("member alias");
    assert!(matches!(expanded, TypeRef::Named { name, .. } if name.as_str() == "Target"));
    assert!(scope::member_alias_in_body(&direct, &named("Absent"), None).is_none());
    let generic = at(&fixture, file, ItemLoc::top_level(1), 2);
    assert!(scope::member_alias_in_body(&generic, &alias, None).is_none());
    let qualified = TypeRef::named([Name::new("Owner")], Name::new("Alias"));
    assert!(scope::member_alias_in_body(&generic, &qualified, None).is_some());
    let local = at(&fixture, file, ItemLoc::top_level(1), 3);
    let call = expr(
        &local,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "Alias"),
    );
    assert!(scope::member_alias_in_body(&local, &alias, local.expr_position(call)).is_none());
    let (mut java_fixture, java_file) = TestDb::single_java("class Owner { void f() {} }");
    java_fixture.seal_workspace();
    let java = context(&java_fixture, java_file, 0);
    assert!(scope::member_alias_in_body(&java, &alias, None).is_none());
}

#[test]
fn local_class_default_super_uses_the_local_enclosing_owner() {
    use vlie_hir_queries::{InnerClass, InnerMember, InnerStep};
    let (mut fixture, file) = TestDb::single_java(
        "interface Root<T> { default void read(T value) {} } interface Left extends Root<Integer> {} interface Right extends Root<Integer> { default void read(Integer value) {} } class Host { void outer() { class Local implements Left, Right { void f() { Left.super.read(1); } } } }",
    );
    fixture.add_java("package java.lang; public class Object {}");
    fixture.add_java("package java.lang; public class Integer extends Object {}");
    fixture.seal_workspace();
    let host = context(&fixture, file, 3);
    let db = host.db;
    let func = host.func.child(
        db,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Method(0),
        },
    );
    let mut ctx = InferenceContext::new(
        db,
        func,
        vlie_hir_queries::function_body(db, func),
        vlie_name_resolution::file_import_map(db, file),
    );
    let root = vlie_declaration_index::resolve_type_id(db, "", "Root").unwrap();
    let left = vlie_declaration_index::resolve_type_id(db, "", "Left").unwrap();
    let method = ctx
        .type_decl(root)
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == "read")
        .unwrap()
        .member_index;
    let call = expr(
        &ctx,
        |e| matches!(e,Expr::Call{method_name,..} if method_name.as_str()=="read"),
    );
    scope::report_overridden_default_super_call(
        &mut ctx,
        call,
        applied(db, left, vec![]),
        (root, method),
    );
    assert_eq!(
        ctx.in_progress
            .diagnostics
            .iter()
            .map(|d| d.kind)
            .collect::<Vec<_>>(),
        [vlie_diagnostics::DiagnosticKind::OverriddenDefaultSuperCall]
    );
}
