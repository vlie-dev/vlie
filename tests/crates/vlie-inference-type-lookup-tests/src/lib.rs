// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused unit tests for inference type lookup.

#[cfg(test)]
use vlie_test_support as _;

#[cfg(test)]
mod tests {
    mod bare_branches;
    mod capture_contracts;
    mod implicit_branches;
    mod property_branches;
    mod scope_branches;

    inventory::submit! { vlie_test_mocks::body_inference::PROVIDER }

    use vlie_declaration_types::ItemLoc;
    use vlie_hir_queries::{Expr, FunctionLoc};
    use vlie_inference_context::context::{BodyTypeName, Expected, InferenceContext};
    use vlie_inference_type_lookup::{
        bare_type, body_scope_type_lookup as scope, implicit_parameter_context as implicit,
        property_type_inference as property,
    };
    use vlie_name_resolution::ResolvedName;
    use vlie_salsa::{Db, SourceFile, TypeId};
    use vlie_test_mocks::TestDb;
    use vlie_type_model::{
        CaptureSite, InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
    };

    fn context<'db>(fixture: &'db TestDb, file: SourceFile, item: u32) -> InferenceContext<'db> {
        let db = fixture.db();
        let func = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(item), 0);
        InferenceContext::new(
            db,
            func,
            vlie_hir_queries::function_body(db, func),
            vlie_name_resolution::file_import_map(db, file),
        )
    }

    fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: Vec<TypeArg<'db>>) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: args.into(),
                outer: None,
            },
            Nullability::NotNull,
        )
    }

    #[test]
    fn omitted_cast_arguments_are_recovered_from_the_tested_generic_supertype() {
        let (mut fixture, file) = TestDb::single_kotlin(
            "interface Parent<T>\nclass Child<T, U> : Parent<T>\nclass Other\nfun f() {} ",
        );
        fixture.seal_workspace();
        let ctx = context(&fixture, file, 3);
        let db = ctx.db;
        let find =
            |name| vlie_declaration_index::resolve_type_id(db, "", name).expect("source type");
        let parent = find("Parent");
        let child = find("Child");
        let other = find("Other");
        let known = TypeArg::Invariant(applied(db, other, vec![]));
        let operand = InferTy::Resolved(applied(db, parent, vec![known.clone()]));
        let bare = applied(db, child, vec![]);
        let complete = bare_type::complete(&ctx, &operand, bare);
        assert_eq!(
            complete,
            applied(db, child, vec![known.clone(), TypeArg::Star])
        );
        let explicit = applied(db, child, vec![TypeArg::Star, known]);
        assert_eq!(bare_type::complete(&ctx, &operand, explicit), explicit);
        let unrelated = InferTy::Resolved(applied(db, other, vec![]));
        assert_eq!(
            bare_type::complete(&ctx, &unrelated, bare),
            applied(db, child, vec![TypeArg::Star, TypeArg::Star])
        );
        assert_eq!(bare_type::complete(&ctx, &InferTy::IntLiteral, bare), bare);
        assert_eq!(
            bare_type::complete(&ctx, &operand, applied(db, other, vec![])),
            applied(db, other, vec![])
        );
    }

    #[test]
    fn java_raw_types_do_not_gain_omitted_arguments() {
        let (mut fixture, file) = TestDb::single_java("class A<T> { void f() {} }");
        fixture.seal_workspace();
        let ctx = context(&fixture, file, 0);
        let a = vlie_declaration_index::resolve_type_id(ctx.db, "", "A").expect("A");
        let bare = applied(ctx.db, a, vec![]);
        let parameterized = applied(ctx.db, a, vec![TypeArg::Star]);
        assert_eq!(
            bare_type::complete(&ctx, &InferTy::Resolved(parameterized), bare),
            bare
        );
    }

    #[test]
    fn enclosing_type_parameter_shadows_package_classifier_in_java() {
        let (mut fixture, file) =
            TestDb::single_java("class A<T> { void f() {} } class T {} class Other {}");
        fixture.seal_workspace();
        let ctx = context(&fixture, file, 0);
        let a = vlie_declaration_index::resolve_type_id(ctx.db, "", "A").expect("A");
        let other = vlie_declaration_index::resolve_type_id(ctx.db, "", "Other").expect("Other");
        assert!(
            matches!(scope::body_scope_type_name(&ctx,"T",None),Some(BodyTypeName::TypeVariable{owner,index:0}) if owner==a)
        );
        assert_eq!(scope::resolve_name_as_type_id(&ctx, "T", None), None);
        assert_eq!(
            scope::resolve_name_as_type_id(&ctx, "Other", None),
            Some(other)
        );
        assert_eq!(scope::resolve_name_as_type_id(&ctx, "Missing", None), None);
        assert_eq!(scope::innermost_class(&ctx), Some(a));
        assert!(scope::in_package_of(&ctx, a));
    }

    #[test]
    fn class_and_object_lookup_classify_value_receivers() {
        let (mut fixture, file) = TestDb::single_kotlin(
            "object Single\nclass Plain\nclass WithCompanion { companion object {} }\nfun f() { Single; Plain; WithCompanion } ",
        );
        fixture.seal_workspace();
        let mut ctx = context(&fixture, file, 3);
        let find =
            |name| vlie_declaration_index::resolve_type_id(ctx.db, "", name).expect("classifier");
        let single = find("Single");
        let plain = find("Plain");
        let with = find("WithCompanion");
        assert!(scope::is_singleton_classifier(
            &ctx,
            applied(ctx.db, single, vec![])
        ));
        assert!(!scope::is_singleton_classifier(
            &ctx,
            applied(ctx.db, plain, vec![])
        ));
        assert!(!scope::is_singleton_classifier(
            &ctx,
            Type::new_error(ctx.db)
        ));
        let expr = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| matches!(e, Expr::Path(..)).then_some(id))
            .expect("classifier path");
        assert!(scope::kotlin_classifier_value(&mut ctx, expr, single, &"Single".into()).is_none());
        assert!(
            matches!(scope::kotlin_classifier_value(&mut ctx,expr,with,&"WithCompanion".into()),Some(InferTy::Resolved(t)) if !t.has_error(fixture.db()))
        );
        assert!(
            matches!(scope::kotlin_classifier_value(&mut ctx,expr,plain,&"Plain".into()),Some(InferTy::Resolved(t)) if t.has_error(fixture.db()))
        );
        assert!(!scope::member_scope_is_static_context(&ctx, plain));
    }

    #[test]
    fn enum_constants_are_not_confused_with_fields_or_unknown_names() {
        let (mut fixture, file) = TestDb::single_java(
            "enum Choice { FIRST, SECOND; int other; void run() {} } class Test { void f() {} }",
        );
        fixture.seal_workspace();
        let ctx = context(&fixture, file, 1);
        let choice = vlie_declaration_index::resolve_type_id(ctx.db, "", "Choice").expect("Choice");
        assert!(scope::type_declares_enum_constant(&ctx, choice, "FIRST"));
        assert!(scope::type_declares_enum_constant(&ctx, choice, "SECOND"));
        for name in ["other", "run", "Missing"] {
            assert!(!scope::type_declares_enum_constant(&ctx, choice, name));
        }
    }

    #[test]
    fn projection_of_mutual_capture_bounds_terminates() {
        use vlie_type_views::capture_fixtures::{MutualCaptures, mutual_db};
        let (fixture, file) = mutual_db();
        let db = fixture.db();
        let captures = MutualCaptures::at(db, file, CaptureSite::Receiver);
        let para = captures.applied("Para", [TypeArg::Star, TypeArg::Star]);
        let shape = captures.applied("Shape", [TypeArg::Star, TypeArg::Covariant(para)]);
        assert_eq!(
            scope::upward_projection(db, captures.view, captures.s),
            shape
        );
        assert_eq!(
            scope::upward_projection(
                db,
                captures.view,
                captures.applied("Box", [TypeArg::Invariant(captures.s)])
            ),
            captures.applied("Box", [TypeArg::Covariant(shape)])
        );
    }

    #[test]
    fn invocation_projection_keeps_expression_capture_group() {
        use vlie_type_views::capture_fixtures::{MutualCaptures, mutual_db};
        let (fixture, file) = mutual_db();
        let db = fixture.db();
        let kept = MutualCaptures::at(db, file, CaptureSite::Expression(0));
        let boxed = kept.applied("Box", [TypeArg::Invariant(kept.s)]);
        assert_eq!(
            scope::project_invocation_captures(db, kept.view, boxed),
            boxed
        );
        let local = MutualCaptures::at(db, file, CaptureSite::Receiver);
        let show = kept.applied(
            "Show",
            [TypeArg::Invariant(kept.s), TypeArg::Invariant(local.p)],
        );
        let shape = kept.applied("Shape", [TypeArg::Star, TypeArg::Star]);
        let para = kept.applied("Para", [TypeArg::Covariant(shape), TypeArg::Star]);
        assert_eq!(
            scope::project_invocation_captures(db, kept.view, show),
            kept.applied(
                "Show",
                [TypeArg::Invariant(kept.s), TypeArg::Covariant(para)]
            )
        );
    }

    #[test]
    fn value_candidate_uses_fallback_when_no_member_is_value() {
        let (mut fixture, file) = TestDb::single_kotlin("class A\nfun f() {} ");
        fixture.seal_workspace();
        let ctx = context(&fixture, file, 1);
        let a = vlie_declaration_index::resolve_type_id(ctx.db, "", "A").expect("A");
        assert_eq!(scope::value_candidate(&ctx, &[]), ResolvedName::Error);
        assert_eq!(
            scope::value_candidate(&ctx, &[ResolvedName::Type(a), ResolvedName::Error]),
            ResolvedName::Type(a)
        );
        assert_eq!(
            scope::value_candidate(&ctx, &[ResolvedName::Error, ResolvedName::Type(a)]),
            ResolvedName::Error
        );
    }

    #[test]
    fn expected_context_controls_when_an_implicit_parameter_is_uninformed() {
        let (mut fixture, file) = TestDb::single_kotlin("fun f() { run { it } }");
        fixture.seal_workspace();
        let mut ctx = context(&fixture, file, 0);
        let ty = Type::new_primitive(ctx.db, PrimitiveType::Int);
        let unit = Type::new_unit(ctx.db);
        assert!(implicit::asks_nothing(&ctx));
        ctx.push_expected(Expected::Unknown);
        assert!(!implicit::asks_nothing(&ctx));
        ctx.push_expected(Expected::Type(InferTy::Resolved(ty)));
        assert!(!implicit::asks_nothing(&ctx));
        ctx.push_expected(Expected::Type(InferTy::Resolved(unit)));
        assert!(implicit::asks_nothing(&ctx));
        ctx.push_expected(Expected::Inferred(InferTy::Resolved(ty)));
        assert!(implicit::asks_nothing(&ctx));
    }

    #[test]
    fn open_call_record_requires_single_callback_and_resolved_plain_arguments() {
        let (mut fixture, file) =
            TestDb::single_kotlin("fun f() { first(); second(); third(); fourth() }");
        fixture.seal_workspace();
        let mut ctx = context(&fixture, file, 0);
        let calls: Vec<_> = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, e)| matches!(e, Expr::Call { .. }).then_some(id))
            .collect();
        assert_eq!(calls.len(), 4);
        let ty = Type::new_primitive(ctx.db, PrimitiveType::Int);
        let error = Type::new_error(ctx.db);
        implicit::record_open_call(&mut ctx, calls[0], [ty].into_iter(), 1);
        implicit::record_open_call(&mut ctx, calls[1], [ty].into_iter(), 2);
        implicit::record_open_call(&mut ctx, calls[2], [error].into_iter(), 1);
        ctx.push_expected(Expected::Unknown);
        implicit::record_open_call(&mut ctx, calls[3], [ty].into_iter(), 1);
        assert_eq!(ctx.open_calls.len(), 1);
        assert!(ctx.open_calls.contains(&calls[0]));
    }

    #[test]
    fn properties_without_initializers_or_inferred_getters_have_no_inferred_type() {
        use vlie_item_tree::Item;
        let (mut fixture, file) =
            TestDb::single_kotlin("class Value\nval written: Value get() = Value()\nfun f() {} ");
        fixture.seal_workspace();
        let ctx = context(&fixture, file, 2);
        let Item::Property(item) = &ctx.declarations(file).items[1] else {
            panic!("property")
        };
        let loc = ItemLoc::top_level(1);
        assert_eq!(
            property::inferred_property_type(&ctx, file, &loc, 0, item),
            None
        );
        assert!(property::own_value_type(&ctx, item, false).has_error(ctx.db));
        let ty =
            property::signature_type(&ctx, item, item.type_ref.as_ref().expect("written type"));
        assert!(!ty.has_error(ctx.db));
    }

    #[test]
    fn finality_follows_language_and_declaration_modifiers() {
        let mut fixture = TestDb::new();
        fixture.add_java("class JavaOpen {} final class JavaFinal {} interface JavaInterface {}");
        let (file, _) = fixture.add_kotlin(
            "class KotlinFinal
open class KotlinOpen
abstract class KotlinAbstract
sealed class KotlinSealed
object KotlinSingleton
fun f() {} ",
        );
        fixture.seal_workspace();
        let ctx = context(&fixture, file, 5);
        for (name, expected) in [
            ("JavaOpen", false),
            ("JavaFinal", true),
            ("JavaInterface", false),
            ("KotlinFinal", true),
            ("KotlinOpen", false),
            ("KotlinAbstract", false),
            ("KotlinSealed", false),
            ("KotlinSingleton", true),
        ] {
            let class = vlie_declaration_index::resolve_type_id(ctx.db, "", name).expect("class");
            assert_eq!(scope::is_final_class(&ctx, class), expected, "{name}");
        }
    }

    #[test]
    fn static_method_crosses_the_lexical_receiver_boundary() {
        let (mut fixture, file) = TestDb::single_java("class Outer { static void f() {} }");
        fixture.seal_workspace();
        let ctx = context(&fixture, file, 0);
        let outer = vlie_declaration_index::resolve_type_id(ctx.db, "", "Outer").expect("Outer");
        assert!(scope::immediate_body_is_static(&ctx));
        assert_eq!(scope::lexical_enclosing_classes(&ctx), [(outer, true)]);
        let (mut fixture, file) = TestDb::single_java("class Outer { void f() {} }");
        fixture.seal_workspace();
        let ctx = context(&fixture, file, 0);
        let outer = vlie_declaration_index::resolve_type_id(ctx.db, "", "Outer").expect("Outer");
        assert!(!scope::immediate_body_is_static(&ctx));
        assert_eq!(scope::lexical_enclosing_classes(&ctx), [(outer, false)]);
    }

    #[test]
    fn java_private_visibility_checks_the_enclosing_nest() {
        use vlie_item_tree::Visibility;
        let (mut fixture, file) = TestDb::single_java("class A { void f() {} } class B {} ");
        fixture.seal_workspace();
        let ctx = context(&fixture, file, 0);
        let a = vlie_declaration_index::resolve_type_id(ctx.db, "", "A").expect("A");
        let b = vlie_declaration_index::resolve_type_id(ctx.db, "", "B").expect("B");
        assert!(!scope::java_private_denied(&ctx, a, Visibility::Private));
        assert!(scope::java_private_denied(&ctx, b, Visibility::Private));
        assert!(!scope::java_private_denied(&ctx, b, Visibility::Public));
        assert!(!scope::java_private_denied(
            &ctx,
            b,
            Visibility::PackagePrivate
        ));
    }

    #[test]
    fn implicit_parameter_names_are_limited_to_enclosing_lambdas() {
        use vlie_hir_queries::ParameterlessLambda;
        use vlie_inference_context::state::ImplicitIt;
        let (mut fixture, file) =
            TestDb::single_kotlin("fun f() { val outside = 1; consume { it } }");
        fixture.seal_workspace();
        let mut ctx = context(&fixture, file, 0);
        let lambda = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| matches!(e, Expr::Lambda { .. }).then_some(id))
            .expect("lambda");
        let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
            panic!("lambda")
        };
        let parameterless = ParameterlessLambda::Own(lambda);
        let ty = Type::new_primitive(ctx.db, PrimitiveType::Int);
        ctx.implicit_its.insert(
            lambda,
            Some(ImplicitIt {
                lambda: parameterless,
                ty: Some(ty),
            }),
        );
        let inside = ctx.bwsm.scopes.scope_of(body);
        let it = implicit::named_in(&ctx, parameterless, inside).expect("implicit parameter");
        assert_eq!(it.ty, Some(ty));
        assert_eq!(it.lambda, parameterless);
        ctx.implicit_its.insert(lambda, None);
        assert!(implicit::named_in(&ctx, parameterless, inside).is_none());
    }

    #[test]
    fn omitted_property_reads_the_initializer_body_even_when_it_has_no_result() {
        use vlie_item_tree::Item;
        let (mut fixture, file) =
            TestDb::single_kotlin("val inferred = 1\nval written: Int get() = 2\nfun f() {} ");
        fixture.seal_workspace();
        let ctx = context(&fixture, file, 2);
        let Item::Property(inferred) = &ctx.declarations(file).items[0] else {
            panic!("property")
        };
        let Item::Property(written) = &ctx.declarations(file).items[1] else {
            panic!("property")
        };
        let fresh = context(&fixture, file, 2);
        let (fresh, _) = fresh.fixup_with_lowering_facts(
            vec![],
            |_, _| vec![],
            |_| vlie_inference_context::state::BodyLoweringFacts::empty(),
        );
        assert!(fresh.implicit_returns_read().is_empty());
        let loc = ItemLoc::top_level(0);
        let body = FunctionLoc::of_member(ctx.db, file.file_id(ctx.db), loc.clone(), 0);
        assert_eq!(
            property::inferred_property_type(&ctx, file, &loc, 0, inferred),
            None
        );
        assert_eq!(
            property::inferred_property_type(&ctx, file, &ItemLoc::top_level(1), 0, written),
            None
        );
        let (result, _) = ctx.fixup_with_lowering_facts(
            vec![],
            |_, _| vec![],
            |_| vlie_inference_context::state::BodyLoweringFacts::empty(),
        );
        assert_eq!(result.implicit_returns_read(), [body]);
    }

    #[test]
    fn declared_member_scope_resolves_nested_generic_names() {
        use vlie_item_tree::{Name, TypeRef};
        let (mut fixture, file) =
            TestDb::single_java("class A<T> { <U> void f() {} } class Box<T> {}");
        fixture.seal_workspace();
        let ctx = context(&fixture, file, 0);
        let db = ctx.db;
        let a = vlie_declaration_index::resolve_type_id(db, "", "A").expect("A");
        let box_id = vlie_declaration_index::resolve_type_id(db, "", "Box").expect("Box");
        let own = scope::own_type_param_owner(&ctx).expect("method's generic owner");
        assert_ne!(own, a);
        let name = |s| TypeRef::named([], Name::new(s));
        let method = scope::resolve_via_method_type_param_scope(&ctx, &name("U"));
        let class = scope::resolve_via_method_type_param_scope(&ctx, &name("T"));
        assert!(matches!(method.kind(db),TypeKind::TypeParam{owner,index:0} if *owner==own));
        assert!(matches!(class.kind(db),TypeKind::TypeParam{owner,index:0} if *owner==a));
        let parameterized = TypeRef::Named {
            qualifier: Box::new([]),
            name: Name::new("Box"),
            type_args: Box::new([name("U")]),
            qualifier_args: Box::new([]),
            nullable: Nullability::Unknown,
        };
        let resolved = scope::resolve_via_method_type_param_scope(&ctx, &parameterized);
        assert!(
            matches!(resolved.kind(db),TypeKind::Applied{base,args,..} if *base==box_id && args.as_ref()==[TypeArg::Invariant(method)])
        );
        assert!(scope::resolve_via_method_type_param_scope(&ctx, &name("Missing")).has_error(db));
        let owners = scope::rigid_type_param_owners(&ctx);
        assert!(owners.contains(&a));
        assert!(owners.contains(&own));
    }

    #[test]
    fn qualified_super_call_reports_skipped_override_with_matching_signature() {
        let mut fixture = TestDb::new();
        fixture.add_java("package java.lang; public class Object {}");
        let (file,_)=fixture.add_java("interface Root { default void read(int value) {} default void read(boolean value) {} } interface Left extends Root {} interface Right extends Root { default void read(int value) {} } class Consumer implements Left, Right { void f() { Left.super.read(1); Left.super.read(true); } }");
        fixture.seal_workspace();
        let mut ctx = context(&fixture, file, 3);
        let root = vlie_declaration_index::resolve_type_id(ctx.db, "", "Root").expect("Root");
        let left = vlie_declaration_index::resolve_type_id(ctx.db, "", "Left").expect("Left");
        let super_ty = applied(ctx.db, left, vec![]);
        let members = ctx.type_decl(root).members(ctx.db);
        let read: Vec<_> = members
            .iter()
            .filter(|member| member.name.as_str() == "read")
            .map(|member| member.member_index)
            .collect();
        assert_eq!(read.len(), 2);
        let calls: Vec<_> = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, e)| {
                matches!(e,Expr::Call{method_name,..} if method_name=="read").then_some(id)
            })
            .collect();
        assert_eq!(calls.len(), 2);
        scope::report_overridden_default_super_call(&mut ctx, calls[1], super_ty, (root, read[1]));
        assert!(ctx.in_progress.diagnostics.is_empty());
        scope::report_overridden_default_super_call(&mut ctx, calls[0], super_ty, (root, u32::MAX));
        assert!(ctx.in_progress.diagnostics.is_empty());
        scope::report_overridden_default_super_call(&mut ctx, calls[0], super_ty, (root, read[0]));
        assert_eq!(ctx.in_progress.diagnostics.len(), 1);
        assert_eq!(
            ctx.in_progress.diagnostics[0].kind,
            vlie_diagnostics::DiagnosticKind::OverriddenDefaultSuperCall
        );
    }

    #[test]
    fn same_erasure_without_subsignature_does_not_skip_override() {
        let mut fixture = TestDb::new();
        fixture.add_java("package java.lang; public class Object {}");
        let (file,_)=fixture.add_java("class Box<T> {} class First {} class Second {} interface Root { default void read(Box<First> value) {} } interface Left extends Root {} interface Right extends Root { default void read(Box<Second> value) {} } class Consumer implements Left, Right { void f(Box<First> value) { Left.super.read(value); } }");
        fixture.seal_workspace();
        let mut ctx = context(&fixture, file, 6);
        let root = vlie_declaration_index::resolve_type_id(ctx.db, "", "Root").expect("Root");
        let left = vlie_declaration_index::resolve_type_id(ctx.db, "", "Left").expect("Left");
        let declared = ctx
            .type_decl(root)
            .members(ctx.db)
            .iter()
            .find(|member| member.name.as_str() == "read")
            .expect("read")
            .member_index;
        let call = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| {
                matches!(e,Expr::Call{method_name,..} if method_name=="read").then_some(id)
            })
            .expect("default call");
        scope::report_overridden_default_super_call(
            &mut ctx,
            call,
            applied(fixture.db(), left, vec![]),
            (root, declared),
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
    }

    #[test]
    fn property_smart_cast_stability_accounts_for_mutability_getter_and_final_receiver() {
        use vlie_diagnostics::DiagnosticKind;
        let (mut fixture, file) = TestDb::single_kotlin(
            "open class Base { open val flexible = 1; var mutable = 2; val computed get() = 3; val stable = 4 } class Child : Base()\nfun f() {} ",
        );
        fixture.seal_workspace();
        let ctx = context(&fixture, file, 2);
        let base = vlie_declaration_index::resolve_type_id(ctx.db, "", "Base").expect("Base");
        let child = vlie_declaration_index::resolve_type_id(ctx.db, "", "Child").expect("Child");
        let base_ty = applied(ctx.db, base, vec![]);
        let child_ty = applied(ctx.db, child, vec![]);
        let decl = ctx.type_decl(base);
        let members = decl.members(ctx.db);
        let member = |name| {
            members
                .iter()
                .find(|m| m.name.as_str() == name)
                .expect("member")
                .member_index
        };
        assert_eq!(
            scope::member_property_stability(&ctx, base, member("flexible"), base_ty),
            Some(Err(DiagnosticKind::KOpenPropertySmartcastImpossible))
        );
        assert_eq!(
            scope::member_property_stability(&ctx, base, member("flexible"), child_ty),
            Some(Ok(()))
        );
        assert_eq!(
            scope::member_property_stability(&ctx, base, member("mutable"), child_ty),
            Some(Err(DiagnosticKind::KMutablePropertySmartcastImpossible))
        );
        assert_eq!(
            scope::member_property_stability(&ctx, base, member("computed"), child_ty),
            Some(Err(DiagnosticKind::KCustomGetterSmartcastImpossible))
        );
        assert_eq!(
            scope::member_property_stability(&ctx, base, member("stable"), base_ty),
            Some(Ok(()))
        );
        assert_eq!(
            scope::member_property_stability(&ctx, base, u32::MAX, base_ty),
            None
        );
    }

    #[test]
    fn class_identity_types_and_bounds_preserve_enclosing_generic_arguments() {
        let (mut fixture, file) =
            TestDb::single_java("class Base<T> {} class Child<U> extends Base<U> { void f() {} }");
        fixture.seal_workspace();
        let ctx = context(&fixture, file, 1);
        let base = vlie_declaration_index::resolve_type_id(ctx.db, "", "Base").expect("Base");
        let child = vlie_declaration_index::resolve_type_id(ctx.db, "", "Child").expect("Child");
        assert_eq!(
            scope::enclosing_class_type(&ctx),
            applied(ctx.db, child, vec![])
        );
        let identity = scope::enclosing_class_type_with_identity_args(&ctx);
        let TypeKind::Applied {
            base: actual, args, ..
        } = identity.kind(ctx.db)
        else {
            panic!("identity type")
        };
        assert_eq!(*actual, child);
        let [TypeArg::Invariant(variable)] = args.as_ref() else {
            panic!("identity arguments")
        };
        assert!(
            matches!(variable.kind(ctx.db),TypeKind::TypeParam{owner,index:0} if *owner==child)
        );
        let supertype = scope::enclosing_named_superclass_type(&ctx);
        assert!(
            matches!(supertype.kind(ctx.db),TypeKind::Applied{base:actual,args,..} if *actual==base && args.as_ref()==[TypeArg::Invariant(*variable)])
        );
        assert_eq!(scope::implicit_receiver_candidates(&ctx), [identity]);
        assert!(scope::bounds_fully_resolved(
            &ctx,
            Type::new_primitive(ctx.db, PrimitiveType::Int)
        ));
        assert!(!scope::bounds_fully_resolved(&ctx, Type::new_error(ctx.db)));
    }

    #[test]
    fn informed_branch_frame_requires_a_result_that_informs_the_target() {
        let (mut fixture, file) = TestDb::single_kotlin(
            "fun f(flag: Boolean, x: Int) { if (flag) x else 1; if (flag) 2 else 3 }",
        );
        fixture.seal_workspace();
        let mut ctx = context(&fixture, file, 0);
        let branches: Vec<_> = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, e)| matches!(e, Expr::If { .. }).then_some(id))
            .collect();
        assert_eq!(branches.len(), 2);
        assert!(matches!(
            implicit::informed_frame(&mut ctx, branches[0]),
            Some(Expected::Unknown)
        ));
        assert!(implicit::informed_frame(&mut ctx, branches[1]).is_none());
        ctx.push_expected(Expected::Unknown);
        assert!(implicit::informed_frame(&mut ctx, branches[0]).is_none());
    }
}
