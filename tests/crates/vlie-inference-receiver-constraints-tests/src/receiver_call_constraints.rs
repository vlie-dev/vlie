// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod binding_reduction;
mod invocation_constraints;

use vlie_inference_constraints::{Bound, BoundKind};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_receiver_constraints::receiver_call_constraints::{
    extract_postponed_bindings, extract_postponed_from_expected, get_class_at,
};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

// Reach both polarities and invariant constraints through the same public
// entry point that reduces a builder call's arguments.
fn extract_argument_relation<'db>(
    ctx: &InferenceContext<'db>,
    parameter: Type<'db>,
    argument: Type<'db>,
    relation: BoundKind,
    out: &mut Vec<(InferVarId, Bound<'db>)>,
) {
    let db = ctx.db;
    let wrap = |ty| match relation {
        BoundKind::Lower => ty,
        BoundKind::Upper => Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([ty]),
                ret: Type::new_unit(db),
                suspend: false,
            },
            Nullability::NotNull,
        ),
        BoundKind::Equal => Type::new(
            db,
            TypeKind::Applied {
                base: vlie_salsa::TypeId::new(
                    db,
                    vlie_salsa::DeclOrigin::Error,
                    vlie_salsa::FqName::from_segments("test", &["Invariant"]),
                ),
                args: Box::new([TypeArg::Invariant(ty)]),
                outer: None,
            },
            Nullability::NotNull,
        ),
    };
    extract_postponed_bindings(ctx, wrap(parameter), wrap(argument), out);
}

#[test]
fn get_class_keeps_non_class_declared_results() {
    let (mut fixture, source) = TestDb::single_java("class A { void use() {} }");
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let ty = Type::new_primitive(ctx.db, vlie_type_model::PrimitiveType::Int);
    assert_eq!(get_class_at(&ctx, ty, Type::new_error(ctx.db)), ty);
}

#[test]
fn inference_diagnostics_choose_language_and_explicit_bound_failure() {
    use vlie_diagnostics::DiagnosticKind as K;
    use vlie_hir_queries::Expr;
    use vlie_inference_receiver_constraints::receiver_call_constraints::{
        report_inference_failure, report_target_contradiction,
    };
    let (mut fixture, source) =
        TestDb::single_java("class A { void use() { call(1); this.<Integer>call(); } }");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Call {
                method_name,
                type_args,
                ..
            } if method_name.as_str() == "call" => Some((id, !type_args.is_empty())),
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), 2);
    for (id, explicit) in calls {
        report_inference_failure(&mut ctx, id, true);
        assert_eq!(
            ctx.in_progress.diagnostics.last().unwrap().kind,
            if explicit {
                K::ExplicitTypeArgumentsOutsideBounds
            } else {
                K::InferredTypeViolatesBounds
            },
            "explicit={explicit}"
        );
        report_inference_failure(&mut ctx, id, false);
        assert_eq!(
            ctx.in_progress.diagnostics.last().unwrap().kind,
            K::IncompatibleInferenceBounds,
            "explicit={explicit}"
        );
        report_target_contradiction(&mut ctx, id);
        assert_eq!(
            ctx.in_progress.diagnostics.last().unwrap().kind,
            K::IncompatibleInferenceBounds
        );
        let diagnostic = ctx.in_progress.diagnostics.last().unwrap();
        if explicit {
            assert!(ctx.java_sites().invocation_position_in_body(&id).is_none());
            assert_eq!(diagnostic.reported_at(), diagnostic.range.start());
        } else {
            let expected = ctx
                .java_sites()
                .invocation_position_in_body(&id)
                .copied()
                .expect("written parenthesis");
            assert_eq!(diagnostic.reported_at(), expected);
            assert_ne!(diagnostic.reported_at(), diagnostic.range.start());
        }
    }
    let block = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Block { .. }).then_some(id))
        .unwrap();
    assert!(
        ctx.java_sites()
            .invocation_position_in_body(&block)
            .is_none()
    );
    report_target_contradiction(&mut ctx, block);
    let fallback = ctx.in_progress.diagnostics.last().unwrap();
    assert_eq!(fallback.reported_at(), fallback.range.start());
    let (mut fixture, source) = TestDb::single_kotlin("fun use() = call()");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let id = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Call { .. }).then_some(id))
        .unwrap();
    report_inference_failure(&mut ctx, id, false);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        K::KIncompatibleInferenceBounds
    );
    report_inference_failure(&mut ctx, id, true);
    assert_eq!(
        ctx.in_progress.diagnostics[1].kind,
        K::KInferredTypeViolatesBounds
    );
}

