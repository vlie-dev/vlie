// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use attribution::member_type_projection as members;
use vlie_declaration_index::{KotlinApiUseSite, TypeParameterScope};
use vlie_declaration_types::{DeclKind, FieldScope};
use vlie_diagnostics::DiagnosticKind as D;
use vlie_inference_context::context::BodyTypeName;
use vlie_item_tree::{MemberItem, Modifiers};
use vlie_test_mocks::body_inference::{MockBodyType, with_body_types};

#[test]
fn branch_capture_projection_terminates_self_referential_bound_at_wildcard_or_object() {
    use members::{CaptureProjector, invocation_capture};
    use vlie_type_model::{CaptureBounds, CaptureSite};
    let (mut fixture, file) = TestDb::single_java("class Owner<T> { void f(){} } class Box<T>{}");
    fixture.add_java("package java.lang; public class Object {}");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let db = ctx.db;
    let owner = vlie_declaration_index::resolve_type_id(db, "", "Owner").expect("Owner");
    let box_id = vlie_declaration_index::resolve_type_id(db, "", "Box").expect("Box");
    let self_bound = Type::capture_self_placeholder(db, owner, 0);
    let upper = applied(db, box_id, vec![TypeArg::Invariant(self_bound)]);
    let capture = Type::capture_group(
        db,
        owner,
        CaptureSite::Receiver,
        &[CaptureBounds {
            index: 0,
            upper,
            lower: None,
        }],
        Nullability::Unknown,
    )[0];
    let mut projector = CaptureProjector {
        db,
        view: ctx.view,
        project: &invocation_capture,
        mentions_memo: Default::default(),
    };
    let mut within = vec![];
    let projected =
        projector.project_captures_inner(capture, &mut within, 0, &mut Default::default());
    assert_eq!(projected, applied(db, box_id, vec![TypeArg::Star]));
    assert!(within.is_empty());
    let mut within = vec![capture];
    let object = projector.project_captures_inner(capture, &mut within, 0, &mut Default::default());
    assert!(object.is_bare(db, vlie_salsa::WellKnownType::JavaLangObject));
    assert_eq!(within, [capture]);
}

#[test]
fn branch_qualifier_paths_separate_package_chain_and_actual_receiver() {
    let mut fixture = TestDb::new();
    fixture.add_java("package p.q; public class Target { public static int field; }");
    let (file,_)=fixture.add_java("class Main { int field; void f() { int x=p.q.Target.field; int y=get().field; } Main get(){return this;} }");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(0), 1);
    let ctx = InferenceContext::new(
        db,
        func,
        vlie_hir_queries::function_body(db, func),
        vlie_name_resolution::file_import_map(db, file),
    );
    let target = vlie_declaration_index::resolve_type_id(ctx.db, "p.q", "Target").expect("Target");
    let chain = expression(
        &ctx,
        |e| matches!(e,Expr::FieldAccess{name,..} if name.as_str()=="Target"),
    );
    assert_eq!(
        members::qualified_package_type_id(&ctx, chain),
        Some(target)
    );
    assert_eq!(
        members::qualifier_prefix_package(&ctx, chain).as_deref(),
        Some("p.q.Target")
    );
    let real = expression(
        &ctx,
        |e| matches!(e,Expr::FieldAccess{receiver,..} if matches!(ctx.bwsm.body.exprs[*receiver],Expr::Call{..})),
    );
    assert_eq!(members::qualifier_prefix_package(&ctx, real), None);
    assert_eq!(members::qualified_package_type_id(&ctx, real), None);
    assert_eq!(
        members::path_scope(&ctx, chain),
        ctx.bwsm.scopes.scope_of(chain)
    );
}

