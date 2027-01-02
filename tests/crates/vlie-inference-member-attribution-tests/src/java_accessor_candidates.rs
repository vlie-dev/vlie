// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixtures::{applied, class, context};
use vlie_inference_context::state::JavaPropertyAccessor;
use vlie_inference_member_attribution::java_accessor_candidates::getter_names;
use vlie_salsa::TypeId;
use vlie_test_mocks::TestDb;
use vlie_type_model::{PrimitiveType, Type};

pub(crate) fn accessor<'db>(
    owner: TypeId<'db>,
    ret: Type<'db>,
    outer: Option<Type<'db>>,
) -> JavaPropertyAccessor<'db> {
    use vlie_inference_context::state::{Candidate, CandidateResult, TypeArgFit};
    use vlie_name_resolution::ResolvedName;
    JavaPropertyAccessor {
        member: (owner, 0),
        candidate: Candidate {
            name: ResolvedName::Member {
                owner,
                member_index: 0,
            },
            method_name: "getValue".into(),
            type_params: None,
            params: vec![],
            kotlin_mapping: None,
            result: CandidateResult::declared(ret),
            varargs: false,
            polymorphic_signature: false,
            throws: vec![],
            thrown: vec![],
            accessible: true,
            is_abstract: false,
            cls_subst: None,
            type_arg_fit: TypeArgFit::Fits,
            called_on: None,
            dispatch: None,
            extended: None,
        },
        outer,
    }
}

#[test]
fn java_getter_candidates_follow_inheritance_and_acronym_mapping() {
    let mut fixture = TestDb::new();
    fixture.add_java("class Base { public int getURL() { return 1; } public int getUrl() { return 2; } public int getURL(int arg) { return arg; } public void getEmpty() {} } class Child extends Base {} ");
    let (file, _) = fixture.add_kotlin("fun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let receiver = applied(ctx.db, class(ctx.db, "Child"), vec![]);
    let mut names = getter_names(&ctx, receiver, "url");
    names.sort();
    assert_eq!(
        names.iter().map(|name| name.as_str()).collect::<Vec<_>>(),
        vec!["getURL", "getUrl"]
    );
    assert!(getter_names(&ctx, receiver, "absent").is_empty());
    assert!(getter_names(&ctx, Type::new_primitive(ctx.db, PrimitiveType::Int), "url").is_empty());
}

#[test]
fn java_accessor_lookup_rejects_static_generic_and_parameterized_getters() {
    let mut fixture = TestDb::new();
    fixture.add_java("class Bean { public static int getA() { return 1; } public <T> T getB() { return null; } public int getC(int x) { return x; } public int getD() { return 1; } public boolean isReady() { return true; } }");
    let (file, _) = fixture.add_kotlin("fun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let bean = applied(ctx.db, class(ctx.db, "Bean"), vec![]);
    for name in ["a", "b", "c", "ready"] {
        assert!(getter_names(&ctx, bean, name).is_empty());
    }
    assert_eq!(
        getter_names(&ctx, bean, "d")
            .iter()
            .map(|n| n.as_str())
            .collect::<Vec<_>>(),
        vec!["getD"]
    );
    assert_eq!(
        getter_names(&ctx, bean, "isReady")
            .iter()
            .map(|n| n.as_str())
            .collect::<Vec<_>>(),
        vec!["isReady"]
    );
}

#[test]
fn java_subclass_exposes_inherited_kotlin_getter_only_when_accessible() {
    let mut fixture = TestDb::new();
    fixture.add_kotlin(
        "open class Parent { fun getValue(): Int = 1; private fun getSecret(): Int = 2 }",
    );
    fixture.add_java("class Child extends Parent {}");
    let (file, _) = fixture.add_kotlin("fun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let parent = applied(ctx.db, class(ctx.db, "Parent"), vec![]);
    let child = applied(ctx.db, class(ctx.db, "Child"), vec![]);
    assert!(getter_names(&ctx, parent, "value").is_empty());
    assert_eq!(
        getter_names(&ctx, child, "value")
            .iter()
            .map(|n| n.as_str())
            .collect::<Vec<_>>(),
        vec!["getValue"]
    );
    assert!(getter_names(&ctx, child, "secret").is_empty());
}

#[test]
fn accessor_results_substitute_enclosing_type_and_adapt_annotation_class_value() {
    use vlie_inference_member_attribution::java_accessor_candidates::JavaPropertyAccessorOps;
    use vlie_inference_member_attribution::member_access_and_type_resolution::{
        reaches_candidate, resolve_new_class_type,
    };
    use vlie_item_tree::{Name, TypeRef};
    use vlie_salsa::WellKnownType;
    use vlie_type_model::{Nullability, TypeArg, TypeKind};
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Class<T> {}");
    fixture.add_kotlin("package kotlin.reflect\ninterface KClass<T : Any>");
    fixture.add_java("class Value {} class Outer<T> { class Inner { T getValue() { return null; } } } @interface Marker { Class<?> type(); }");
    fixture
        .add_kotlin("open class Base { private fun getHidden(): Int = 0 }\nclass Child : Base()");
    let (file, _) = fixture.add_kotlin("fun f() {}");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 0);
    let owner = class(ctx.db, "Outer");
    let value = applied(ctx.db, class(ctx.db, "Value"), vec![]);
    let outer = applied(ctx.db, owner, vec![TypeArg::Invariant(value)]);
    let inner = resolve_new_class_type(
        &mut ctx,
        &TypeRef::named([], Name::new("Inner")),
        Some(outer),
        None,
    );
    let TypeKind::Applied { base: inner, .. } = inner.kind(ctx.db) else {
        panic!("inner class");
    };
    let parameter = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let mut getter = accessor(*inner, parameter, Some(outer));
    assert_eq!(getter.result(&ctx), value);
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    assert_eq!(getter.project_result(&ctx, int), int);
    let class_ty = applied(
        ctx.db,
        vlie_declaration_index::resolve_type_id(ctx.db, "java.lang", "Class").unwrap(),
        vec![TypeArg::Star],
    );
    let marker = accessor(class(ctx.db, "Marker"), class_ty, None);
    assert!(
        matches!(marker.result(&ctx).kind(ctx.db),TypeKind::Applied {base,args,..}
        if base.is(ctx.db,WellKnownType::KotlinKClass) && args.as_ref()==[TypeArg::Star])
    );
    assert_eq!(marker.project_result(&ctx, class_ty), marker.result(&ctx));
    assert_eq!(getter.project_result(&ctx, class_ty), class_ty);
    assert!(reaches_candidate(&ctx, *inner, &getter.candidate));
    getter.candidate.accessible = false;
    assert!(!reaches_candidate(&ctx, *inner, &getter.candidate));
    let hidden = accessor(class(ctx.db, "Base"), int, None).candidate;
    assert!(!reaches_candidate(&ctx, class(ctx.db, "Child"), &hidden));
}