#[test]
fn inline_self_recursion_records_only_the_resolved_enclosing_function() {
    use vlie_hir_queries::Expr;
    use vlie_inference_receiver_constraints::receiver_call_constraints::check_self_recursion;
    use vlie_name_resolution::ResolvedName;
    let (mut fixture, source) = TestDb::single_kotlin("inline fun use() { use() }");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let id = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Call { .. }).then_some(id))
        .unwrap();
    let own = ResolvedName::TopLevelFn {
        file: ctx.file,
        item_index: 0,
    };
    let other = ResolvedName::TopLevelFn {
        file: ctx.file,
        item_index: 1,
    };
    check_self_recursion(&mut ctx, id, &other);
    assert!(ctx.in_progress.self_recursive_calls.is_empty());
    assert!(ctx.in_progress.diagnostics.is_empty());
    check_self_recursion(&mut ctx, id, &own);
    assert!(ctx.in_progress.self_recursive_calls.contains(&id));
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        vlie_diagnostics::DiagnosticKind::KRecursionInInline
    );
}

#[test]
fn get_class_result_projects_receiver_erasure_as_an_extends_argument() {
    use vlie_hir_queries::Expr;
    use vlie_inference_receiver_constraints::receiver_call_constraints::java_get_class_result;
    use vlie_type_model::InferTy;
    let (mut fixture, source) =
        TestDb::single_java("class A<T> { void use(A<T> value) { value.getClass(); } }");
    fixture.add_java("package java.lang; public class Object {} ");
    fixture.add_java("package java.lang; public class Class<T> {} ");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let receiver = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(_, expr)| match expr {
            Expr::Call {
                method_name,
                receiver,
                ..
            } if method_name.as_str() == "getClass" => *receiver,
            _ => None,
        })
        .unwrap();
    let db = ctx.db;
    let applied = |package, name, args| {
        Type::new(
            db,
            TypeKind::Applied {
                base: vlie_declaration_index::resolve_type_id_from(db, ctx.file, package, name)
                    .unwrap(),
                args,
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let declared = applied("java.lang", "Class", Box::new([TypeArg::Star]));
    let object = applied("java.lang", "Object", Box::new([]));
    let site = applied("", "A", Box::new([TypeArg::Invariant(object)]));
    ctx.in_progress
        .record_expr(receiver, InferTy::Resolved(site));
    let InferTy::Resolved(projected) =
        java_get_class_result(&ctx, Some(receiver), InferTy::Resolved(declared))
    else {
        panic!("expected Class")
    };
    let TypeKind::Applied { args, .. } = projected.kind(db) else {
        panic!("expected class type")
    };
    let [TypeArg::Covariant(erased)] = args.as_ref() else {
        panic!("expected extends bound")
    };
    let TypeKind::Applied { base, args, .. } = erased.kind(db) else {
        panic!("expected erased receiver")
    };
    assert_eq!(base.fqn_ref(db).class_path[0].as_str(), "A");
    assert!(args.is_empty() || args.iter().all(|arg| matches!(arg, TypeArg::Star)));
}

#[test]
fn extension_receiver_reads_source_functions_and_rejects_non_functions() {
    use vlie_inference_receiver_constraints::receiver_call_constraints::extension_receiver;
    use vlie_inference_type_attribution::invocation_types::ExtensionReceiver;
    use vlie_name_resolution::ResolvedName;
    let (mut fixture, source) = TestDb::single_kotlin(
        "class A\nfun A.ext() {}\nfun plain() {}\nval property: Int = 0\nfun use() {} ",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let function = vlie_hir_queries::file_functions(db, source)
        .last()
        .copied()
        .unwrap();
    let ctx = vlie_inference_context::context::InferenceContext::new(
        db,
        function,
        vlie_hir_queries::function_body(db, function),
        vlie_name_resolution::file_import_map(db, source),
    );
    let resolved = |item_index| ResolvedName::TopLevelFn {
        file: ctx.file,
        item_index,
    };
    assert!(
        matches!(extension_receiver(&ctx,&resolved(1)),ExtensionReceiver::Source(Some(classes)) if !classes.is_empty())
    );
    assert!(matches!(
        extension_receiver(&ctx, &resolved(2)),
        ExtensionReceiver::Source(None)
    ));
    assert!(matches!(
        extension_receiver(&ctx, &resolved(3)),
        ExtensionReceiver::NotAFunction
    ));
    assert!(matches!(
        extension_receiver(&ctx, &resolved(100)),
        ExtensionReceiver::NotAFunction
    ));
    assert!(matches!(
        extension_receiver(&ctx, &ResolvedName::Error),
        ExtensionReceiver::NotAFunction
    ));
}

#[test]
fn java_erases_unbounded_and_dependent_parameters_only_for_unchecked_calls() {
    use vlie_hir_queries::Expr;
    use vlie_inference_receiver_constraints::receiver_call_constraints::{
        erased_type_params, resolve_unchecked_unbounded,
    };
    let (mut fixture, source) = TestDb::single_java(
        "class Bound {} class Generic<T extends Bound,U> { void use() { call(); } }",
    );
    fixture.add_java("package java.lang; public class Object {}");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let class = |package, name| {
        vlie_declaration_index::resolve_type_id_from(db, ctx.file, package, name).unwrap()
    };
    let owner = class("", "Generic");
    let nominal = |base| {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let bound = nominal(class("", "Bound"));
    let object = nominal(class("java.lang", "Object"));
    let parameter = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let erasures = erased_type_params(&ctx, owner);
    assert_eq!(erasures.len(), 2);
    assert_eq!(erasures[0].kind(db), bound.kind(db));
    assert_eq!(erasures[1].kind(db), object.kind(db));
    assert!(erased_type_params(&ctx, class("", "Bound")).is_empty());
    let call = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Call { .. }).then_some(id))
        .unwrap();
    let input = [None, None, None, Some(object)];
    let bounds = [Some(bound), Some(parameter), None, Some(bound)];
    let mut solved = [object; 4];
    resolve_unchecked_unbounded(&ctx, call, owner, &input, &bounds, &mut solved);
    assert_eq!(solved, [object; 4]);
    ctx.unchecked_reduction_invocations.insert(call);
    resolve_unchecked_unbounded(&ctx, call, owner, &input, &bounds, &mut solved);
    assert_eq!(solved[0], bound);
    assert_eq!(solved[1], erasures[0]);
    assert_eq!(solved[2].kind(db), object.kind(db));
    assert_eq!(solved[3], object);
}

#[test]
fn member_recursion_and_extension_dispatch_use_enclosing_owner() {
    use vlie_hir_queries::Expr;
    use vlie_inference_receiver_constraints::receiver_call_constraints::{
        check_self_recursion, record_dispatch_receiver,
    };
    use vlie_name_resolution::ResolvedName;
    let (mut fixture, source) =
        TestDb::single_kotlin("class A { fun B.ext() { ext() }; fun use() { ext() } } class B");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let owner = vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", "A").unwrap();
    let other = vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", "B").unwrap();
    let index = ctx.func.member(db).unwrap();
    let call = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Call { .. }).then_some(id))
        .unwrap();
    let selected = ResolvedName::Extension {
        receiver: owner,
        member_index: index,
    };
    for wrong in [
        ResolvedName::Member {
            owner: other,
            member_index: index,
        },
        ResolvedName::Member {
            owner,
            member_index: index + 10,
        },
    ] {
        check_self_recursion(&mut ctx, call, &wrong);
        assert!(
            !ctx.in_progress.self_recursive_calls.contains(&call),
            "{wrong:?}"
        );
    }
    check_self_recursion(&mut ctx, call, &selected);
    assert!(ctx.in_progress.self_recursive_calls.contains(&call));
    assert!(
        ctx.in_progress.diagnostics.is_empty(),
        "ordinary recursion is valid"
    );
    let wrong = Type::new(
        db,
        TypeKind::Applied {
            base: other,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let use_function = vlie_hir_queries::file_functions(db, source)[1];
    let mut use_context = vlie_inference_context::context::InferenceContext::new(
        db,
        use_function,
        vlie_hir_queries::function_body(db, use_function),
        vlie_name_resolution::file_import_map(db, source),
    );
    let invocation = use_context
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Call { .. }).then_some(id))
        .unwrap();
    record_dispatch_receiver(&mut use_context, invocation, &selected, Some(wrong));
    let recorded = use_context.in_progress.dispatch_receiver_types[&invocation];
    assert!(
        matches!(recorded.kind(db), TypeKind::Applied { base, .. } if *base == owner),
        "recorded {:?}",
        recorded.kind(db)
    );
}

