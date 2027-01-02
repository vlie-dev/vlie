// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use vlie_hir_queries::{InnerClass, InnerMember, InnerStep};
use vlie_item_tree::{Item, MemberItem, Name, TypeRef};
use vlie_test_mocks::body_inference::{MockBodyType, with_body_types};

fn context_for<'db>(
    fixture: &'db TestDb,
    file: SourceFile,
    func: FunctionLoc<'db>,
) -> InferenceContext<'db> {
    let db = fixture.db();
    InferenceContext::new(
        db,
        func,
        vlie_hir_queries::function_body(db, func),
        vlie_name_resolution::file_import_map(db, file),
    )
}

#[test]
fn branch_property_inferred_initializer_and_getter_use_scripted_body_types_independently() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "val first = 1\nval second get() = 2L\nval explicit: Int get() = 3\nfun f() {} ",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 3);
    let db = ctx.db;
    let Item::Property(first) = &ctx.declarations(file).items[0] else {
        panic!("first property")
    };
    let Item::Property(second) = &ctx.declarations(file).items[1] else {
        panic!("second property")
    };
    let Item::Property(explicit) = &ctx.declarations(file).items[2] else {
        panic!("explicit property")
    };
    let first_loc = ItemLoc::top_level(0);
    let second_loc = ItemLoc::top_level(1);
    let explicit_loc = ItemLoc::top_level(2);
    let first_body = FunctionLoc::of_member(db, file.file_id(db), first_loc.clone(), 0);
    let second_body = FunctionLoc::accessor(db, file.file_id(db), second_loc.clone(), 0, false);
    let explicit_body = FunctionLoc::accessor(db, file.file_id(db), explicit_loc.clone(), 0, false);
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let long = Type::new_primitive(db, PrimitiveType::Long);
    with_body_types(
        db,
        &[
            (first_body, MockBodyType::Primitive(PrimitiveType::Int)),
            (second_body, MockBodyType::Primitive(PrimitiveType::Long)),
            (explicit_body, MockBodyType::Unit),
        ],
        || {
            assert_eq!(
                property::inferred_property_type(&ctx, file, &first_loc, 0, first),
                Some(int)
            );
            assert_eq!(
                property::inferred_property_type(&ctx, file, &second_loc, 0, second),
                Some(long)
            );
            assert_eq!(
                property::inferred_property_type(&ctx, file, &explicit_loc, 0, explicit),
                None
            );
            with_body_types(db, &[(first_body, MockBodyType::Never)], || {
                assert!(
                    property::inferred_property_type(&ctx, file, &first_loc, 0, first)
                        .is_some_and(|ty| ty.is_nothing(db))
                );
                assert_eq!(
                    property::inferred_property_type(&ctx, file, &second_loc, 0, second),
                    None
                );
            });
            assert_eq!(
                property::inferred_property_type(&ctx, file, &first_loc, 0, first),
                Some(int)
            );
        },
    );
    assert_eq!(
        property::inferred_property_type(&ctx, file, &first_loc, 0, first),
        None
    );
    let (result, _) = ctx.fixup_with_lowering_facts(
        vec![],
        |_, _| vec![],
        |_| vlie_inference_context::state::BodyLoweringFacts::empty(),
    );
    assert!(result.implicit_returns_read().contains(&first_body));
    assert!(result.implicit_returns_read().contains(&second_body));
    assert!(!result.implicit_returns_read().contains(&explicit_body));
}

#[test]
fn branch_property_getter_and_setter_read_their_property_typing_body() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "var first = 1\n    get() = field\n    set(value) { field = value }\nvar second\n    get() = 2L\n    set(value) {}\n",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let first_loc = ItemLoc::top_level(0);
    let second_loc = ItemLoc::top_level(1);
    let first_body = FunctionLoc::of_member(db, file.file_id(db), first_loc.clone(), 0);
    let second_body = FunctionLoc::accessor(db, file.file_id(db), second_loc.clone(), 0, false);
    let getter = FunctionLoc::accessor(db, file.file_id(db), first_loc, 0, false);
    let setter = FunctionLoc::accessor(db, file.file_id(db), second_loc, 0, true);
    let first = context_for(&fixture, file, getter);
    let second = context_for(&fixture, file, setter);
    let Item::Property(first_property) = &first.declarations(file).items[0] else {
        panic!("property")
    };
    let Item::Property(second_property) = &second.declarations(file).items[1] else {
        panic!("property")
    };
    with_body_types(
        db,
        &[
            (first_body, MockBodyType::Primitive(PrimitiveType::Int)),
            (second_body, MockBodyType::Primitive(PrimitiveType::Long)),
        ],
        || {
            assert_eq!(
                property::own_value_type(&first, first_property, false),
                Type::new_primitive(db, PrimitiveType::Int)
            );
            assert_eq!(
                property::own_value_type(&first, first_property, true),
                Type::new_primitive(db, PrimitiveType::Int)
            );
            assert_eq!(
                property::own_value_type(&second, second_property, true),
                Type::new_primitive(db, PrimitiveType::Long)
            );
            assert!(property::own_value_type(&second, second_property, false).has_error(db));
        },
    );
    assert!(property::own_value_type(&first, first_property, false).has_error(db));
    let (first_result, _) = first.fixup_with_lowering_facts(
        vec![],
        |_, _| vec![],
        |_| vlie_inference_context::state::BodyLoweringFacts::empty(),
    );
    let (second_result, _) = second.fixup_with_lowering_facts(
        vec![],
        |_, _| vec![],
        |_| vlie_inference_context::state::BodyLoweringFacts::empty(),
    );
    assert!(first_result.implicit_returns_read().contains(&first_body));
    assert!(second_result.implicit_returns_read().contains(&second_body));
}

