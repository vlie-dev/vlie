// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn declared_property_body_prefers_initializer_and_only_omitted_getters() {
    use attribution::property_typing_body::{declared_typing_body, is_getter};
    let (mut fixture, file) = TestDb::single_kotlin(
        "val first = 1\nval second get() = 2\nval third: Int get() = 3\nfun read() {} ",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 3);
    assert!(!is_getter(&ctx));
    for index in 0..3 {
        let Item::Property(property) = &ctx.declarations(file).items[index] else {
            panic!("property")
        };
        let loc = ItemLoc::top_level(index as u32);
        let body = declared_typing_body(&ctx, file, &loc, 0, property);
        let expected = match index {
            0 => Some(FunctionLoc::of_member(ctx.db, file.file_id(ctx.db), loc, 0)),
            1 => Some(FunctionLoc::accessor(
                ctx.db,
                file.file_id(ctx.db),
                loc,
                0,
                false,
            )),
            _ => None,
        };
        assert_eq!(body, expected);
        if index == 1 {
            let func = body.expect("getter body");
            let accessor = InferenceContext::new(
                ctx.db,
                func,
                vlie_hir_queries::function_body(ctx.db, func),
                vlie_name_resolution::file_import_map(ctx.db, file),
            );
            assert!(is_getter(&accessor));
        }
    }
}

#[test]
fn variance_changes_constraint_direction() {
    use BoundKind::{Equal, Lower, Upper};
    use attribution::invocation_types::argument_relation;
    use vlie_inference_constraints::BoundKind;
    let fixture = TestDb::new();
    let t = int(fixture.db());
    for (relation, reverse) in [(Lower, Upper), (Upper, Lower), (Equal, Equal)] {
        for declared in [
            None,
            Some(Variance::Covariant),
            Some(Variance::Contravariant),
            Some(Variance::Invariant),
        ] {
            assert_eq!(
                argument_relation(relation, declared, &TypeArg::Covariant(t)),
                relation
            );
            assert_eq!(
                argument_relation(relation, declared, &TypeArg::Contravariant(t)),
                reverse
            );
            assert_eq!(argument_relation(relation, declared, &TypeArg::Star), Equal);
        }
        assert_eq!(
            argument_relation(relation, Some(Variance::Covariant), &TypeArg::Invariant(t)),
            relation
        );
        assert_eq!(
            argument_relation(
                relation,
                Some(Variance::Contravariant),
                &TypeArg::Invariant(t)
            ),
            reverse
        );
        assert_eq!(
            argument_relation(relation, None, &TypeArg::Invariant(t)),
            Equal
        );
    }
}

#[test]
fn direct_java_read_accessors_require_annotation_or_record_component_shape() {
    use attribution::java_accessor_type_checks::is_direct_read_accessor;
    let mut fixture = TestDb::new();
    fixture.add_java("@interface Marker { int value(); } record Pair(int left) { public int other() { return 1; } } class Plain { int getValue() { return 1; } }");
    let (file, _) = fixture.add_kotlin("fun f() {} ");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    for (class, method, expected) in [
        ("Marker", "value", true),
        ("Pair", "left", true),
        ("Pair", "other", false),
        ("Plain", "getValue", false),
    ] {
        let owner =
            vlie_declaration_index::resolve_type_id(ctx.db, "", class).expect("source owner");
        let decl = ctx.type_decl(owner);
        let members = decl.members(ctx.db);
        let member = members
            .iter()
            .find(|m| {
                m.name.as_str() == method
                    && matches!(
                        m.kind,
                        vlie_declaration_types::MemberDeclKind::Method { .. }
                    )
            })
            .expect("method");
        assert_eq!(
            is_direct_read_accessor(&ctx, owner, member),
            expected,
            "{class}.{method}"
        );
    }
}

