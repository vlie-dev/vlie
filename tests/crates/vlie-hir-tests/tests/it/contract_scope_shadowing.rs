// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[test]
fn item_tree_callable_applicability_contract_shadowing() {
    use std::sync::Arc;
    use vlie_declaration_types::ItemLoc;
    use vlie_item_tree::{
        ClassItem, ClassKind, ConstructorItem, FileAstId, FunctionItem, ImportItem, Item, ItemTree,
        MemberItem, Modifiers, Name, ParamItem, PrimitiveType, PropertyItem, TypeAliasItem,
        TypeRef, Visibility,
    };
    use vlie_type_model::Nullability;

    let star_import = || {
        Box::new([ImportItem::Star {
            path: Box::new([Name::new("kotlin"), Name::new("contracts")]),
        }])
    };
    let tree_with = |items: Vec<Item>, imports: Box<[ImportItem]>| ItemTree {
        file: vlie_core::FileId::new(0),
        items: items.into_boxed_slice(),
        imports,
        package: None,
        file_annotations: Box::new([]),
    };
    let param = |name: &str, ty: TypeRef, has_default: bool, modifiers: Modifiers| ParamItem {
        name: Name::new(name),
        type_ref: ty,
        has_default,
        annotations: Box::new([]),
        modifiers,
    };
    let fn_ty = |param_count: usize| TypeRef::Function {
        context: Box::new([]),
        receiver: None,
        params: vec![TypeRef::named([], Name::new("Unit")); param_count].into_boxed_slice(),
        ret: Box::new(TypeRef::named([], Name::new("Unit"))),
        suspend: false,
        nullable: Nullability::NotNull,
    };
    let make_fn = |name: &str,
                   params: Vec<ParamItem>,
                   receiver_type: Option<TypeRef>,
                   modifiers: Modifiers| FunctionItem {
        ast_id: FileAstId(0),
        name: Name::new(name),
        visibility: Visibility::Public,
        modifiers,
        type_params: Box::new([]),
        params: params.into_boxed_slice(),
        return_type: None,
        receiver_type,
        context_params: Box::new([]),
        annotations: Box::new([]),
        has_body: true,
        has_expression_body: false,
        has_default_value: false,
        throws: Box::new([]),
    };
    let make_prop = |type_ref: Option<TypeRef>| PropertyItem {
        ast_id: FileAstId(0),
        name: Name::new("contract"),
        visibility: Visibility::Public,
        modifiers: Modifiers::EMPTY,
        type_ref,
        is_var: false,
        has_getter: false,
        has_setter: false,
        accessors: Box::new([]),
        type_params: Box::new([]),
        setter_visibility: None,
        has_delegate: false,
        has_initializer: true,
        explicit_field: None,
        annotations: Box::new([]),
        receiver_type: None,
        context_params: Box::new([]),
    };
    let make_class =
        |name: &str, kind: ClassKind, modifiers: Modifiers, members: Vec<MemberItem>| {
            Arc::new(ClassItem {
                ast_id: FileAstId(0),
                name: Some(Name::new(name)),
                kind,
                visibility: Visibility::Public,
                modifiers,
                type_params: Box::new([]),
                superclass: None,
                interfaces: Box::new([]),
                permits: Box::new([]),
                delegates: Box::new([]),
                record_components: Box::new([]),
                members: members.into_boxed_slice(),
                annotations: Box::new([]),
            })
        };
    let make_ctor = |params: Vec<ParamItem>| {
        MemberItem::Constructor(ConstructorItem {
            ast_id: FileAstId(0),
            visibility: Visibility::Public,
            modifiers: Modifiers::PRIMARY,
            type_params: Box::new([]),
            params: params.into_boxed_slice(),
            annotations: Box::new([]),
            throws: Box::new([]),
        })
    };

    let one_lambda = param("block", fn_ty(0), false, Modifiers::EMPTY);
    let one_prim = param(
        "n",
        TypeRef::Primitive(PrimitiveType::Int),
        false,
        Modifiers::EMPTY,
    );
    let opt_arg = param(
        "extra",
        TypeRef::named([], Name::new("Int")),
        true,
        Modifiers::EMPTY,
    );
    let vararg_arg = param("blocks", fn_ty(0), false, Modifiers::VARARG);

    // Functions: 1-arg / 1+default / vararg shadow; 0-arg / 2-required / extension / primitive do not.
    assert!(!vlie_hir_queries::allows_unqualified_contract(
        &tree_with(
            vec![Item::Function(make_fn(
                "contract",
                vec![one_lambda.clone()],
                None,
                Modifiers::EMPTY
            ))],
            star_import()
        ),
        None
    ));
    assert!(!vlie_hir_queries::allows_unqualified_contract(
        &tree_with(
            vec![Item::Function(make_fn(
                "contract",
                vec![one_lambda.clone(), opt_arg],
                None,
                Modifiers::EMPTY
            ))],
            star_import()
        ),
        None
    ));
    assert!(!vlie_hir_queries::allows_unqualified_contract(
        &tree_with(
            vec![Item::Function(make_fn(
                "contract",
                vec![vararg_arg],
                None,
                Modifiers::EMPTY
            ))],
            star_import()
        ),
        None
    ));
    assert!(vlie_hir_queries::allows_unqualified_contract(
        &tree_with(
            vec![Item::Function(make_fn(
                "contract",
                vec![],
                None,
                Modifiers::EMPTY
            ))],
            star_import()
        ),
        None
    ));
    assert!(vlie_hir_queries::allows_unqualified_contract(
        &tree_with(
            vec![Item::Function(make_fn(
                "contract",
                vec![one_lambda.clone(), one_lambda.clone()],
                None,
                Modifiers::EMPTY
            ))],
            star_import()
        ),
        None
    ));
    assert!(vlie_hir_queries::allows_unqualified_contract(
        &tree_with(
            vec![Item::Function(make_fn(
                "contract",
                vec![one_lambda.clone()],
                Some(TypeRef::named([], Name::new("Foo"))),
                Modifiers::EMPTY
            ))],
            star_import()
        ),
        None
    ));
    assert!(vlie_hir_queries::allows_unqualified_contract(
        &tree_with(
            vec![Item::Function(make_fn(
                "contract",
                vec![one_prim],
                None,
                Modifiers::EMPTY
            ))],
            star_import()
        ),
        None
    ));

    // Properties: 1-arg Function shadows; String / Contract / 0-arg Function do not.
    assert!(!vlie_hir_queries::allows_unqualified_contract(
        &tree_with(
            vec![Item::Property(make_prop(Some(fn_ty(1))))],
            star_import()
        ),
        None
    ));
    assert!(vlie_hir_queries::allows_unqualified_contract(
        &tree_with(
            vec![Item::Property(make_prop(Some(TypeRef::named(
                [],
                Name::new("String")
            ))))],
            star_import()
        ),
        None
    ));
    assert!(vlie_hir_queries::allows_unqualified_contract(
        &tree_with(
            vec![Item::Property(make_prop(Some(fn_ty(0))))],
            star_import()
        ),
        None
    ));

    // Classes/objects: 1-arg ctor class & object with operator invoke shadow; interface/enum/annotation/0-arg class do not.
    assert!(!vlie_hir_queries::allows_unqualified_contract(
        &tree_with(
            vec![Item::Class(make_class(
                "contract",
                ClassKind::Class,
                Modifiers::EMPTY,
                vec![make_ctor(vec![one_lambda.clone()])]
            ))],
            star_import()
        ),
        None
    ));
    assert!(!vlie_hir_queries::allows_unqualified_contract(
        &tree_with(
            vec![Item::Class(make_class(
                "contract",
                ClassKind::Object,
                Modifiers::EMPTY,
                vec![MemberItem::Method(make_fn(
                    "invoke",
                    vec![one_lambda.clone()],
                    None,
                    Modifiers::OPERATOR
                ))]
            ))],
            star_import()
        ),
        None
    ));
    for kind in [
        ClassKind::Interface,
        ClassKind::Enum,
        ClassKind::AnnotationDecl,
        ClassKind::Object,
    ] {
        assert!(vlie_hir_queries::allows_unqualified_contract(
            &tree_with(
                vec![Item::Class(make_class(
                    "contract",
                    kind,
                    Modifiers::EMPTY,
                    vec![]
                ))],
                star_import()
            ),
            None
        ));
    }
    assert!(vlie_hir_queries::allows_unqualified_contract(
        &tree_with(
            vec![Item::Class(make_class(
                "contract",
                ClassKind::Class,
                Modifiers::EMPTY,
                vec![make_ctor(vec![])]
            ))],
            star_import()
        ),
        None
    ));

    // Outer receiver chain: non-`inner` nested class skips outer class method, keeps enclosing object method.
    let nested_loc = ItemLoc {
        top_level: 0,
        nesting: Box::new([1]),
    };
    let outer_class = make_class(
        "Outer",
        ClassKind::Class,
        Modifiers::EMPTY,
        vec![
            MemberItem::Method(make_fn(
                "contract",
                vec![one_lambda.clone()],
                None,
                Modifiers::EMPTY,
            )),
            MemberItem::Nested(make_class(
                "Nested",
                ClassKind::Class,
                Modifiers::EMPTY,
                vec![],
            )),
        ],
    );
    assert!(vlie_hir_queries::allows_unqualified_contract(
        &tree_with(vec![Item::Class(outer_class)], star_import()),
        Some(&nested_loc)
    ));
    let outer_object = make_class(
        "Outer",
        ClassKind::Object,
        Modifiers::EMPTY,
        vec![
            MemberItem::Method(make_fn(
                "contract",
                vec![one_lambda.clone()],
                None,
                Modifiers::EMPTY,
            )),
            MemberItem::Nested(make_class(
                "Nested",
                ClassKind::Class,
                Modifiers::EMPTY,
                vec![],
            )),
        ],
    );
    assert!(!vlie_hir_queries::allows_unqualified_contract(
        &tree_with(vec![Item::Class(outer_object)], star_import()),
        Some(&nested_loc)
    ));

    // Member property of 1-arg function type shadows inside its class (and in enclosing object),
    // while a non-`inner` nested class skips an outer regular class's property.
    let prop_class = make_class(
        "Custom",
        ClassKind::Class,
        Modifiers::EMPTY,
        vec![
            MemberItem::Property(make_prop(Some(fn_ty(1)))),
            MemberItem::Nested(make_class(
                "Nested",
                ClassKind::Class,
                Modifiers::EMPTY,
                vec![],
            )),
        ],
    );
    assert!(!vlie_hir_queries::allows_unqualified_contract(
        &tree_with(vec![Item::Class(prop_class.clone())], star_import()),
        Some(&ItemLoc::top_level(0))
    ));
    assert!(vlie_hir_queries::allows_unqualified_contract(
        &tree_with(vec![Item::Class(prop_class)], star_import()),
        Some(&nested_loc)
    ));
    let prop_object = make_class(
        "Outer",
        ClassKind::Object,
        Modifiers::EMPTY,
        vec![
            MemberItem::Property(make_prop(Some(fn_ty(1)))),
            MemberItem::Nested(make_class(
                "Nested",
                ClassKind::Class,
                Modifiers::EMPTY,
                vec![],
            )),
        ],
    );
    assert!(!vlie_hir_queries::allows_unqualified_contract(
        &tree_with(vec![Item::Class(prop_object)], star_import()),
        Some(&nested_loc)
    ));

    // Nested 1-arg constructor class shadows `contract`, also from a non-`inner` sibling class.
    let outer_with_nested_ctor = make_class(
        "Outer",
        ClassKind::Class,
        Modifiers::EMPTY,
        vec![
            MemberItem::Nested(make_class(
                "contract",
                ClassKind::Class,
                Modifiers::EMPTY,
                vec![make_ctor(vec![one_lambda])],
            )),
            MemberItem::Nested(make_class(
                "Nested",
                ClassKind::Class,
                Modifiers::EMPTY,
                vec![],
            )),
        ],
    );
    assert!(!vlie_hir_queries::allows_unqualified_contract(
        &tree_with(vec![Item::Class(outer_with_nested_ctor)], star_import()),
        Some(&nested_loc)
    ));

    // TypeAlias & named/aliased import boundary.
    let named_alias = TypeAliasItem {
        modifiers: Modifiers::EMPTY,
        ast_id: FileAstId(0),
        name: Name::new("contract"),
        visibility: Visibility::Public,
        type_params: Box::new([]),
        aliased_type: TypeRef::named([], Name::new("Other")),
        annotations: Box::new([]),
    };
    assert!(!vlie_hir_queries::allows_unqualified_contract(
        &tree_with(vec![Item::TypeAlias(named_alias)], star_import()),
        None
    ));
    let named_import = Box::new([
        ImportItem::Named {
            path: Box::new([Name::new("other"), Name::new("contract")]),
            alias: None,
        },
        ImportItem::Star {
            path: Box::new([Name::new("kotlin"), Name::new("contracts")]),
        },
    ]);
    assert!(!vlie_hir_queries::allows_unqualified_contract(
        &tree_with(vec![], named_import),
        None
    ));
    let aliased_import = Box::new([
        ImportItem::Named {
            path: Box::new([Name::new("other"), Name::new("foo")]),
            alias: Some(Name::new("contract")),
        },
        ImportItem::Star {
            path: Box::new([Name::new("kotlin"), Name::new("contracts")]),
        },
    ]);
    assert!(!vlie_hir_queries::allows_unqualified_contract(
        &tree_with(vec![], aliased_import),
        None
    ));
}
