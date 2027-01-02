// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixtures::{applied, class, context};
use vlie_inference_member_attribution::member_access_and_type_resolution::*;
use vlie_item_tree::Visibility;
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

#[test]
fn java_private_visibility_uses_enclosing_class_identity() {
    let (mut fixture, file) =
        TestDb::single_java("class A { void f() {} } class B { void g() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    assert!(!member_access_denied(
        &ctx,
        class(ctx.db, "A"),
        Visibility::Private
    ));
    assert!(member_access_denied(
        &ctx,
        class(ctx.db, "B"),
        Visibility::Private
    ));
    assert!(!member_access_denied(
        &ctx,
        class(ctx.db, "B"),
        Visibility::Public
    ));
}

#[test]
fn implicit_self_arguments_follow_reparameterized_interface_chain() {
    let (mut fixture, file) = TestDb::single_java(
        "interface Value<T> { default T self() { return null; } } interface Traversable<T> extends Value<T> {} class Tuple2<A,B> {} interface MapI<K,V> extends Traversable<Tuple2<K,V>> {} class Box<K,V> implements MapI<K,V> { void f() {} }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 4, 0);
    let owner = class(ctx.db, "Value");
    let args = implicit_self_type_args_for_owner(&ctx, owner).expect("inherited type arguments");
    assert_eq!(
        args.iter()
            .map(|t| ctx.type_printer().display_type(*t))
            .collect::<Vec<_>>(),
        vec!["Tuple2<K, V>"]
    );
    let tuple = class(ctx.db, "Tuple2");
    assert!(implicit_self_type_args_for_owner(&ctx, tuple).is_none());
}

#[test]
fn type_arguments_substitute_invariant_receiver_and_keep_covariant_projection() {
    let (mut fixture, file) = TestDb::single_java("class Value {} class Box<T> { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    let owner = class(ctx.db, "Box");
    let value = applied(ctx.db, class(ctx.db, "Value"), vec![]);
    let param = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let input = applied(ctx.db, owner, vec![TypeArg::Invariant(value)]);
    assert_eq!(owner_args_seen_from(&ctx, input, owner), Some(vec![value]));
    assert_eq!(
        owner_args_seen_from(&ctx, Type::new_primitive(ctx.db, PrimitiveType::Int), owner),
        None
    );
    assert_eq!(
        substitute_receiver_args(&ctx, owner, param, &[TypeArg::Invariant(value)]),
        value
    );
    assert_eq!(
        type_args_as_solved(&ctx, owner, &[TypeArg::Invariant(value)]),
        vec![value]
    );
    assert_eq!(
        type_args_as_solved(&ctx, owner, &[TypeArg::Contravariant(value)]),
        vec![value]
    );
}

#[test]
fn body_scope_type_resolution_distinguishes_named_class_parameters_and_unknown_names() {
    use vlie_item_tree::{Name, TypeRef, WildcardBound};
    let (mut fixture, file) = TestDb::single_java("class A {} class Box<T> { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    let named = |name| TypeRef::named([], Name::new(name));
    assert_eq!(
        resolve_read_name_as_type_id(&ctx, "A", None),
        Some(class(ctx.db, "A"))
    );
    assert!(name_resolves_as_type(&ctx, "A", None));
    assert!(!name_resolves_as_type(&ctx, "Missing", None));
    let parameter = resolve_type_ref_in_body_scope(&ctx, &named("T"), None);
    assert!(
        matches!(parameter.kind(ctx.db), TypeKind::TypeParam {owner,index:0} if *owner == class(ctx.db,"Box"))
    );
    assert!(resolve_type_ref_in_body_scope(&ctx, &named("Missing"), None).has_error(ctx.db));
    let star = TypeRef::Wildcard { bound: None };
    let extends = TypeRef::Wildcard {
        bound: Some((WildcardBound::Extends, Box::new(named("A")))),
    };
    let super_arg = TypeRef::Wildcard {
        bound: Some((WildcardBound::Super, Box::new(named("A")))),
    };
    let a = resolve_type_ref_in_body_scope(&ctx, &named("A"), None);
    for (argument, expected) in [
        (star, TypeArg::Star),
        (extends, TypeArg::Covariant(a)),
        (super_arg, TypeArg::Contravariant(a)),
    ] {
        let reference = TypeRef::Named {
            qualifier: Box::new([]),
            name: Name::new("Box"),
            type_args: Box::new([argument]),
            qualifier_args: Box::new([]),
            nullable: Nullability::Unknown,
        };
        let ty = resolve_type_ref_in_body_scope(&ctx, &reference, None);
        assert!(matches!(ty.kind(ctx.db),TypeKind::Applied{args,..} if args.as_ref()==[expected]));
    }
}

#[test]
fn java_field_receiver_substitutes_generic_owner_argument() {
    let (mut fixture, file) =
        TestDb::single_java("class Value {} class Box<T> { T field; void f() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 1);
    let owner = class(ctx.db, "Box");
    let value = applied(ctx.db, class(ctx.db, "Value"), vec![]);
    let parameter = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let receiver = applied(ctx.db, owner, vec![TypeArg::Invariant(value)]);
    assert_eq!(
        field_type_through_receiver(&ctx, owner, 0, parameter, receiver, receiver),
        value
    );
}

#[test]
fn protected_member_access_depends_on_package_and_subclass_context() {
    let mut fixture = TestDb::new();
    fixture.add_java("package p; public class Base { protected int field; int packageField; private int secret; }");
    let (subfile, _) = fixture.add_java("package q; class Child extends p.Base { void f() {} }");
    let (otherfile, _) = fixture.add_java("package q; class Other { void f() {} }");
    let (packagefile, _) = fixture.add_java("package p; class Peer { void f() {} }");
    fixture.seal_workspace();
    let db = fixture.db();
    let base = vlie_declaration_index::resolve_type_id(db, "p", "Base").expect("base");
    let child = context(db, subfile, 0, 0);
    let other = context(db, otherfile, 0, 0);
    let peer = context(db, packagefile, 0, 0);
    assert!(!member_access_denied(&child, base, Visibility::Protected));
    assert!(member_access_denied(&other, base, Visibility::Protected));
    assert!(!member_access_denied(&peer, base, Visibility::Protected));
    assert!(!constructor_access_denied(
        &other,
        base,
        Visibility::Protected
    ));
    assert!(member_access_denied(
        &child,
        base,
        Visibility::PackagePrivate
    ));
    assert!(!member_access_denied(
        &peer,
        base,
        Visibility::PackagePrivate
    ));
    assert!(!inherited_field_accessible(&child, base, 1, &"q".into()));
    assert!(!inherited_field_accessible(&peer, base, 2, &"p".into()));
    assert!(inherited_field_accessible(&peer, base, 1, &"p".into()));
    assert!(!kotlin_member_denied(&peer, base, 99));
}

#[test]
fn java_and_kotlin_qualifier_lookup_distinguishes_valid_package_type_and_missing_segment() {
    use vlie_hir_queries::Expr;
    use vlie_inference_type_attribution::member_type_projection::{KtQualifier, QualifierOutcome};
    let mut fixture = TestDb::new();
    fixture.add_java("package p; public class A { public static int field; }");
    let (java_file, _) = fixture.add_java(
        "class C { void f() { int a = p.A.field; int b = missing.pkg.field; int c = lone; } }",
    );
    let (kotlin_file, _) = fixture.add_kotlin("fun f() { p.A.field; missing.pkg.field; lone }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut java = context(db, java_file, 0, 0);
    let mut kotlin = context(db, kotlin_file, 0, 0);
    fn paths<'db>(
        ctx: &vlie_inference_context::context::InferenceContext<'db>,
        name: &str,
    ) -> vlie_hir_queries::ExprId<'db> {
        ctx.bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| match e {
                Expr::Path(path) if path.segments.first().is_some_and(|s| s == name) => Some(id),
                _ => None,
            })
            .expect("path expression")
    }
    let known = paths(&java, "p");
    let unknown = paths(&java, "missing");
    let lone = paths(&java, "lone");
    assert!(matches!(
        classify_qualifier(&mut java, known),
        QualifierOutcome::Resolved
    ));
    assert!(
        matches!(classify_qualifier(&mut java,unknown),QualifierOutcome::UnresolvedSegment(name,_) if name=="missing")
    );
    assert!(matches!(
        classify_qualifier(&mut java, lone),
        QualifierOutcome::NotQualifier
    ));
    let known = paths(&kotlin, "p");
    let unknown = paths(&kotlin, "missing");
    let lone = paths(&kotlin, "lone");
    assert!(matches!(
        kotlin_classify_qualifier(&mut kotlin, known),
        KtQualifier::Resolved
    ));
    assert!(
        matches!(kotlin_classify_qualifier(&mut kotlin,unknown),KtQualifier::UnresolvedSegment(name,_) if name=="missing")
    );
    assert!(matches!(
        kotlin_classify_qualifier(&mut kotlin, lone),
        KtQualifier::NotQualifier
    ));
}

#[test]
fn kotlin_private_property_visibility_distinguishes_declaring_and_external_scope() {
    use vlie_declaration_types::FieldScope;
    use vlie_hir_queries::Expr;
    use vlie_name_resolution::ResolvedName;
    let (mut fixture, file) = TestDb::single_kotlin(
        "open class Base { private val secret: Int = 1; val visible: Int = 2; fun f() { secret } } class Child : Base()\nfun outside() { secret }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let owner = class(db, "Base");
    let child = class(db, "Child");
    let inside = context(db, file, 0, 2);
    let outside = context(db, file, 2, 0);
    let base = applied(db, owner, vec![]);
    assert!(!kotlin_member_denied(&inside, owner, 0));
    assert!(kotlin_member_denied(&outside, owner, 0));
    assert!(!kotlin_member_hidden(&inside, owner, owner, 0));
    assert!(kotlin_member_hidden(&inside, child, owner, 0));
    assert!(kotlin_property_hidden(
        &outside,
        base,
        "secret",
        FieldScope::InstanceOnly
    ));
    assert!(!kotlin_property_hidden(
        &outside,
        base,
        "visible",
        FieldScope::InstanceOnly
    ));
    assert!(!kotlin_property_hidden(
        &outside,
        base,
        "absent",
        FieldScope::InstanceOnly
    ));
    assert!(!kotlin_property_hidden(
        &inside,
        base,
        "secret",
        FieldScope::InstanceOnly
    ));
    let secret = ResolvedName::Member {
        owner,
        member_index: 0,
    };
    let id = inside
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Path(_)).then_some(id))
        .expect("name");
    assert!(path_candidates(&inside, inside.bwsm.scopes.scope_of(id), "secret").contains(&secret));
    let id = outside
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Path(_)).then_some(id))
        .expect("name");
    assert!(path_candidates(&outside, outside.bwsm.scopes.scope_of(id), "secret").is_empty());
}