#[test]
fn branch_capture_projection_descends_outer_function_array_and_flexible_bounds() {
    use members::{CaptureProjector, invocation_capture};
    use vlie_type_model::{CaptureBounds, CaptureSite};
    let (mut fixture, file) = TestDb::single_java(
        "class Outer<T> { void f(){} class Inner<U>{} } class Box<T>{} class Value{}",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let db = ctx.db;
    let id = |name| vlie_declaration_index::resolve_type_id(db, "", name).expect("class");
    let owner = id("Outer");
    let box_id = id("Box");
    let value = applied(db, id("Value"), vec![]);
    let nested = vlie_declaration_index::declared_nested_type_id_in(db, ctx.view, owner, "Inner")
        .expect("Inner");
    let selected = Type::capture_group(
        db,
        owner,
        CaptureSite::Receiver,
        &[CaptureBounds {
            index: 0,
            upper: value,
            lower: None,
        }],
        Nullability::Unknown,
    )[0];
    let wrap = |arg| applied(db, box_id, vec![arg]);
    let unselected = Type::capture_group(
        db,
        box_id,
        CaptureSite::Expression(0),
        &[CaptureBounds {
            index: 0,
            upper: wrap(TypeArg::Invariant(selected)),
            lower: Some(selected),
        }],
        Nullability::Unknown,
    )[0];
    let outer = applied(db, owner, vec![TypeArg::Invariant(selected)]);
    let inner = Type::new(
        db,
        TypeKind::Applied {
            base: nested,
            args: Box::new([TypeArg::Invariant(unselected)]),
            outer: Some(outer),
        },
        Nullability::NotNull,
    );
    let array = Type::new(db, TypeKind::Array(inner), Nullability::NotNull);
    let flexible = Type::new(
        db,
        TypeKind::Flexible {
            lower: array,
            upper: array.with_top_nullability(db, Nullability::Nullable),
        },
        Nullability::Unknown,
    );
    let whole = function(db, Some(flexible), &[selected], inner);
    let mut projector = CaptureProjector {
        db,
        view: ctx.view,
        project: &invocation_capture,
        mentions_memo: Default::default(),
    };
    let mut memo = Default::default();
    let mut active = vec![];
    let actual = projector.project_captures_inner(whole, &mut active, 0, &mut memo);
    let TypeKind::Function {
        receiver: Some(recv),
        params,
        ret,
        ..
    } = actual.kind(db)
    else {
        panic!("function")
    };
    assert_eq!(params.as_ref(), [value]);
    let TypeKind::Applied {
        outer: Some(projected_outer),
        args,
        ..
    } = ret.kind(db)
    else {
        panic!("inner")
    };
    assert_eq!(
        *projected_outer,
        applied(db, owner, vec![TypeArg::Covariant(value)])
    );
    let [TypeArg::Invariant(remaining)] = args.as_ref() else {
        panic!("unselected capture")
    };
    assert!(
        matches!(remaining.kind(db),TypeKind::Captured{site:CaptureSite::Expression(0),upper,lower:None,..} if *upper==wrap(TypeArg::Covariant(value)))
    );
    let TypeKind::Flexible { lower, upper } = recv.kind(db) else {
        panic!("flexible receiver")
    };
    assert!(matches!(lower.kind(db),TypeKind::Array(elem) if *elem==*ret));
    assert!(matches!(upper.kind(db),TypeKind::Array(elem) if *elem==*ret));
    assert_eq!(upper.nullability(db), Nullability::Nullable);
    assert!(active.is_empty());
    assert_eq!(
        projector.project_captures_inner(whole, &mut active, 0, &mut memo),
        actual
    );
    assert_eq!(
        projector.project_captures_inner(whole, &mut active, members::MAX_DEPTH, &mut memo),
        whole
    );
}

#[test]
fn branch_diamond_non_generic_reports_only_resolved_java_class_and_inaccessible_member_uses_language()
 {
    let (mut fixture, file) = TestDb::single_java(
        "class Plain {} class Generic<T> {} class Use { void f() { new Plain<>(); } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 2);
    let db = ctx.db;
    let creation = expression(&ctx, |e| matches!(e, Expr::New { .. }));
    let plain = vlie_declaration_index::resolve_type_id(db, "", "Plain").expect("Plain");
    let generic = vlie_declaration_index::resolve_type_id(db, "", "Generic").expect("Generic");
    let p = applied(db, plain, vec![]);
    let g = applied(db, generic, vec![]);
    members::report_diamond_on_non_generic(&mut ctx, creation, p, false);
    members::report_diamond_on_non_generic(&mut ctx, creation, g, true);
    members::report_diamond_on_non_generic(&mut ctx, creation, int(db), true);
    assert!(ctx.in_progress.diagnostics.is_empty());
    members::report_diamond_on_non_generic(&mut ctx, creation, p, true);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        D::DiamondInferenceFailure
    );
    let range = ctx.expr_diagnostic_range(creation);
    members::report_inaccessible_member_at(
        &mut ctx,
        range,
        plain,
        Visibility::Private,
        "member".into(),
    );
    assert_eq!(ctx.in_progress.diagnostics[1].kind, D::InaccessibleMember);

    let (mut kotlin, kfile) = TestDb::single_kotlin("class Plain\nfun f(){ Plain() }");
    kotlin.seal_workspace();
    let mut kctx = context(&kotlin, kfile, 1);
    let id = vlie_declaration_index::resolve_type_id(kctx.db, "", "Plain").expect("Plain");
    let ty = applied(kctx.db, id, vec![]);
    let call = expression(&kctx, |e| matches!(e, Expr::Call { .. }));
    let range = kctx.expr_diagnostic_range(call);
    members::report_diamond_on_non_generic(&mut kctx, call, ty, true);
    assert!(kctx.in_progress.diagnostics.is_empty());
    members::report_inaccessible_member_at(
        &mut kctx,
        range,
        id,
        Visibility::Private,
        "member".into(),
    );
    assert_eq!(kctx.in_progress.diagnostics[0].kind, D::KInvisibleReference);
}

#[test]
fn branch_star_bound_and_raw_class_substitution_preserve_full_declared_bounds() {
    let (mut fixture, file) = TestDb::single_java(
        "interface One {} interface Two {} class Box<A extends One & Two,B> { void f() {} }",
    );
    fixture.add_java("package java.lang; public class Object {}");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 2);
    let db = ctx.db;
    let id = |name| vlie_declaration_index::resolve_type_id(db, "", name).expect("class");
    let owner = id("Box");
    let one = id("One");
    let two = id("Two");
    let bound = vlie_inference_context::utils::star_capture_bound_in_mode(
        &ctx,
        owner,
        0,
        &[TypeArg::Star, TypeArg::Star],
        vlie_inference_context::utils::CaptureMode::Java,
    );
    let TypeKind::Intersection(parts) = bound.kind(db) else {
        panic!("two bounds")
    };
    assert!(
        parts
            .iter()
            .any(|ty| matches!(ty.kind(db),TypeKind::Applied{base,..} if *base==one))
    );
    assert!(
        parts
            .iter()
            .any(|ty| matches!(ty.kind(db),TypeKind::Applied{base,..} if *base==two))
    );
    let unconstrained = vlie_inference_context::utils::star_capture_bound_in_mode(
        &ctx,
        owner,
        1,
        &[TypeArg::Star, TypeArg::Star],
        vlie_inference_context::utils::CaptureMode::Java,
    );
    assert!(unconstrained.is_bare(db, vlie_salsa::WellKnownType::JavaLangObject));
    let var = |owner, index| {
        Type::new(
            db,
            TypeKind::TypeParam { owner, index },
            Nullability::Unknown,
        )
    };
    let templated = applied(
        db,
        owner,
        vec![
            TypeArg::Invariant(var(owner, 0)),
            TypeArg::Invariant(var(owner, 1)),
        ],
    );
    let ty = applied(db, one, vec![]);
    let projected = members::substitute_class_type_params(&ctx, owner, templated, &[ty]);
    assert!(
        matches!(projected.kind(db),TypeKind::Applied{args,..} if matches!(args.as_ref(),[TypeArg::Invariant(x),TypeArg::Invariant(y)] if x.with_nullability_stripped(db)==ty.with_nullability_stripped(db)&&y.is_bare(db,vlie_salsa::WellKnownType::JavaLangObject)))
    );
    assert_eq!(
        members::substitute_class_type_params(&ctx, owner, var(two, 0), &[]),
        var(two, 0)
    );
}