#[test]
fn error_placeholders_preserve_generic_and_array_shape() {
    use attribution::application_diagnostics::with_unknown_parts;
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    let (file, _) = fixture.add_java("class Box<T,U> { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let base = vlie_declaration_index::resolve_type_id(ctx.db, "", "Box").expect("Box");
    let error = Type::new_error(ctx.db);
    let array = Type::new(ctx.db, TypeKind::Array(error), Nullability::Nullable);
    let generic = applied(
        ctx.db,
        base,
        vec![TypeArg::Invariant(array), TypeArg::Contravariant(error)],
    );
    let mut made = 7;
    let recovered = with_unknown_parts(&ctx, generic, &mut made);
    assert_eq!(made, 9);
    let TypeKind::Applied {
        base: actual, args, ..
    } = recovered.kind(ctx.db)
    else {
        panic!("generic")
    };
    assert_eq!(*actual, base);
    let [TypeArg::Invariant(array), TypeArg::Contravariant(second)] = args.as_ref() else {
        panic!("generic projections")
    };
    assert_eq!(array.nullability(ctx.db), Nullability::Nullable);
    let TypeKind::Array(first) = array.kind(ctx.db) else {
        panic!("array")
    };
    assert!(matches!(
        first.kind(ctx.db),
        TypeKind::Captured {
            index: 7,
            lower: None,
            ..
        }
    ));
    assert!(matches!(
        second.kind(ctx.db),
        TypeKind::Captured {
            index: 8,
            lower: None,
            ..
        }
    ));
    assert_eq!(
        with_unknown_parts(&ctx, int(ctx.db), &mut made),
        int(ctx.db)
    );
    assert_eq!(made, 9);
}

#[test]
fn wildcard_projection_respects_receiver_variance_at_nested_argument_sites() {
    use attribution::member_type_projection::WildcardProjector;
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    let (_, file) = fixture.add_java("class Owner<T> {} class Box<T> {} class Value {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let find =
        |name| vlie_declaration_index::resolve_type_id_from(db, file, "", name).expect("class");
    let owner = find("Owner");
    let box_id = find("Box");
    let value = applied(db, find("Value"), vec![]);
    let object = vlie_declaration_index::resolve_type_id_from(db, file, "java.lang", "Object")
        .expect("Object");
    let top = applied(db, object, vec![]);
    let parameter = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::Unknown,
    );
    let wrap = |arg| applied(db, box_id, vec![arg]);
    let input = wrap(TypeArg::Invariant(parameter));
    for (receiver, bound, expected) in [
        (TypeArg::Covariant(value), value, TypeArg::Covariant(value)),
        (
            TypeArg::Contravariant(value),
            value,
            TypeArg::Contravariant(value),
        ),
        (TypeArg::Star, top, TypeArg::Star),
        (
            TypeArg::Invariant(value),
            value,
            TypeArg::Invariant(parameter),
        ),
    ] {
        let receiver = [receiver];
        let solved = [bound];
        let mut projector = WildcardProjector {
            db,
            owner,
            receiver_args: &receiver,
            solved: &solved,
            mentions_memo: Default::default(),
            project_memo: Default::default(),
        };
        assert_eq!(projector.project_type(input, 0), wrap(expected.clone()));
        assert_eq!(projector.project_type(input, 0), wrap(expected));
        assert_eq!(projector.project_type(input, usize::MAX), input);
        let other = wrap(TypeArg::Invariant(value));
        assert_eq!(projector.project_type(other, 0), other);
    }
    let receiver = [TypeArg::Covariant(value)];
    let solved = [value];
    let mut projector = WildcardProjector {
        db,
        owner,
        receiver_args: &receiver,
        solved: &solved,
        mentions_memo: Default::default(),
        project_memo: Default::default(),
    };
    assert_eq!(
        projector.project_type(wrap(TypeArg::Contravariant(parameter)), 0),
        wrap(TypeArg::Star)
    );
    assert_eq!(
        projector.project_type(wrap(TypeArg::Invariant(input)), 0),
        wrap(TypeArg::Covariant(wrap(TypeArg::Covariant(value))))
    );
}

#[test]
fn capture_projection_selects_only_invocation_local_capture_groups() {
    use attribution::member_type_projection::{CaptureProjector, invocation_capture};
    use vlie_type_model::{CaptureBounds, CaptureSite};
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    let (file, _) = fixture.add_java("class Owner<T> { void f() {} } class Value {}");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let db = ctx.db;
    let owner = vlie_declaration_index::resolve_type_id(db, "", "Owner").expect("Owner");
    let value = applied(
        db,
        vlie_declaration_index::resolve_type_id(db, "", "Value").expect("Value"),
        vec![],
    );
    let bounds = [CaptureBounds {
        index: 0,
        upper: value,
        lower: None,
    }];
    let local = Type::capture_group(
        db,
        owner,
        CaptureSite::Receiver,
        &bounds,
        Nullability::Unknown,
    )[0];
    let expression = Type::capture_group(
        db,
        owner,
        CaptureSite::Expression(0),
        &bounds,
        Nullability::Unknown,
    )[0];
    let mut projector = CaptureProjector {
        db,
        view: ctx.view,
        project: &invocation_capture,
        mentions_memo: Default::default(),
    };
    let mut memo = Default::default();
    let mut active = Vec::new();
    assert_eq!(
        projector.project_captures_inner(local, &mut active, 0, &mut memo),
        value
    );
    assert_eq!(
        projector.project_captures_inner(expression, &mut active, 0, &mut memo),
        expression
    );
    let wrapped = applied(db, owner, vec![TypeArg::Invariant(local)]);
    assert_eq!(
        projector.project_captures_inner(wrapped, &mut active, 0, &mut memo),
        applied(db, owner, vec![TypeArg::Covariant(value)])
    );
    let wrapped_expression = applied(db, owner, vec![TypeArg::Invariant(expression)]);
    assert_eq!(
        projector.project_captures_inner(wrapped_expression, &mut active, 0, &mut memo),
        wrapped_expression
    );
    assert!(active.is_empty());
}

#[test]
fn erroneous_class_ignores_source_and_unsupplied_top_level_classes() {
    use attribution::member_type_projection::erroneous_class;
    use vlie_salsa::{DeclOrigin, FqName};
    let (mut fixture, file) = TestDb::single_java("class A { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let existing = vlie_declaration_index::resolve_type_id(ctx.db, "", "A").expect("source class");
    assert!(!erroneous_class(&ctx, existing));
    let missing = FqName::new("missing".into(), Box::new(["Unknown".into()]));
    for origin in [DeclOrigin::Error, DeclOrigin::Bytecode] {
        let owner = TypeId::new(ctx.db, origin, missing.clone());
        assert!(!erroneous_class(&ctx, owner));
    }
}

#[test]
fn jvm_only_object_members_are_identified_by_owner_and_declared_name() {
    use attribution::member_type_projection::jvm_only_object_member;
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object { void getClass(){} void notify(){} void notifyAll(){} void wait(){} void finalize(){} int hashCode(){return 0;} }");
    let (file, _) = fixture.add_java("class A { void notify() {} void f() {} }");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(0), 1);
    let ctx = InferenceContext::new(
        db,
        func,
        vlie_hir_queries::function_body(db, func),
        vlie_name_resolution::file_import_map(db, file),
    );
    let object =
        vlie_declaration_index::resolve_type_id(db, "java.lang", "Object").expect("Object");
    for (name, expected) in [
        ("getClass", true),
        ("notify", true),
        ("notifyAll", true),
        ("wait", true),
        ("finalize", true),
        ("hashCode", false),
    ] {
        let member = ctx
            .type_decl(object)
            .members(db)
            .iter()
            .find(|member| member.name.as_str() == name)
            .expect("member")
            .member_index;
        assert_eq!(
            jvm_only_object_member(&ctx, object, member),
            expected,
            "{name}"
        );
    }
    let a = vlie_declaration_index::resolve_type_id(db, "", "A").expect("A");
    assert!(!jvm_only_object_member(&ctx, a, 0));
    assert!(!jvm_only_object_member(&ctx, object, 99));
}

#[test]
fn qualifier_reads_detect_value_position_and_chain_suffix() {
    use attribution::member_type_projection::{
        kotlin_classifier_in_value_position, qualifier_walk_reads_past,
    };
    let (mut fixture, file) =
        TestDb::single_kotlin("fun f() { Target; Target.field; Target::field; p.q.Target.field }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let mut targets: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| {
            matches!(expr, Expr::Path(path) if path.segments.as_ref() == ["Target"]).then_some(id)
        })
        .collect();
    targets.sort_by_key(|&id| ctx.expr_position(id));
    assert_eq!(targets.len(), 3);
    assert!(kotlin_classifier_in_value_position(&ctx, targets[0]));
    assert!(!kotlin_classifier_in_value_position(&ctx, targets[1]));
    assert!(!kotlin_classifier_in_value_position(&ctx, targets[2]));
    assert!(!qualifier_walk_reads_past(&ctx, targets[0], "Target"));
    let receiver = expression(
        &ctx,
        |expr| matches!(expr, Expr::FieldAccess { name, .. } if name.as_str() == "Target"),
    );
    assert!(qualifier_walk_reads_past(&ctx, receiver, "p.q"));
    assert!(!qualifier_walk_reads_past(&ctx, receiver, "p.q.Target"));
}