#[test]
fn inner_constructor_uses_written_or_implicit_enclosing_instance() {
    use vlie_hir_queries::Expr;
    use vlie_inference_receiver_constraints::receiver_call_constraints::kotlin_constructor_outer;
    use vlie_type_model::InferTy;
    let (mut fixture, source) = TestDb::single_kotlin(
        "class Outer<T> { inner class Inner; class Nested; fun use(other: Outer<T>) { other.Inner(); Inner(); Nested() } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = crate::context(db, source);
    let outer = vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", "Outer").unwrap();
    let inner =
        vlie_declaration_index::declared_nested_type_id_in(db, ctx.view, outer, "Inner").unwrap();
    let nested =
        vlie_declaration_index::declared_nested_type_id_in(db, ctx.view, outer, "Nested").unwrap();
    let parameter = Type::new(
        db,
        TypeKind::TypeParam {
            owner: outer,
            index: 0,
        },
        Nullability::NotNull,
    );
    let outer_type = Type::new(
        db,
        TypeKind::Applied {
            base: outer,
            args: Box::new([TypeArg::Invariant(parameter)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let (explicit, qualifying) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Call {
                receiver: Some(receiver),
                method_name,
                ..
            } if method_name.as_str() == "Inner" => Some((id, *receiver)),
            _ => None,
        })
        .unwrap();
    let bare = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Call {
                receiver: None,
                method_name,
                ..
            } if method_name.as_str() == "Inner" => Some(id),
            _ => None,
        })
        .unwrap();
    ctx.in_progress
        .record_expr(qualifying, InferTy::Resolved(outer_type));
    let actual = kotlin_constructor_outer(&ctx, explicit, inner).expect("written outer instance");
    assert_eq!(actual.kind(db), outer_type.kind(db));
    let implicit = kotlin_constructor_outer(&ctx, bare, inner).expect("implicit outer instance");
    assert_eq!(implicit.kind(db), outer_type.kind(db));
    assert_eq!(kotlin_constructor_outer(&ctx, bare, nested), None);
}

#[test]
fn constructor_access_diagnostic_names_constructor_and_language() {
    use vlie_diagnostics::DiagnosticKind as K;
    use vlie_hir_queries::Expr;
    use vlie_inference_receiver_constraints::receiver_call_constraints::report_inaccessible_constructor;
    for (java, source, expected) in [
        (
            true,
            "class A { void use() { new A(); } }",
            K::InaccessibleMember,
        ),
        (false, "class A\nfun use() = A()", K::KInvisibleReference),
    ] {
        let (mut fixture, source) = if java {
            TestDb::single_java(source)
        } else {
            TestDb::single_kotlin(source)
        };
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = crate::context(db, source);
        let class = vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", "A").unwrap();
        let expr = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| {
                matches!(expr, Expr::Call { .. } | Expr::New { .. }).then_some(id)
            })
            .unwrap();
        report_inaccessible_constructor(&mut ctx, expr, class, vlie_item_tree::Visibility::Private);
        assert_eq!(ctx.in_progress.diagnostics[0].kind, expected);
    }
}