#[test]
fn branch_top_level_and_member_return_types_consume_only_selected_implicit_body() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Owner { fun omitted() = 2; fun block(){} }\nfun omitted() = 1\nfun block(){}\nval property=4\nfun use(){}",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 4);
    let db = ctx.db;
    let top = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(1), 0);
    let member = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(0), 0);
    let owner = vlie_declaration_index::resolve_type_id(db, "", "Owner").expect("Owner");
    let id = file.file_id(db);
    let long = Type::new_primitive(db, P::Long);
    with_body_types(
        db,
        &[
            (top, MockBodyType::Primitive(P::Long)),
            (member, MockBodyType::Primitive(P::Long)),
        ],
        || {
            assert_eq!(
                members::top_level_fn_return_type(&ctx, id, 1),
                InferTy::Resolved(long)
            );
            assert!(
                matches!(members::top_level_fn_return_type(&ctx,id,2),InferTy::Resolved(t) if t==ctx.unit_type())
            );
            assert!(
                matches!(members::top_level_fn_return_type(&ctx,id,3),InferTy::Resolved(t) if t.has_error(db))
            );
            let (_, result, static_, index) =
                attribution::functional_targets::member_signature_direct(&ctx, owner, "omitted")
                    .expect("method");
            assert_eq!(result.probe(), long);
            assert_eq!(index, Some(0));
            assert!(!static_);
            let (probe, _) = ctx.fixup_with_lowering_facts(
                vec![],
                |_, _| vec![],
                |_| vlie_inference_context::state::BodyLoweringFacts::empty(),
            );
            assert!(probe.implicit_returns_read().contains(&top));
            assert!(!probe.implicit_returns_read().contains(&member));
            let selected = context(&fixture, file, 4);
            let (_, result, _, _) = attribution::functional_targets::member_signature_direct(
                &selected, owner, "omitted",
            )
            .expect("method");
            assert_eq!(result.read(&selected), long);
            let (selected, _) = selected.fixup_with_lowering_facts(
                vec![],
                |_, _| vec![],
                |_| vlie_inference_context::state::BodyLoweringFacts::empty(),
            );
            assert_eq!(selected.implicit_returns_read(), [member]);
        },
    );
    let unscripted = context(&fixture, file, 4);
    assert!(
        matches!(members::top_level_fn_return_type(&unscripted,id,1),InferTy::Resolved(t) if t.has_error(db))
    );
}