#[test]
fn captured_local_smartcast_records_stability_demand_only_for_captured_mutable_reads() {
    use attribution::member_type_projection::record_local_smartcast;
    use vlie_diagnostics::DiagnosticKind;
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Box\nfun f() { var x:Box?=null; val y:Box?=null; val change={x=null}; consume(x); consume(y) }",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 1);
    let db = ctx.db;
    let owner = ctx.func;
    let id = vlie_declaration_index::resolve_type_id(db, "", "Box").expect("Box");
    let proper = applied(db, id, vec![]);
    let nullable = proper.with_top_nullability(db, Nullability::Nullable);
    let binding = |name| {
        ctx.bwsm
            .body
            .bindings
            .iter()
            .find(|(_, binding)| binding.name.as_str() == name)
            .expect("binding")
            .0
    };
    let (x, y) = (binding("x"), binding("y"));
    let mut reads: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| {
            matches!(expr, Expr::Path(path) if path.segments.as_ref() == ["x"]).then_some(id)
        })
        .collect();
    reads.sort_by_key(|&id| ctx.expr_position(id));
    let x_read = *reads.last().expect("x read");
    let y_read = expression(
        &ctx,
        |expr| matches!(expr, Expr::Path(path) if path.segments.as_ref() == ["y"]),
    );
    assert!(ctx.has_capture_candidates(owner, x));
    assert!(!ctx.has_capture_candidates(owner, y));
    record_local_smartcast(&mut ctx, x_read, owner, x, nullable, nullable);
    assert!(!ctx.smart_casts.contains(&x_read));
    assert!(ctx.in_progress.pending_local_smartcasts.is_empty());
    record_local_smartcast(&mut ctx, y_read, owner, y, nullable, proper);
    assert!(ctx.smart_casts.contains(&y_read));
    assert!(ctx.in_progress.pending_local_smartcasts.is_empty());
    record_local_smartcast(&mut ctx, x_read, owner, x, nullable, proper);
    assert!(ctx.smart_casts.contains(&x_read));
    let pending = &ctx.in_progress.pending_local_smartcasts[&x_read];
    assert_eq!(pending.owner, owner);
    assert_eq!(pending.binding, x);
    assert_eq!(
        pending.kind,
        DiagnosticKind::KCapturedVariableSmartcastImpossible
    );
    assert_eq!(pending.declared, nullable);
    assert_eq!(pending.narrowed, proper);
    assert!(pending.recorded_smart_cast);
}