#[test]
fn qualified_inner_creation_keeps_enclosing_receiver_arguments() {
    use vlie_item_tree::{Name, TypeRef};
    let (mut fixture, file) =
        TestDb::single_java("class A {} class Outer<T> { class Inner {} } class C { void f() {} }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 2, 0);
    let owner = class(ctx.db, "Outer");
    let a = applied(ctx.db, class(ctx.db, "A"), vec![]);
    let outer = applied(ctx.db, owner, vec![TypeArg::Invariant(a)]);
    let inner = resolve_new_class_type(
        &mut ctx,
        &TypeRef::named([], Name::new("Inner")),
        Some(outer),
        None,
    );
    let TypeKind::Applied {
        base,
        outer: enclosing,
        ..
    } = inner.kind(ctx.db)
    else {
        panic!("qualified inner resolved");
    };
    assert_eq!(
        base.fqn(ctx.db).class_path.last().map(|name| name.as_str()),
        Some("Inner")
    );
    assert_eq!(*enclosing, Some(outer));
    let missing = resolve_new_class_type(
        &mut ctx,
        &TypeRef::named([], Name::new("Missing")),
        Some(outer),
        None,
    );
    assert!(missing.has_error(ctx.db));
}

#[test]
fn wildcard_bound_meet_uses_narrower_type_and_intersection() {
    let (mut fixture, file) = TestDb::single_java(
        "class A {} class B extends A {} interface I {} class Box<T extends A> { void f() {} } class Tight<T extends B> {}",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 3, 0);
    let owner = class(ctx.db, "Box");
    let a = applied(ctx.db, class(ctx.db, "A"), vec![]);
    let b = applied(ctx.db, class(ctx.db, "B"), vec![]);
    let i = applied(ctx.db, class(ctx.db, "I"), vec![]);
    let b_erased = b.with_nullability_stripped(ctx.db);
    assert_eq!(
        type_args_as_solved(&ctx, owner, &[TypeArg::Covariant(b)])[0]
            .with_nullability_stripped(ctx.db),
        b_erased
    );
    let tight = class(ctx.db, "Tight");
    assert_eq!(
        type_args_as_solved(&ctx, tight, &[TypeArg::Covariant(a)])[0]
            .with_nullability_stripped(ctx.db),
        b_erased
    );
    let both = type_args_as_solved(&ctx, owner, &[TypeArg::Covariant(i)])[0]
        .with_nullability_stripped(ctx.db);
    assert!(
        matches!(both.kind(ctx.db),TypeKind::Intersection(parts) if parts.contains(&a.with_nullability_stripped(ctx.db))&&parts.contains(&i.with_nullability_stripped(ctx.db)))
    );
}

#[test]
fn context_name_recording_prefers_enum_entry_then_classifier() {
    use vlie_hir_queries::Expr;
    use vlie_name_resolution::ResolvedName;
    use vlie_type_model::InferTy;
    let (mut fixture, file) =
        TestDb::single_kotlin("enum class Choice { ONE }\nclass Option\nfun f() { name }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 2, 0);
    let base = class(ctx.db, "Choice");
    let leaf = class(ctx.db, "Option");
    let expr = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Path(_)).then_some(id))
        .expect("name");
    let no_match = record_context_name(&mut ctx, expr, base, None, &[]);
    assert!(matches!(no_match,InferTy::Resolved(t) if t.has_error(ctx.db)));
    let entry = record_context_name(&mut ctx, expr, base, Some(0), &[leaf]);
    assert!(
        matches!(entry,InferTy::Resolved(t) if matches!(t.kind(ctx.db),TypeKind::Applied {base:found,..} if *found==base))
    );
    assert_eq!(
        ctx.in_progress.path_resolutions.get(expr),
        Some(&ResolvedName::Member {
            owner: base,
            member_index: 0
        })
    );
    let ty = record_context_name(&mut ctx, expr, base, None, &[leaf]);
    assert!(
        matches!(ty,InferTy::Resolved(t) if matches!(t.kind(ctx.db),TypeKind::Applied {base,..} if *base==leaf))
    );
    assert_eq!(
        ctx.in_progress.path_resolutions.get(expr),
        Some(&ResolvedName::Type(leaf))
    );
}