#[test]
fn branch_sealed_leaves_and_local_class_shape_resolve_only_matching_objects() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "sealed interface Root\nsealed interface Mid : Root\nobject Leaf: Mid\nobject Other : Root\nclass Concrete : Root\nfun f() { class Local { var value=1 }; Local() }",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 5);
    let db = ctx.db;
    let id = |name| vlie_declaration_index::resolve_type_id(db, "", name).expect("class");
    assert_eq!(
        members::sealed_object_leaves(&ctx, id("Root"), "Leaf"),
        [id("Leaf")]
    );
    assert_eq!(
        members::sealed_object_leaves(&ctx, id("Root"), "Other"),
        [id("Other")]
    );
    assert!(members::sealed_object_leaves(&ctx, id("Root"), "Concrete").is_empty());
    assert!(members::sealed_object_leaves(&ctx, id("Leaf"), "Leaf").is_empty());
    let local =
        vlie_hir_queries::local_class_type_id(db, &ctx.bwsm.body, ctx.func, 0).expect("local");
    assert_eq!(
        members::stability_class_shape(&ctx, local).0,
        DeclKind::Class
    );
    assert!(members::declares_value_named(&ctx, local, "value"));
    assert!(members::is_instance_member(&ctx, local, 0));
    assert_eq!(
        members::kotlin_property_mutability(&ctx, local, 0),
        Some(true)
    );
    assert_eq!(
        members::member_visibility_and_name(&ctx, local, 0)
            .expect("local property")
            .1
            .as_str(),
        "value"
    );
    assert!(!members::is_instance_member(&ctx, local, u32::MAX));
    let (kind, modifiers) = members::stability_class_shape(&ctx, id("Concrete"));
    assert_eq!(kind, DeclKind::Class);
    assert!(!modifiers.contains(Modifiers::OPEN));
}

