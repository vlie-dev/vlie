// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{context, kotlin};
use vlie_inference_receiver_lookup::extension_declarations::receiver_class;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::TypeKind;

#[test]
fn receiver_class_resolves_written_extension_only() {
    let (fixture, file) = kotlin("class R<T>\nfun R<Int>.ext() {}\nfun plain() {}");
    let db = fixture.db();
    let ctx = context(db, file, 2, 0);
    let ext = ResolvedName::TopLevelFn {
        file,
        item_index: 1,
    };
    let plain = ResolvedName::TopLevelFn {
        file,
        item_index: 2,
    };
    let ty = receiver_class(&ctx, &ext).expect("extension receiver resolves");
    assert!(matches!(ty.kind(db), TypeKind::Applied { base, .. } if base.fqn(db).display() == "R"));
    assert!(receiver_class(&ctx, &plain).is_none());
    assert!(receiver_class(&ctx, &ResolvedName::Error).is_none());
}

#[test]
fn member_extension_receiver_uses_declaring_class_scope() {
    let (fixture, file) = kotlin(
        "class R\nclass Owner { class R; fun R.ext() {}; fun Missing.bad() {} }\nfun use() {} ",
    );
    let db = fixture.db();
    let ctx = context(db, file, 2, 0);
    let owner = vlie_declaration_index::resolve_type_id(db, "", "Owner").unwrap();
    let top = vlie_declaration_index::resolve_type_id(db, "", "R").unwrap();
    let nested =
        vlie_declaration_index::declared_nested_type_id_in(db, ctx.view, owner, "R").unwrap();
    let member = |name| {
        ctx.type_decl(owner)
            .members(db)
            .iter()
            .find(|m| m.name.as_str() == name)
            .unwrap()
            .member_index
    };
    let ty = receiver_class(
        &ctx,
        &ResolvedName::Member {
            owner,
            member_index: member("ext"),
        },
    )
    .unwrap();
    assert!(
        matches!(ty.kind(db), TypeKind::Applied { base, .. } if *base == nested && *base != top)
    );
    assert!(
        receiver_class(
            &ctx,
            &ResolvedName::Member {
                owner,
                member_index: member("bad")
            }
        )
        .is_none()
    );
}

#[test]
fn top_level_property_type_reads_annotation_and_defers_unwritten_type() {
    use vlie_hir_queries::MemberId;
    use vlie_inference_receiver_lookup::extension_declarations::top_level_property_type;
    use vlie_salsa::{DeclOrigin, FqName, TypeId};
    let (fixture, file) =
        kotlin("class Value\nval written: Value = Value()\nval inferred = Value()\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 3, 0);
    let owner = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments("", &["Facade"]),
    );
    let member = |index| MemberId { owner, index };
    let ty = top_level_property_type(&ctx, member(1)).expect("explicit property type");
    assert!(
        matches!(ty.kind(db), TypeKind::Applied { base, .. } if base.fqn(db).display() == "Value")
    );
    assert!(top_level_property_type(&ctx, member(0)).is_none());
    assert!(top_level_property_type(&ctx, member(3)).is_none());
    assert!(top_level_property_type(&ctx, member(100)).is_none());
    // The initializer body has no scripted type, so its deferred type is absent.
    assert!(top_level_property_type(&ctx, member(2)).is_none());
}

#[test]
fn top_level_property_reads_scripted_initializer_type() {
    use vlie_declaration_types::ItemLoc;
    use vlie_hir_queries::{FunctionLoc, MemberId};
    use vlie_inference_receiver_lookup::extension_declarations::top_level_property_type;
    use vlie_salsa::{DeclOrigin, FqName, TypeId};
    use vlie_test_mocks::body_inference::{MockBodyType, with_body_types};
    use vlie_type_model::{PrimitiveType, Type};
    let (fixture, file) = kotlin("val p = 1\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let owner = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments("", &["Facade"]),
    );
    let member = MemberId { owner, index: 0 };
    let body = FunctionLoc::of_member(db, file, ItemLoc::top_level(0), 0);
    assert_eq!(top_level_property_type(&ctx, member), None);
    with_body_types(
        db,
        &[(body, MockBodyType::Primitive(PrimitiveType::Long))],
        || {
            assert_eq!(
                top_level_property_type(&ctx, member),
                Some(Type::new_primitive(db, PrimitiveType::Long))
            );
        },
    );
    assert_eq!(top_level_property_type(&ctx, member), None);
}