#[test]
fn receiver_capture_uses_declared_bound_and_preserves_existing_projections() {
    let (mut fixture, file) = TestDb::single_java(
        "class A {} class B extends A {} class Box<T extends A,U> { void f() {} }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let owner = class(ctx.db, "Box");
    let bound = applied(ctx.db, class(ctx.db, "A"), vec![]);
    let b = applied(ctx.db, class(ctx.db, "B"), vec![]);
    let receiver = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: owner,
            args: Box::new([TypeArg::Star, TypeArg::Contravariant(b)]),
            outer: None,
        },
        Nullability::Nullable,
    );
    let captured = capture_receiver(&ctx, receiver);
    assert_eq!(captured.nullability(ctx.db), Nullability::Nullable);
    let TypeKind::Applied { base, args, .. } = captured.kind(ctx.db) else {
        panic!("applied receiver");
    };
    assert_eq!(*base, owner);
    assert!(
        matches!(args.as_ref(),[TypeArg::Invariant(t),TypeArg::Contravariant(other)] if t.with_nullability_stripped(ctx.db)==bound.with_nullability_stripped(ctx.db)&&*other==b)
    );
    let explicit = applied(
        ctx.db,
        owner,
        vec![TypeArg::Covariant(b), TypeArg::Invariant(b)],
    );
    assert_eq!(capture_receiver(&ctx, explicit), explicit);
    let scalar = Type::new_primitive(ctx.db, PrimitiveType::Int);
    assert_eq!(capture_receiver(&ctx, scalar), scalar);
}