#[test]
fn redundant_direct_superinterface_reports_only_proper_supertype_with_sibling() {
    use attribution::member_type_projection::report_redundant_super_interface;
    use vlie_diagnostics::DiagnosticKind;
    let (mut fixture, file) = TestDb::single_java(
        "interface Root {} interface Mid extends Root {} interface Leaf extends Mid {} interface Other {} class A implements Root, Leaf, Other { void f() { Root.super.run(); } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 4);
    let db = ctx.db;
    let ty = |name| {
        applied(
            db,
            vlie_declaration_index::resolve_type_id(db, "", name).expect("class"),
            vec![],
        )
    };
    let call = expression(&ctx, |expr| matches!(expr, Expr::Call { .. }));
    for not_redundant in [ty("Mid"), ty("Leaf"), ty("Other"), ty("A"), int(db)] {
        report_redundant_super_interface(&mut ctx, call, not_redundant);
        assert!(ctx.in_progress.diagnostics.is_empty());
    }
    report_redundant_super_interface(&mut ctx, call, ty("Root"));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    let diagnostic = &ctx.in_progress.diagnostics[0];
    assert_eq!(
        diagnostic.kind,
        DiagnosticKind::RedundantSuperInterfaceQualifier
    );
    assert_eq!(diagnostic.range, ctx.expr_diagnostic_range(call));
    assert_eq!(diagnostic.args.as_ref(), ["Root", "Leaf"]);
}