#[test]
fn branch_declared_hierarchy_and_receiver_args_retain_generic_supertype_arguments() {
    let (mut fixture, file) = TestDb::single_java(
        "interface Face<T> {} class Base<T> {} class Child<T> extends Base<T> implements Face<T> { void f(){} } class Broken extends Missing { void f(){} }",
    );
    fixture.add_java("package java.lang; public class Object {}");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 2);
    let db = ctx.db;
    let id = |name| vlie_declaration_index::resolve_type_id(db, "", name).expect("class");
    let (child, base, face, broken) = (id("Child"), id("Base"), id("Face"), id("Broken"));
    let arg = Type::new_primitive(db, P::Int);
    let actual = applied(db, child, vec![TypeArg::Invariant(arg)]);
    assert!(members::declares_or_inherits(&ctx, child, child));
    assert!(members::declares_or_inherits(&ctx, child, face));
    assert!(!members::declares_or_inherits(&ctx, base, child));
    assert!(members::every_class_is_declared(&ctx, actual));
    assert!(members::enclosing_supertypes_fully_resolved(&ctx));
    assert!(!members::enclosing_supertypes_fully_resolved(&context(
        &fixture, file, 3
    )));
    assert!(!members::supertypes_fully_resolved(
        &ctx,
        applied(db, broken, vec![])
    ));
    assert!(!members::every_class_is_declared(&ctx, arg));
    let parent = members::first_superclass(&ctx, actual);
    assert!(
        matches!(parent.kind(db),TypeKind::Applied{base:actual,args,..} if *actual==base && args.as_ref()==[TypeArg::Invariant(arg)])
    );
    for owner in [child, base, face] {
        assert_eq!(
            members::receiver_args_for(&ctx, owner, actual).as_deref(),
            Some([TypeArg::Invariant(arg)].as_slice())
        );
    }
    assert_eq!(members::receiver_args_for(&ctx, broken, actual), None);
    assert_eq!(members::receiver_args_for(&ctx, base, arg), None);
    assert_eq!(members::inherited_enclosing_type(&ctx, child, actual), None);
    assert_eq!(members::inherited_enclosing_type(&ctx, base, actual), None);
}

#[test]
fn branch_file_declarations_find_nested_enums_and_types_and_only_named_top_level_functions() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Outer { enum class Shade { LIGHT, DARK }; class Nested }\nval property=1\nfun top(){}\nfun Outer.extension(){}\nfun f() {}",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 4);
    for name in ["Outer", "Shade", "Nested"] {
        assert!(members::file_declares_type_named(&ctx, name));
    }
    assert!(!members::file_declares_type_named(&ctx, "top"));
    assert!(members::file_declares_enum_constant_named(&ctx, "LIGHT"));
    assert!(!members::file_declares_enum_constant_named(&ctx, "Nested"));
    for name in ["property", "top", "f"] {
        assert!(members::file_declares_top_level_value_named(&ctx, name));
    }
    assert!(!members::file_declares_top_level_value_named(
        &ctx,
        "extension"
    ));
    assert!(!members::file_declares_top_level_value_named(&ctx, "Outer"));
    let outer = vlie_declaration_index::resolve_type_id(ctx.db, "", "Outer").expect("Outer");
    let shade =
        vlie_declaration_index::declared_nested_type_id_in(ctx.db, ctx.view, outer, "Shade")
            .expect("Shade");
    assert!(members::enum_constant_member(&ctx, shade, "LIGHT").is_some());
    assert!(members::enum_constant_member(&ctx, shade, "Missing").is_none());
    assert!(members::enum_constant_member(&ctx, outer, "Nested").is_none());
}