#[test]
fn java_captured_owner_arguments_follow_inherited_generic_receiver() {
    let (mut fixture, file) = TestDb::single_java(
        "class A {} class Base<T extends A> {} class Child<T extends A> extends Base<T> { void f() {} } class Other {}",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let base = class(ctx.db, "Base");
    let child = class(ctx.db, "Child");
    let other = class(ctx.db, "Other");
    let a = applied(ctx.db, class(ctx.db, "A"), vec![]);
    let receiver = applied(ctx.db, child, vec![TypeArg::Star]);
    let args =
        java_captured_type_args(&ctx, base, receiver).expect("captured inherited owner arguments");
    assert_eq!(args.len(), 1);
    assert!(
        matches!(args[0].kind(ctx.db),TypeKind::Captured{upper,..} if upper.with_nullability_stripped(ctx.db)==a.with_nullability_stripped(ctx.db))
    );
    assert!(java_captured_type_args(&ctx, other, receiver).is_none());
    assert!(java_captured_type_args(&ctx, base, applied(ctx.db, base, vec![])).is_none());
    assert!(
        java_captured_type_args(&ctx, base, Type::new_primitive(ctx.db, PrimitiveType::Int))
            .is_none()
    );
}

#[test]
fn wildcard_bound_meet_preserves_unprojected_bounds_and_intersects_unrelated_bounds() {
    let (mut fixture, file) = TestDb::single_java(
        "class A {} class B extends A {} interface I {} class Owner<T extends A,U extends B> { void f() {} }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 3, 0);
    let owner = class(ctx.db, "Owner");
    let a = applied(ctx.db, class(ctx.db, "A"), vec![]);
    let b = applied(ctx.db, class(ctx.db, "B"), vec![]);
    let i = applied(ctx.db, class(ctx.db, "I"), vec![]);
    fn upper<'db>(db: &'db dyn vlie_salsa::Db, arg: Type<'db>) -> Type<'db> {
        match arg.kind(db) {
            TypeKind::Captured { upper, .. } => upper.with_nullability_stripped(db),
            _ => arg.with_nullability_stripped(db),
        }
    }
    let capture = |args| {
        java_captured_type_args(&ctx, owner, applied(ctx.db, owner, args))
            .expect("captured arguments")
    };
    let unchanged = capture(vec![TypeArg::Star, TypeArg::Invariant(b)]);
    assert_eq!(
        upper(ctx.db, unchanged[0]),
        a.with_nullability_stripped(ctx.db)
    );
    assert_eq!(
        upper(ctx.db, unchanged[1]),
        b.with_nullability_stripped(ctx.db)
    );
    let narrowed = capture(vec![TypeArg::Covariant(b), TypeArg::Covariant(a)]);
    assert_eq!(
        upper(ctx.db, narrowed[0]),
        b.with_nullability_stripped(ctx.db)
    );
    assert_eq!(
        upper(ctx.db, narrowed[1]),
        b.with_nullability_stripped(ctx.db)
    );
    let intersection = capture(vec![TypeArg::Covariant(i), TypeArg::Star]);
    assert!(
        matches!(upper(ctx.db, intersection[0]).kind(ctx.db),TypeKind::Intersection(parts) if parts.iter().any(|t|t.with_nullability_stripped(ctx.db)==a.with_nullability_stripped(ctx.db))&&parts.iter().any(|t|t.with_nullability_stripped(ctx.db)==i.with_nullability_stripped(ctx.db)))
    );
    assert_eq!(
        upper(ctx.db, intersection[1]),
        b.with_nullability_stripped(ctx.db)
    );
}

#[test]
fn enclosing_superclass_and_implicit_receiver_follow_supertype_chain() {
    let (mut fixture, file) = TestDb::single_java(
        "class Base {} interface I {} class Owner extends Base implements I { void f() {} } class Other {}",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let base = class(ctx.db, "Base");
    let iface = class(ctx.db, "I");
    let owner = class(ctx.db, "Owner");
    assert!(
        matches!(enclosing_superclass_type(&ctx,None).kind(ctx.db),TypeKind::Applied{base:actual,..} if *actual==base)
    );
    assert!(
        matches!(enclosing_superclass_type(&ctx,Some("I")).kind(ctx.db),TypeKind::Applied{base:actual,..} if *actual==iface)
    );
    assert!(
        matches!(enclosing_superclass_type(&ctx,Some("Owner")).kind(ctx.db),TypeKind::Applied{base:actual,..} if *actual==base)
    );
    for query in [base, iface, owner, class(ctx.db, "Other")] {
        assert!(
            matches!(implicit_receiver_for_owner(&ctx,query).kind(ctx.db),TypeKind::Applied{base,..} if *base==owner)
        );
    }
}

#[test]
fn private_kotlin_property_receiver_is_declaring_class_not_subclass() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "open class Parent { private val secret: Int = 1; val visible: Int = 2 }\nclass Child : Parent() { fun f() {} }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    let parent = class(ctx.db, "Parent");
    let child = class(ctx.db, "Child");
    assert!(
        matches!(implicit_receiver_for_property(&ctx,parent,0).kind(ctx.db),TypeKind::Applied{base,..} if *base==parent)
    );
    assert!(
        matches!(implicit_receiver_for_property(&ctx,parent,1).kind(ctx.db),TypeKind::Applied{base,..} if *base==child)
    );
    assert!(
        matches!(implicit_receiver_for_property(&ctx,parent,99).kind(ctx.db),TypeKind::Applied{base,..} if *base==child)
    );
}

#[test]
fn member_visibility_diagnostics_report_only_inaccessible_member_and_type() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::Expr;
    use vlie_name_resolution::ResolvedName;
    let mut fixture = TestDb::new();
    fixture.add_java("package p; class Hidden { public int value; } public class Owner { private int secret; public int value; }");
    let (file, _) = fixture.add_java("package q; class C { void f() { int x = foo; } }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 0);
    let owner = vlie_declaration_index::resolve_type_id(ctx.db, "p", "Owner").unwrap();
    let hidden = vlie_declaration_index::resolve_type_id(ctx.db, "p", "Hidden").unwrap();
    let expr = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Path(_)).then_some(id))
        .unwrap();
    let range = ctx.expr_diagnostic_range(expr);
    check_member_visible(&mut ctx, owner, 1, expr);
    check_function_visible(&mut ctx, &ResolvedName::Error, range);
    assert!(ctx.in_progress.diagnostics.is_empty());
    check_member_visible(&mut ctx, owner, 0, expr);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::InaccessibleMember
    );
    assert_eq!(
        inaccessible_type_visibility(&ctx, hidden),
        Some(Visibility::PackagePrivate)
    );
    assert_eq!(inaccessible_type_visibility(&ctx, owner), None);
    report_inaccessible_type(&mut ctx, hidden, range);
    report_inaccessible_type(&mut ctx, owner, range);
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);
    assert_eq!(
        ctx.in_progress.diagnostics[1].kind,
        DiagnosticKind::InaccessibleType
    );
    assert_eq!(ctx.in_progress.diagnostics[1].range, range);
}