#[test]
fn branch_property_inner_accessors_use_the_sibling_initializer_or_getter_address() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "fun host() { class Local { var first = 1; var second get() = 2L; set(value) {} } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let parent = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(0), 0);
    let first_get = parent.child(
        db,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Accessor {
                property: 0,
                setter: false,
            },
        },
    );
    let first_initializer = parent.child(
        db,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Property(0),
        },
    );
    let second_set = parent.child(
        db,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Accessor {
                property: 1,
                setter: true,
            },
        },
    );
    let second_get = parent.child(
        db,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Accessor {
                property: 1,
                setter: false,
            },
        },
    );
    let first = context_for(&fixture, file, first_get);
    let second = context_for(&fixture, file, second_set);
    let first_item =
        vlie_hir_queries::inner_property_item(db, first_get).expect("first local property");
    let second_item =
        vlie_hir_queries::inner_property_item(db, second_set).expect("second local property");
    with_body_types(
        db,
        &[
            (
                first_initializer,
                MockBodyType::Primitive(PrimitiveType::Int),
            ),
            (second_get, MockBodyType::Primitive(PrimitiveType::Long)),
        ],
        || {
            assert_eq!(
                property::own_value_type(&first, &first_item, false),
                Type::new_primitive(db, PrimitiveType::Int)
            );
            assert_eq!(
                property::own_value_type(&second, &second_item, true),
                Type::new_primitive(db, PrimitiveType::Long)
            );
            assert!(property::own_value_type(&second, &second_item, false).has_error(db));
        },
    );
    let (first_result, _) = first.fixup_with_lowering_facts(
        vec![],
        |_, _| vec![],
        |_| vlie_inference_context::state::BodyLoweringFacts::empty(),
    );
    let (second_result, _) = second.fixup_with_lowering_facts(
        vec![],
        |_, _| vec![],
        |_| vlie_inference_context::state::BodyLoweringFacts::empty(),
    );
    assert!(
        first_result
            .implicit_returns_read()
            .contains(&first_initializer)
    );
    assert!(second_result.implicit_returns_read().contains(&second_get));
}

#[test]
fn branch_property_signature_preserves_extension_property_and_enclosing_type_parameters() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Pair<A,B>\nclass Owner<T> { val <U> U.pair: Pair<T,U> get() = error(\"none\") }\nval <V> V.identity: V get() = this\nfun f() {} ",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let func = FunctionLoc::accessor(db, file.file_id(db), ItemLoc::top_level(1), 0, false);
    let ctx = context_for(&fixture, file, func);
    let Item::Class(class) = &ctx.declarations(file).items[1] else {
        panic!("owner")
    };
    let MemberItem::Property(item) = &class.members[0] else {
        panic!("extension property")
    };
    let ty = property::signature_type(&ctx, item, item.type_ref.as_ref().expect("declared type"));
    let TypeKind::Applied { args, .. } = ty.kind(db) else {
        panic!("Pair<U,T>")
    };
    let [TypeArg::Invariant(a), TypeArg::Invariant(b)] = args.as_ref() else {
        panic!("pair arguments")
    };
    let owner = vlie_declaration_index::resolve_type_id(db, "", "Owner").expect("class owner");
    let property_owner = scope::own_type_param_owner(&ctx).expect("property owner");
    assert!(matches!(a.kind(db),TypeKind::TypeParam{owner:actual,index:0} if *actual==owner));
    assert!(
        matches!(b.kind(db),TypeKind::TypeParam{owner:actual,index:0} if *actual==property_owner)
    );
    let top_func = FunctionLoc::accessor(db, file.file_id(db), ItemLoc::top_level(2), 0, false);
    let top = context_for(&fixture, file, top_func);
    let Item::Property(item) = &top.declarations(file).items[2] else {
        panic!("property")
    };
    let v = property::signature_type(&top, item, &TypeRef::named([], Name::new("V")));
    let own = scope::own_type_param_owner(&top).expect("top-level owner");
    assert!(matches!(v.kind(db),TypeKind::TypeParam{owner,index:0} if *owner==own));
}