#[test]
fn branch_package_properties_and_visibility_read_declaring_file_and_reject_extensions() {
    let mut fixture = TestDb::new();
    let (owner_file,owner_id)=fixture.add_kotlin("package p\nprivate val secret=1\nval publicValue=2\nval Int.extension get()=3\nfun function(){}\nfun own(){}");
    let (reader_file, _) = fixture.add_kotlin("package q\nfun f(){ read() }");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, reader_file, 0);
    let range = ctx.expr_diagnostic_range(expression(&ctx, |e| matches!(e, Expr::Call { .. })));
    let property = members::package_property(&ctx, "p", "publicValue", KotlinApiUseSite::Read)
        .expect("public property");
    assert_eq!(property.source, Some(owner_id));
    assert_eq!(property.index, 1);
    for name in ["secret", "extension", "function", "missing"] {
        assert!(
            members::package_property(&ctx, "p", name, KotlinApiUseSite::Read).is_none(),
            "{name}"
        );
    }
    let own = context(&fixture, owner_file, 4);
    assert!(members::package_property(&own, "p", "secret", KotlinApiUseSite::Read).is_some());
    members::check_top_level_visible_at(&mut ctx, owner_id, 1, range);
    members::check_top_level_visible_at(&mut ctx, owner_id, u32::MAX, range);
    assert!(ctx.in_progress.diagnostics.is_empty());
    members::check_top_level_visible_at(&mut ctx, owner_id, 0, range);
    assert_eq!(ctx.in_progress.diagnostics[0].kind, D::KInvisibleReference);
}

#[test]
fn branch_static_body_and_member_scope_distinguish_fields_methods_initializers_and_values() {
    let (mut fixture, file) = TestDb::single_java(
        "class T { static int one=1; int two=2; static { one=3; } { two=4; } static void s(){} void f(){} T(){} }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let ctx = context(&fixture, file, 0);
    let tree = ctx.declarations(file);
    let Item::Class(class) = &tree.items[0] else {
        panic!("class")
    };
    let owner = vlie_declaration_index::resolve_type_id(db, "", "T").expect("T");
    for (index, member) in class.members.iter().enumerate() {
        let index = index as u32;
        let (is_static, is_instance) = match member {
            MemberItem::Field(f) => (f.name.as_str() == "one", f.name.as_str() == "two"),
            MemberItem::Initializer(i) => (i.is_static, false),
            MemberItem::Method(m) => (m.name.as_str() == "s", m.name.as_str() == "f"),
            _ => (false, false),
        };
        let func = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(0), index);
        assert_eq!(members::body_is_static(&ctx, func), is_static);
        assert_eq!(members::is_instance_member(&ctx, owner, index), is_instance);
    }
    assert!(members::body_value_member(&class.members, "one", FieldScope::StaticOnly).is_some());
    assert!(members::body_value_member(&class.members, "one", FieldScope::InstanceOnly).is_none());
    assert!(members::body_value_member(&class.members, "two", FieldScope::InstanceOnly).is_some());
    assert!(members::body_value_member(&class.members, "two", FieldScope::StaticOnly).is_none());
    assert!(members::body_value_member(&class.members, "f", FieldScope::Any).is_none());
    let decl = ctx.type_decl(owner);
    assert!(members::declared_value_member(&ctx, &decl, "one", FieldScope::StaticOnly).is_some());
    assert!(members::declared_value_member(&ctx, &decl, "two", FieldScope::StaticOnly).is_none());
    assert!(members::declares_value_named(&ctx, owner, "one"));
    assert!(!members::declares_value_named(&ctx, owner, "f"));
    assert!(!members::is_kotlin_source(&ctx, owner));
}