#[test]
fn source_member_extension_receiver_reads_enclosing_bounds_and_ignores_properties() {
    use vlie_inference_receiver_constraints::receiver_call_constraints::extension_receiver;
    use vlie_inference_type_attribution::invocation_types::ExtensionReceiver;
    use vlie_name_resolution::ResolvedName;
    let (mut fixture, source) = TestDb::single_kotlin(
        "open class Base\nclass Holder<T: Base> { fun T.ext() {}; fun plain() {}; val T.property: Int get() = 0 }\nfun use() {}",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let function = vlie_hir_queries::file_functions(db, source)
        .last()
        .copied()
        .unwrap();
    let ctx = vlie_inference_context::context::InferenceContext::new(
        db,
        function,
        vlie_hir_queries::function_body(db, function),
        vlie_name_resolution::file_import_map(db, source),
    );
    let owner = vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", "Holder").unwrap();
    let base = vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", "Base").unwrap();
    let member_index = |name| {
        ctx.type_decl(owner)
            .members(db)
            .iter()
            .find(|member| member.name.as_str() == name)
            .unwrap()
            .member_index
    };
    let extension = ResolvedName::Member {
        owner,
        member_index: member_index("ext"),
    };
    match extension_receiver(&ctx, &extension) {
        ExtensionReceiver::Source(Some(classes)) | ExtensionReceiver::Library(Some(classes)) => {
            assert!(classes.contains(&base), "bound of enclosing type parameter");
        }
        _ => panic!("member extension has a receiver bound"),
    }
    let plain = ResolvedName::Member {
        owner,
        member_index: member_index("plain"),
    };
    assert!(matches!(
        extension_receiver(&ctx, &plain),
        ExtensionReceiver::Source(None) | ExtensionReceiver::Library(None)
    ));
    let property = ResolvedName::Member {
        owner,
        member_index: member_index("property"),
    };
    assert!(matches!(
        extension_receiver(&ctx, &property),
        ExtensionReceiver::NotAFunction
    ));
    assert!(matches!(
        extension_receiver(
            &ctx,
            &ResolvedName::Member {
                owner,
                member_index: u32::MAX
            }
        ),
        ExtensionReceiver::NotAFunction
    ));
}

#[test]
fn get_class_erases_array_type_parameter_capture_and_intersection() {
    let (mut fixture, source) = TestDb::single_java(
        "class A<T extends Bound & Face> { void use() {} } class Bound {} interface Face {}",
    );
    fixture.add_java("package java.lang; public class Object {}");
    fixture.add_java("package java.lang; public class Class<T> {}");
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let base = |package, name| {
        vlie_declaration_index::resolve_type_id_from(db, ctx.file, package, name).unwrap()
    };
    let applied = |base, args| {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args,
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let declared = applied(base("java.lang", "Class"), Box::new([TypeArg::Star]));
    let bound = applied(base("", "Bound"), Box::new([]));
    let face = applied(base("", "Face"), Box::new([]));
    let owner = base("", "A");
    let param = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let intersection = Type::new(
        db,
        TypeKind::Intersection(Box::new([bound, face])),
        Nullability::NotNull,
    );
    let capture = Type::new(
        db,
        TypeKind::Captured {
            owner,
            index: 0,
            upper: intersection,
            lower: None,
            site: vlie_type_model::CaptureSite::Expression(0),
            siblings: Box::new([]),
        },
        Nullability::NotNull,
    );
    let array = |elem| Type::new(db, TypeKind::Array(elem), Nullability::NotNull);
    for (site, expected) in [
        (param, bound),
        (intersection, bound),
        (capture, bound),
        (array(param), array(bound)),
    ] {
        let result = get_class_at(&ctx, declared, site);
        let TypeKind::Applied { args, .. } = result.kind(db) else {
            panic!("Class")
        };
        let [TypeArg::Covariant(erased)] = args.as_ref() else {
            panic!("extends bound")
        };
        assert_eq!(erased.kind(db), expected.kind(db));
    }
}