#[test]
fn java_qualifier_lookup_distinguishes_ambiguous_imports_and_values() {
    use vlie_hir_queries::Expr;
    use vlie_inference_type_attribution::member_type_projection::QualifierOutcome;
    let mut fixture = TestDb::new();
    fixture.add_java("package p; public class Same { public static int value; }");
    fixture.add_java("package q; public class Same { public static int value; }");
    let (file,_)=fixture.add_java("import p.*; import q.*; class C { void f() { int x = Same.value; int y = absent.value; unknown.call(); } }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 0);
    let path = |name: &str| {
        ctx.bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| match e {
                Expr::Path(p) if p.segments.first().is_some_and(|s| s == name) => Some(id),
                _ => None,
            })
            .unwrap()
    };
    let ambiguous = path("Same");
    let absent = path("absent");
    let unknown = path("unknown");
    assert!(matches!(
        classify_qualifier(&mut ctx, ambiguous),
        QualifierOutcome::Ambiguous(_)
    ));
    assert!(
        matches!(classify_qualifier(&mut ctx,absent),QualifierOutcome::UnresolvedValueQualifier(name,_) if name=="absent")
    );
    assert!(matches!(
        classify_qualifier(&mut ctx, unknown),
        QualifierOutcome::NotQualifier
    ));
}

#[test]
fn kotlin_nested_type_access_distinguishes_instance_and_classifier_receiver() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::Expr;
    use vlie_type_model::InferTy;
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Outer { class Inner }\nfun f(x: Outer) { x.Inner; Outer.Inner }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 1, 0);
    let owner = class(ctx.db, "Outer");
    let outer = applied(ctx.db, owner, vec![]);
    let fields: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::FieldAccess { receiver, name } if name == "Inner" => Some((id, *receiver)),
            _ => None,
        })
        .collect();
    assert_eq!(fields.len(), 2);
    let instance = nested_type_access(&mut ctx, fields[0].0, fields[0].1, outer, owner, "Inner")
        .expect("nested classifier");
    assert!(
        matches!(instance,InferTy::Resolved(t) if matches!(t.kind(ctx.db),TypeKind::Applied{base,..} if base.fqn(ctx.db).class_path.last().is_some_and(|n|n=="Inner")))
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KNestedClassViaInstance
    );
    ctx.in_progress.record_type_name(fields[1].1, owner);
    let _type = nested_type_access(&mut ctx, fields[1].0, fields[1].1, outer, owner, "Inner")
        .expect("classifier receiver");
    assert!(
        nested_type_access(&mut ctx, fields[1].0, fields[1].1, outer, owner, "Absent").is_none()
    );
    assert_eq!(
        ctx.in_progress
            .diagnostics
            .iter()
            .filter(|d| d.kind == DiagnosticKind::KNestedClassViaInstance)
            .count(),
        1
    );
}

#[test]
fn ordinary_kotlin_value_resolution_precedes_context_sensitive_enum_entry() {
    use vlie_hir_queries::Expr;
    use vlie_type_model::InferTy;
    let (mut fixture, file) = TestDb::single_kotlin(
        "enum class Choice { ONE,TWO }\nfun f() { val TWO=1; ONE; TWO; THREE; 2 }",
    );
    fixture.seal_workspace();
    let mut versions =
        vlie_salsa::resolve_target_versions(fixture.db(), file.file_id(fixture.db()));
    versions.kotlin_features = versions
        .kotlin_features
        .with("ContextSensitiveResolutionUsingExpectedType", true);
    let input = vlie_salsa::LanguageVersions::new(fixture.db(), Default::default(), versions);
    fixture.db_mut().set_language_versions(input);
    let mut ctx = context(fixture.db(), file, 1, 0);
    let owner = class(ctx.db, "Choice");
    let expected = InferTy::Resolved(applied(ctx.db, owner, vec![]));
    let one = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| match e {
            Expr::Path(p) if p.segments.first().is_some_and(|name| name == "ONE") => Some(id),
            _ => None,
        })
        .unwrap();
    let two = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| match e {
            Expr::Path(p) if p.segments.first().is_some_and(|name| name == "TWO") => Some(id),
            _ => None,
        })
        .unwrap();
    let three = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| match e {
            Expr::Path(p) if p.segments.first().is_some_and(|name| name == "THREE") => Some(id),
            _ => None,
        })
        .unwrap();
    assert!(resolve_context_operand(&mut ctx, one, &InferTy::IntLiteral).is_none());
    assert_eq!(
        resolve_context_operand(&mut ctx, one, &expected),
        Some(expected.clone())
    );
    assert!(
        matches!(ctx.in_progress.path_resolutions.get(one),Some(vlie_name_resolution::ResolvedName::Member {owner:found,..}) if *found==owner)
    );
    assert!(resolve_context_operand(&mut ctx, two, &expected).is_none());
    assert!(resolve_context_operand(&mut ctx, three, &expected).is_none());
}

#[test]
fn context_sensitive_tested_type_resolves_nested_classifier_after_ordinary_lookup() {
    use vlie_item_tree::{Name, TypeRef};
    use vlie_type_model::InferTy;
    let (mut fixture, file) = TestDb::single_kotlin(
        "sealed interface Choice { class Some : Choice }\nclass Ordinary\nfun f() {}",
    );
    fixture.seal_workspace();
    let mut versions =
        vlie_salsa::resolve_target_versions(fixture.db(), file.file_id(fixture.db()));
    versions.kotlin_features = versions
        .kotlin_features
        .with("ContextSensitiveResolutionUsingExpectedType", true);
    let input = vlie_salsa::LanguageVersions::new(fixture.db(), Default::default(), versions);
    fixture.db_mut().set_language_versions(input);
    let mut ctx = context(fixture.db(), file, 2, 0);
    let expected = InferTy::Resolved(applied(ctx.db, class(ctx.db, "Choice"), vec![]));
    let some = resolve_tested_type(
        &mut ctx,
        &TypeRef::named([], Name::new("Some")),
        None,
        &expected,
        None,
    );
    assert!(
        matches!(some.kind(ctx.db),TypeKind::Applied{base,..} if base.fqn(ctx.db).class_path.last().is_some_and(|s|s=="Some"))
    );
    let ordinary = resolve_tested_type(
        &mut ctx,
        &TypeRef::named([], Name::new("Ordinary")),
        None,
        &expected,
        None,
    );
    assert!(
        matches!(ordinary.kind(ctx.db),TypeKind::Applied{base,..} if *base==class(ctx.db,"Ordinary"))
    );
    assert!(
        resolve_tested_type(
            &mut ctx,
            &TypeRef::named([], Name::new("Absent")),
            None,
            &expected,
            None
        )
        .has_error(ctx.db)
    );
}