#[test]
fn branch_member_property_metadata_distinguishes_extensions_values_and_inline_context() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Owner { inline fun f() {}\n var mutable = 1\n private val fixed = 2\n val Int.extension get() = 3 }\ninline fun top(){}\nfun plain(){}",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let db = ctx.db;
    let owner = vlie_declaration_index::resolve_type_id(db, "", "Owner").expect("Owner");
    let Item::Class(class) = &ctx.declarations(file).items[0] else {
        panic!("Owner")
    };
    assert!(members::enclosing_is_inline(&ctx));
    assert!(members::enclosing_is_inline(&context(&fixture, file, 1)));
    assert!(!members::enclosing_is_inline(&context(&fixture, file, 2)));
    assert!(members::is_kotlin_source(&ctx, owner));
    assert!(members::body_value_member(&class.members, "extension", FieldScope::Any).is_none());
    assert!(members::body_value_member(&class.members, "mutable", FieldScope::Any).is_some());
    let decl = ctx.type_decl(owner);
    assert!(members::declared_value_member(&ctx, &decl, "extension", FieldScope::Any).is_none());
    for (name, expected) in [("mutable", Some(true)), ("fixed", Some(false)), ("f", None)] {
        let index = decl
            .members(db)
            .iter()
            .find(|m| m.name.as_str() == name)
            .expect("member")
            .member_index;
        assert_eq!(
            members::kotlin_property_mutability(&ctx, owner, index),
            expected
        );
        let vis = members::member_visibility_and_name(&ctx, owner, index)
            .expect("declared name and visibility");
        assert_eq!(vis.1.as_str(), name);
        assert_eq!(
            vis.0,
            if name == "fixed" {
                Visibility::Private
            } else {
                Visibility::Public
            }
        );
    }
    assert_eq!(
        members::kotlin_property_mutability(&ctx, owner, u32::MAX),
        None
    );
    assert!(members::member_visibility_and_name(&ctx, owner, u32::MAX).is_none());
}

#[test]
fn branch_body_scope_names_prioritize_nested_class_parameter_and_companion_classifier() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "class A<T> { fun f() {}\n class Nested; companion object { class CompanionNested } }\nclass Nested",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let db = ctx.db;
    let a = vlie_declaration_index::resolve_type_id(db, "", "A").expect("A");
    let own_nested = vlie_declaration_index::declared_nested_type_id_in(db, ctx.view, a, "Nested")
        .expect("Nested");
    assert!(
        matches!(members::body_scope_type_name_in(&ctx,TypeParameterScope::Captured,"T",None,true),Some(BodyTypeName::TypeVariable{owner,index:0}) if owner==a)
    );
    assert!(
        members::body_scope_type_name_in(&ctx, TypeParameterScope::Hidden, "T", None, true)
            .is_none()
    );
    assert!(
        matches!(members::body_scope_type_name_in(&ctx,TypeParameterScope::Captured,"Nested",None,true),Some(BodyTypeName::Class(id)) if id==own_nested)
    );
    assert!(matches!(
        members::body_scope_type_name_in(
            &ctx,
            TypeParameterScope::Captured,
            "CompanionNested",
            None,
            true
        ),
        Some(BodyTypeName::Class(_))
    ));
    assert!(
        members::body_scope_type_name_in(
            &ctx,
            TypeParameterScope::Captured,
            "Unknown",
            None,
            false
        )
        .is_none()
    );
    assert_eq!(
        members::qualified_nested_class(&ctx, a, "Nested"),
        Some(own_nested)
    );
    assert_eq!(members::qualified_nested_class(&ctx, a, "Unknown"), None);
    assert!(matches!(
        members::type_parameters(&ctx),
        TypeParameterScope::Captured
    ));
}
