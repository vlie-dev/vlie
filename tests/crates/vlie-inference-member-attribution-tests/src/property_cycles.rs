// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixtures::{class, context};
use vlie_inference_member_attribution::property_cycles::{
    depends_on_itself, is_recursive_property,
};
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::TestDb;

#[test]
fn written_properties_and_nonproperties_cannot_have_recursive_inferred_type() {
    let (mut fixture, file) = TestDb::single_kotlin("class Owner { val x: Int = 1; fun f() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 1);
    let owner = class(ctx.db, "Owner");
    for index in [0, 1, 100] {
        assert!(!depends_on_itself(&ctx, owner, index));
        assert!(!is_recursive_property(
            &ctx,
            &ResolvedName::Member {
                owner,
                member_index: index
            }
        ));
    }
    assert!(!is_recursive_property(&ctx, &ResolvedName::Error));
}

#[test]
fn explicit_backing_field_type_is_visible_only_inside_declaring_class() {
    use vlie_inference_member_attribution::property_cycles::read_type_ref;
    use vlie_item_tree::{Item, MemberItem};
    let (mut fixture, file) = TestDb::single_kotlin(
        "open class PublicType\nclass StoredType : PublicType()\nclass Holder {\n val value: PublicType\n  field: StoredType = StoredType()\n fun inside() {}\n}\nfun outside() {}",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let inside = context(db, file, 2, 1);
    let outside = context(db, file, 3, 0);
    let owner = class(db, "Holder");
    let tree = inside.declarations(file);
    let Item::Class(holder) = &tree.items[2] else {
        panic!("Holder declaration");
    };
    let MemberItem::Property(property) = &holder.members[0] else {
        panic!("property declaration");
    };
    let explicit = property
        .explicit_field
        .as_ref()
        .and_then(|field| field.type_ref.as_ref())
        .expect("field type");
    let public = property.type_ref.as_ref().expect("property type");
    assert_ne!(explicit, public);
    assert_eq!(
        read_type_ref(&inside, Some(owner), inside.func.file(db), property),
        Some(explicit)
    );
    assert_eq!(
        read_type_ref(&outside, Some(owner), inside.func.file(db), property),
        Some(public)
    );
}

#[test]
fn local_property_source_probe_does_not_record_an_implicit_return_dependency() {
    use vlie_hir_queries::InnerMember;
    use vlie_inference_member_attribution::property_cycles::{
        body_class_property_source, body_class_property_type,
    };
    use vlie_item_tree::MemberItem;
    use vlie_type_model::TypeKind;
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Value\nfun f() { class Local { val written: Value = Value(); val inferred = 2; val accessor get() = 3 } }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    let local = vlie_hir_queries::local_class_type_id(ctx.db, &ctx.bwsm.body, ctx.func, 0)
        .expect("local class");
    let members = vlie_hir_queries::local_or_anon_members(ctx.db, local).expect("local members");
    let MemberItem::Property(written) = &members[0] else {
        panic!("written property");
    };
    let MemberItem::Property(inferred) = &members[1] else {
        panic!("inferred property");
    };
    let MemberItem::Property(accessor) = &members[2] else {
        panic!("accessor property");
    };
    assert!(
        matches!(body_class_property_type(&ctx,local,written).expect("written type").kind(ctx.db),TypeKind::Applied {base,..} if *base==class(ctx.db,"Value"))
    );
    assert!(body_class_property_source(&ctx, local, inferred).is_some());
    assert!(body_class_property_source(&ctx, local, accessor).is_some());
    assert!(ctx.implicit_returns_read_snapshot().is_empty());
    let _ty = body_class_property_type(&ctx, local, inferred);
    let _ty = body_class_property_type(&ctx, local, accessor);
    let dependencies = ctx.implicit_returns_read_snapshot();
    assert_eq!(dependencies.len(), 2);
    assert!(dependencies.iter().any(|loc| {
        loc.inner_step(ctx.db)
            .is_some_and(|step| matches!(step.member, InnerMember::Property(1)))
    }));
    assert!(
        dependencies
            .iter()
            .any(|loc| loc.inner_step(ctx.db).is_some_and(|step| matches!(
                step.member,
                InnerMember::Accessor {
                    property: 2,
                    setter: false
                }
            )))
    );
}

#[test]
fn recursion_check_reads_scripted_member_and_accessor_body_types() {
    use vlie_declaration_types::ItemLoc;
    use vlie_hir_queries::FunctionLoc;
    use vlie_test_mocks::body_inference::{MockBodyType, with_body_types};
    use vlie_type_model::PrimitiveType;
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Owner { val inferred = 1; val accessor get() = 2; val written: Int = 3; fun f() {} }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let ctx = context(db, file, 0, 3);
    let owner = class(db, "Owner");
    let inferred = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(0), 0);
    let getter = FunctionLoc::accessor(db, file.file_id(db), ItemLoc::top_level(0), 1, false);
    assert!(depends_on_itself(&ctx, owner, 0));
    assert!(depends_on_itself(&ctx, owner, 1));
    with_body_types(
        db,
        &[
            (inferred, MockBodyType::Primitive(PrimitiveType::Int)),
            (getter, MockBodyType::Primitive(PrimitiveType::Int)),
        ],
        || {
            assert!(!depends_on_itself(&ctx, owner, 0));
            assert!(!depends_on_itself(&ctx, owner, 1));
            assert!(!depends_on_itself(&ctx, owner, 2));
            assert!(!depends_on_itself(&ctx, owner, 3));
        },
    );
    assert!(ctx.implicit_returns_read_snapshot().contains(&inferred));
    assert!(ctx.implicit_returns_read_snapshot().contains(&getter));
    assert_eq!(ctx.implicit_returns_read_snapshot().len(), 2);
}

#[test]
fn errored_property_type_only_counts_as_recursive_when_not_acyclic() {
    use vlie_declaration_types::ItemLoc;
    use vlie_hir_queries::{FunctionLoc, InnerClass, InnerMember, InnerStep};
    use vlie_test_mocks::body_inference::{MockBodyType, with_body_types};
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Owner { val inferred = 1; fun f() {} }\nfun enclosing() { class Local { val inferred = 2 } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let member = context(db, file, 0, 1);
    let enclosing = context(db, file, 1, 0);
    let owner = class(db, "Owner");
    let local =
        vlie_hir_queries::local_class_type_id(db, &enclosing.bwsm.body, enclosing.func, 0).unwrap();
    let member_property = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(0), 0);
    let local_property = enclosing.func.child(
        db,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Property(0),
        },
    );
    for acyclic in [false, true] {
        let error = MockBodyType::Error { acyclic };
        with_body_types(
            db,
            &[(member_property, error), (local_property, error)],
            || {
                assert_eq!(depends_on_itself(&member, owner, 0), !acyclic);
                assert_eq!(depends_on_itself(&enclosing, local, 0), !acyclic);
            },
        );
    }
}