#[test]
fn record_component_types_substitute_explicit_and_inherited_arguments() {
    use vlie_type_model::InferTy;
    let (mut fixture, file) = TestDb::single_java(
        "interface G<T> {} class Value {} record Box<T>(T value, int count) implements G<T> {} record Plain(int x) {} class Other { void f() {} }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 4, 0);
    let box_id = class(ctx.db, "Box");
    let value = applied(ctx.db, class(ctx.db, "Value"), vec![]);
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let raw = applied(ctx.db, box_id, vec![]);
    let instantiated = applied(ctx.db, box_id, vec![TypeArg::Invariant(value)]);
    let matched = applied(ctx.db, class(ctx.db, "G"), vec![TypeArg::Invariant(value)]);
    let expected = vec![value.with_nullability_stripped(ctx.db), int];
    let check = |record, matched| {
        let components = record_component_types(&ctx, record, &matched).expect("record components");
        assert_eq!(
            components
                .into_iter()
                .map(|t| t.with_nullability_stripped(ctx.db))
                .collect::<Vec<_>>(),
            expected
        );
    };
    check(instantiated, InferTy::IntLiteral);
    check(raw, InferTy::Resolved(instantiated));
    check(raw, InferTy::Resolved(matched));
    assert_eq!(
        record_component_types(
            &ctx,
            applied(ctx.db, class(ctx.db, "Plain"), vec![]),
            &InferTy::IntLiteral
        ),
        Some(vec![int])
    );
    assert!(record_component_types(&ctx, raw, &InferTy::IntLiteral).is_none());
    assert!(record_component_types(&ctx, raw, &InferTy::Resolved(raw)).is_none());
    assert!(record_component_types(&ctx, raw, &InferTy::Resolved(value)).is_none());
    assert!(record_component_types(&ctx, value, &InferTy::Resolved(value)).is_none());
    assert!(record_component_types(&ctx, int, &InferTy::Resolved(int)).is_none());
}

#[test]
fn raw_java_field_reads_erase_only_instance_members() {
    let (mut fixture, file) = TestDb::single_java(
        "class Value {} class Box<T> {} class Owner<T extends Value> { Box<T> field; static Box<Value> shared; void f() {} }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 2);
    let owner = class(ctx.db, "Owner");
    let box_id = class(ctx.db, "Box");
    let value = applied(ctx.db, class(ctx.db, "Value"), vec![]);
    let parameter = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::Unknown,
    );
    let declared = applied(ctx.db, box_id, vec![TypeArg::Invariant(parameter)]);
    let concretized = applied(ctx.db, box_id, vec![TypeArg::Invariant(value)]);
    let raw = applied(ctx.db, owner, vec![]);
    let typed = applied(ctx.db, owner, vec![TypeArg::Invariant(value)]);
    let erased = field_type_through_receiver(&ctx, owner, 0, declared, raw, raw);
    assert!(
        matches!(erased.kind(ctx.db),TypeKind::Applied {base,args,..} if *base==box_id && args.is_empty())
    );
    let projected = field_type_through_receiver(&ctx, owner, 0, declared, typed, typed);
    assert!(
        matches!(projected.kind(ctx.db),TypeKind::Applied {base,args,..}
        if *base==box_id && matches!(args.as_ref(),[TypeArg::Invariant(arg)]
            if arg.with_nullability_stripped(ctx.db)==value.with_nullability_stripped(ctx.db)
                && arg.nullability(ctx.db)==Nullability::Unknown))
    );
    assert_eq!(
        field_type_through_receiver(&ctx, owner, 1, concretized, raw, raw),
        concretized
    );
}

#[test]
fn callback_top_distinguishes_attributed_lambda_inputs_from_ordinary_locals() {
    use vlie_hir_queries::Expr;
    use vlie_inference_context::context::LambdaReceiver;
    use vlie_name_resolution::ResolvedName;
    use vlie_type_model::InferTy;
    let mut fixture = TestDb::new();
    fixture.add_kotlin("package kotlin\nopen class Any");
    let (file, _) = fixture.add_kotlin(
        "class Value\nfun f(ordinary: Any) { use { parameter -> parameter; this }; ordinary }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 1, 0);
    let any = applied(
        ctx.db,
        vlie_declaration_index::resolve_type_id(ctx.db, "kotlin", "Any").unwrap(),
        vec![],
    );
    let concrete = applied(ctx.db, class(ctx.db, "Value"), vec![]);
    let read = |name: &str| {
        ctx.bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                Expr::Path(path) if path.segments.last().is_some_and(|s| s == name) => Some(id),
                _ => None,
            })
            .unwrap()
    };
    let parameter = read("parameter");
    let ordinary = read("ordinary");
    let lambda = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Lambda { .. }).then_some(id))
        .unwrap();
    let this = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::This { .. }).then_some(id))
        .unwrap();
    assert!(!known_callback_top(&ctx, parameter));
    assert!(!known_callback_top(&ctx, this));
    let bindings: Vec<_> = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .filter_map(|(id, binding)| match binding.name.as_str() {
            "parameter" => Some((id, parameter)),
            "ordinary" => Some((id, ordinary)),
            _ => None,
        })
        .collect();
    assert_eq!(bindings.len(), 2);
    for (binding, read) in bindings {
        ctx.in_progress
            .path_resolutions
            .insert(read, ResolvedName::Local(binding));
        ctx.binding_types.insert(binding, InferTy::Resolved(any));
    }
    assert!(!known_callback_top(&ctx, parameter));
    ctx.lambda_targets.insert(lambda, Type::new_unit(ctx.db));
    assert!(known_callback_top(&ctx, parameter));
    assert!(!known_callback_top(&ctx, ordinary));
    let scope = ctx
        .bwsm
        .scopes
        .lambda_scopes(ctx.bwsm.scopes.scope_of(this))
        .next()
        .unwrap();
    ctx.lambda_receiver_scopes.insert(
        scope,
        LambdaReceiver {
            lambda,
            ty: concrete,
        },
    );
    assert!(!known_callback_top(&ctx, this));
    ctx.lambda_receiver_scopes
        .insert(scope, LambdaReceiver { lambda, ty: any });
    assert!(known_callback_top(&ctx, this));
    let variable = ctx.pcla.variable(lambda, 0);
    let raw = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: variable,
            flavour: vlie_type_model::InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    ctx.in_progress
        .record_expr(ordinary, InferTy::Resolved(raw));
    assert!(!known_callback_top(&ctx, ordinary));
    ctx.pcla.push_input_view(vec![(variable, any)]);
    assert!(known_callback_top(&ctx, ordinary));
    ctx.pcla.pop_input_view();
    assert!(!known_callback_top(&ctx, ordinary));
}

#[test]
fn local_class_signature_resolves_lexical_class_and_type_parameter() {
    use vlie_inference_context::context::InferenceContext;
    use vlie_item_tree::{Name, TypeRef};
    use vlie_type_model::InferTy;
    let (mut fixture, file) = TestDb::single_java(
        "class Outer { void f() { class Prior {} class Local<T> { Prior prior; T value; T get() { return value; } } } }",
    );
    fixture.seal_workspace();
    let outer = context(fixture.db(), file, 0, 0);
    let prior =
        vlie_hir_queries::local_class_type_id(outer.db, &outer.bwsm.body, outer.func, 0).unwrap();
    let local =
        vlie_hir_queries::local_class_type_id(outer.db, &outer.bwsm.body, outer.func, 1).unwrap();
    let method = vlie_hir_queries::inner_member_function(outer.db, local, 2).unwrap();
    let ctx = InferenceContext::new(
        outer.db,
        method,
        vlie_hir_queries::function_body(outer.db, method),
        vlie_name_resolution::file_import_map(outer.db, file),
    );
    assert!(
        matches!(resolve_type_ref_in_body_scope(&ctx,&TypeRef::named([],Name::new("Prior")),None).kind(ctx.db),TypeKind::Applied{base,..} if *base==prior)
    );
    assert!(
        matches!(resolve_type_ref_in_body_scope(&ctx,&TypeRef::named([],Name::new("T")),None).kind(ctx.db),TypeKind::TypeParam{owner,index:0} if *owner==local)
    );
    assert!(
        resolve_type_ref_in_body_scope(&ctx, &TypeRef::named([], Name::new("Absent")), None)
            .has_error(ctx.db)
    );
    assert!(
        matches!(local_or_anon_member_type(&ctx,local,0),InferTy::Resolved(t) if matches!(t.kind(ctx.db),TypeKind::Applied{base,..} if *base==prior))
    );
    assert!(
        matches!(local_or_anon_member_type(&ctx,local,1),InferTy::Resolved(t) if matches!(t.kind(ctx.db),TypeKind::TypeParam{owner,index:0} if *owner==local))
    );
    assert!(
        matches!(local_or_anon_member_type(&ctx,local,2),InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    assert!(
        matches!(local_or_anon_member_type(&ctx,local,99),InferTy::Resolved(t) if t.has_error(ctx.db))
    );
}

#[test]
fn local_kotlin_property_member_supplies_written_and_inferred_types() {
    use vlie_hir_queries::{InnerClass, InnerMember, InnerStep};
    use vlie_test_mocks::body_inference::{MockBodyType, with_body_types};
    use vlie_type_model::InferTy;
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Value\nfun f() { class Local { val written: Value = Value(); val inferred = 2; fun method() {} } }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    let local = vlie_hir_queries::local_class_type_id(ctx.db, &ctx.bwsm.body, ctx.func, 0).unwrap();
    assert!(
        matches!(local_or_anon_member_type(&ctx,local,0),InferTy::Resolved(t) if matches!(t.kind(ctx.db),TypeKind::Applied{base,..} if *base==class(ctx.db,"Value")))
    );
    let inferred = ctx.func.child(
        ctx.db,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Property(1),
        },
    );
    assert!(
        matches!(local_or_anon_member_type(&ctx,local,1),InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    with_body_types(
        ctx.db,
        &[(inferred, MockBodyType::Primitive(PrimitiveType::Int))],
        || {
            assert_eq!(
                local_or_anon_member_type(&ctx, local, 1),
                InferTy::Resolved(Type::new_primitive(ctx.db, PrimitiveType::Int))
            );
        },
    );
    assert_eq!(ctx.implicit_returns_read_snapshot().len(), 1);
    assert!(
        matches!(local_or_anon_member_type(&ctx,local,2),InferTy::Resolved(t) if t.has_error(ctx.db))
    );
}

#[test]
fn bare_name_visibility_distinguishes_hidden_member_local_and_unknown_name() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::Expr;
    let mut fixture = TestDb::new();
    fixture.add_java("package p; public class Parent { int hidden; public int visible; }");
    let (file,_)=fixture.add_java("package q; class Child extends p.Parent { int f(int local) { return hidden + visible + local + absent; } }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 0);
    let read = |name: &str| {
        ctx.bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                Expr::Path(path) if path.segments.last().is_some_and(|s| s == name) => Some(id),
                _ => None,
            })
            .unwrap()
    };
    let names = [
        ("hidden", read("hidden")),
        ("visible", read("visible")),
        ("local", read("local")),
        ("absent", read("absent")),
    ];
    for (name, expr) in names {
        let scope = ctx.bwsm.scopes.scope_of(expr);
        assert_eq!(
            report_bare_name_inaccessible(&mut ctx, scope, name, expr),
            name != "absent"
        );
    }
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::InaccessibleMember
    );
}

#[test]
fn unresolved_type_ref_reports_java_creation_but_preserves_scoped_type_names() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::Expr;
    use vlie_item_tree::{Name, TypeRef};
    let (mut fixture, file) = TestDb::single_java(
        "class Named {} class Owner<T> { void f() { class Local {} new Local(); new Named(); new Missing(); new pkg.Absent(); } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 1, 0);
    let creations: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::New { type_ref, .. } => Some((id, type_ref.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(creations.len(), 4);
    for (expr, type_ref) in creations {
        report_unresolved_type_ref(&mut ctx, expr, &type_ref);
        report_unresolved_type_ref(&mut ctx, expr, &TypeRef::named([], Name::new("T")));
    }
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);
    assert!(
        ctx.in_progress
            .diagnostics
            .iter()
            .all(|d| d.kind == DiagnosticKind::UnresolvedTypeRef)
    );
    let (mut fixture, file) = TestDb::single_kotlin("fun f() { Missing() }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 0);
    let call = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Call { .. }).then_some(id))
        .unwrap();
    report_unresolved_type_ref(&mut ctx, call, &TypeRef::named([], Name::new("Missing")));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn implicit_it_callback_top_requires_an_attributed_any_input() {
    use vlie_hir_queries::{Expr, ParameterlessLambda};
    use vlie_inference_context::state::ImplicitIt;
    let mut fixture = TestDb::new();
    fixture.add_kotlin("package kotlin\nopen class Any");
    let (file, _) = fixture.add_kotlin("class Value\nfun f() { use { it } }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 1, 0);
    let any = applied(
        ctx.db,
        vlie_declaration_index::resolve_type_id(ctx.db, "kotlin", "Any").unwrap(),
        vec![],
    );
    let value = applied(ctx.db, class(ctx.db, "Value"), vec![]);
    let read = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Path(path) if path.segments.last().is_some_and(|s| s == "it") => Some(id),
            _ => None,
        })
        .unwrap();
    let lambda = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Lambda { .. }).then_some(id))
        .unwrap();
    assert!(!known_callback_top(&ctx, read));
    for (ty, expected) in [(None, false), (Some(value), false), (Some(any), true)] {
        ctx.implicit_its.insert(
            lambda,
            Some(ImplicitIt {
                lambda: ParameterlessLambda::Own(lambda),
                ty,
            }),
        );
        assert_eq!(known_callback_top(&ctx, read), expected);
    }
    ctx.implicit_its.insert(lambda, None);
    assert!(!known_callback_top(&ctx, read));
}

#[test]
fn bare_property_lookup_preserves_accessor_use_site_for_writes() {
    use vlie_hir_queries::Expr;
    use vlie_name_resolution::ResolvedName;
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Holder { @get:SinceKotlin(\"99.0\") var getterNew: Int=1; @set:SinceKotlin(\"99.0\") var setterNew: Int=2; fun f() { getterNew = 3; setterNew = 4 } }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 2);
    let owner = class(ctx.db, "Holder");
    let candidate = |index| ResolvedName::Member {
        owner,
        member_index: index,
    };
    let scope = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Path(_)).then(|| ctx.bwsm.scopes.scope_of(id)))
        .unwrap();
    assert!(path_candidates(&ctx, scope, "getterNew").is_empty());
    assert_eq!(
        path_candidates_for_use(
            &ctx,
            scope,
            "getterNew",
            vlie_declaration_index::KotlinApiUseSite::Write
        )
        .as_slice(),
        &[candidate(0)]
    );
    assert_eq!(
        path_candidates(&ctx, scope, "setterNew").as_slice(),
        &[candidate(1)]
    );
    assert!(
        path_candidates_for_use(
            &ctx,
            scope,
            "setterNew",
            vlie_declaration_index::KotlinApiUseSite::Write
        )
        .is_empty()
    );
}

#[test]
fn hidden_property_recovery_honors_getter_and_setter_api_availability() {
    use vlie_declaration_index::KotlinApiUseSite;
    use vlie_declaration_types::FieldScope;
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Holder { @get:SinceKotlin(\"99.0\") private var getterNew: Int=1; @set:SinceKotlin(\"99.0\") private var setterNew: Int=2 }\nfun outside() {}",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    let receiver = applied(ctx.db, class(ctx.db, "Holder"), vec![]);
    let hidden = |name, use_site| {
        kotlin_property_hidden_for_use(&ctx, receiver, name, FieldScope::InstanceOnly, use_site)
    };
    assert!(!hidden("getterNew", KotlinApiUseSite::Read));
    assert!(hidden("getterNew", KotlinApiUseSite::Write));
    assert!(hidden("setterNew", KotlinApiUseSite::Read));
    assert!(!hidden("setterNew", KotlinApiUseSite::Write));
    assert!(hidden("getterNew", KotlinApiUseSite::Reference));
    assert!(hidden("setterNew", KotlinApiUseSite::Reference));
}

#[test]
fn recursive_projection_preserves_lower_bounds_and_projects_nested_wildcards() {
    let (mut fixture, file) =
        TestDb::single_java("class Lower {} class Box<T> {} class Owner<T> { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let owner = class(ctx.db, "Owner");
    let lower = applied(ctx.db, class(ctx.db, "Lower"), vec![]);
    let box_id = class(ctx.db, "Box");
    let parameter = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let boxed = |arg| applied(ctx.db, box_id, vec![arg]);
    let nested = boxed(TypeArg::Invariant(parameter));
    let project =
        |arg| project_wildcard_args(&ctx, owner, boxed(arg), &[TypeArg::Contravariant(lower)]);
    let contravariant = boxed(TypeArg::Contravariant(lower));
    assert_eq!(project(TypeArg::Invariant(parameter)), contravariant);
    assert_eq!(project(TypeArg::Covariant(parameter)), boxed(TypeArg::Star));
    assert_eq!(project(TypeArg::Contravariant(parameter)), contravariant);
    assert_eq!(
        project(TypeArg::Invariant(nested)),
        boxed(TypeArg::Covariant(contravariant))
    );
    assert_eq!(
        project(TypeArg::Covariant(nested)),
        boxed(TypeArg::Covariant(contravariant))
    );
    assert_eq!(
        project(TypeArg::Contravariant(nested)),
        boxed(TypeArg::Star)
    );
    assert_eq!(
        project(TypeArg::Invariant(lower)),
        boxed(TypeArg::Invariant(lower))
    );
    let array = Type::new(ctx.db, TypeKind::Array(nested), Nullability::NotNull);
    let projected_array = Type::new(ctx.db, TypeKind::Array(contravariant), Nullability::NotNull);
    assert_eq!(
        project_wildcard_args(&ctx, owner, array, &[TypeArg::Contravariant(lower)]),
        projected_array
    );
}
