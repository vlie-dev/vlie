// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for resolve_type_ref_with_type_params, scoped variants, and definitely-non-null params.

use super::*;

#[test]
fn resolve_type_ref_with_optional_type_params_scoped_enforces_precedence_and_local_lookup() {
    let (mut db, sf) = TestDb::single_java(
        "package p;\n\
         class Val {}\n\
         class Box<X> {}\n\
         class Owner<T> {\n\
             void m() {\n\
                 class LocalClass {\n\
                     class LocalNested {}\n\
                 }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let fim = file_import_map(db, sf);

    let val_tid = resolve_type_id_in_view(db, view, "p", "Val").unwrap();
    let box_tid = resolve_type_id_in_view(db, view, "p", "Box").unwrap();
    let owner_tid = resolve_type_id_in_view(db, view, "p", "Owner").unwrap();

    let (func, bwsm) = file_functions(db, sf)
        .iter()
        .copied()
        .find_map(|f| {
            let bwsm = function_body(db, f);
            (!bwsm.body.local_classes.is_empty()).then_some((f, bwsm))
        })
        .expect("Owner.m");
    let local_idx = bwsm
        .body
        .local_classes
        .iter()
        .position(|c| c.name.as_str() == "LocalClass")
        .unwrap() as u32;
    let nested_idx = bwsm
        .body
        .local_classes
        .iter()
        .position(|c| c.name.as_str() == "LocalNested")
        .unwrap() as u32;
    let local_tid = local_class_type_id(db, &bwsm.body, func, local_idx).unwrap();
    let local_nested_tid = local_class_type_id(db, &bwsm.body, func, nested_idx).unwrap();

    let own_owner = TypeId::new(
        db,
        DeclOrigin::MethodTypeParams {
            file: sf.file_id(db),
            top_level: 2,
            nesting: Box::new([]),
            member_index: 0,
        },
        FqName::from_segments("p", &["Owner", "m"]),
    );
    let body_tp_owner = TypeId::new(
        db,
        DeclOrigin::MethodTypeParams {
            file: sf.file_id(db),
            top_level: 2,
            nesting: Box::new([]),
            member_index: 1,
        },
        FqName::from_segments("p", &["Owner", "inner"]),
    );

    let local_lookup = |name: &str| match name {
        "LocalClass" => Some(BodyTypeName::Class(local_tid)),
        "T" | "BodyVar" => Some(BodyTypeName::TypeVariable {
            owner: body_tp_owner,
            index: 0,
        }),
        _ => None,
    };

    // Precedence 1: `own` beats both `local_lookup` and `enclosing` for `T`.
    let t_ref = TypeRef::named([], Name::new("T"));
    let from_own = resolve_type_ref_with_type_params_scoped(
        db,
        &fim,
        &t_ref,
        &[("T", 0)],
        own_owner,
        Some((&[("T", 0), ("EncOnly", 1)], owner_tid)),
        Some(&local_lookup),
    );
    assert_eq!(
        from_own.kind(db),
        &TypeKind::TypeParam {
            owner: own_owner,
            index: 0,
        }
    );

    // Precedence 2: when `own` is None (or doesn't name `T`), `local_lookup` beats `enclosing`.
    let from_local_tp = resolve_type_ref_with_optional_type_params_scoped(
        db,
        &fim,
        &t_ref,
        None,
        Some((&[("T", 0), ("EncOnly", 1)], owner_tid)),
        Some(&local_lookup),
    );
    assert_eq!(
        from_local_tp.kind(db),
        &TypeKind::TypeParam {
            owner: body_tp_owner,
            index: 0,
        }
    );

    // Precedence 3: `enclosing` wins when neither `own` nor `local_lookup` matches.
    let from_enclosing = resolve_type_ref_with_optional_type_params_scoped(
        db,
        &fim,
        &TypeRef::named([], Name::new("EncOnly")),
        None,
        Some((&[("T", 0), ("EncOnly", 1)], owner_tid)),
        Some(&local_lookup),
    );
    assert_eq!(
        from_enclosing.kind(db),
        &TypeKind::TypeParam {
            owner: owner_tid,
            index: 1,
        }
    );

    // `BodyTypeName::Class` from `local_lookup` resolves bare and qualified `LocalClass.LocalNested`.
    let bare_local = resolve_type_ref_with_optional_type_params_scoped(
        db,
        &fim,
        &TypeRef::named([], Name::new("LocalClass")),
        None,
        Some((&[], owner_tid)),
        Some(&local_lookup),
    );
    assert!(matches!(
        bare_local.kind(db),
        TypeKind::Applied { base, .. } if *base == local_tid
    ));

    let qual_local = resolve_type_ref_with_optional_type_params_scoped(
        db,
        &fim,
        &TypeRef::named([Name::new("LocalClass")], Name::new("LocalNested")),
        None,
        Some((&[], owner_tid)),
        Some(&local_lookup),
    );
    assert!(matches!(
        qual_local.kind(db),
        TypeKind::Applied { base, .. } if *base == local_nested_tid
    ));

    // Qualified lookup on a BodyTypeName::TypeVariable or missing member returns Error.
    assert_eq!(
        resolve_type_ref_with_optional_type_params_scoped(
            db,
            &fim,
            &TypeRef::named([Name::new("BodyVar")], Name::new("Sub")),
            None,
            Some((&[], owner_tid)),
            Some(&local_lookup),
        ),
        Type::new_error(db)
    );
    assert_eq!(
        resolve_type_ref_with_optional_type_params_scoped(
            db,
            &fim,
            &TypeRef::named([Name::new("LocalClass")], Name::new("Missing")),
            None,
            Some((&[], owner_tid)),
            Some(&local_lookup),
        ),
        Type::new_error(db)
    );

    // `TypeRef::TypeVariable` follows the same `own > local_lookup > enclosing` precedence.
    let tv_t = TypeRef::TypeVariable {
        name: Name::new("T"),
        nullable: Nullability::NotNull,
    };
    assert_eq!(
        resolve_type_ref_with_optional_type_params_scoped(
            db,
            &fim,
            &tv_t,
            Some((&[("T", 0)], own_owner)),
            Some((&[("T", 0)], owner_tid)),
            Some(&local_lookup),
        ),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: own_owner,
                index: 0,
            },
            Nullability::NotNull,
        )
    );
    assert_eq!(
        resolve_type_ref_with_optional_type_params_scoped(
            db,
            &fim,
            &tv_t,
            None,
            Some((&[("T", 0)], owner_tid)),
            Some(&local_lookup),
        ),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: body_tp_owner,
                index: 0,
            },
            Nullability::NotNull,
        )
    );
    assert_eq!(
        resolve_type_ref_with_optional_type_params_scoped(
            db,
            &fim,
            &TypeRef::TypeVariable {
                name: Name::new("EncOnly"),
                nullable: Nullability::Nullable,
            },
            None,
            Some((&[("EncOnly", 1)], owner_tid)),
            Some(&local_lookup),
        ),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: owner_tid,
                index: 1,
            },
            Nullability::Nullable,
        )
    );

    // Intersection referencing own type param: `Val & Box<T>`.
    let inter_ref = TypeRef::Intersection(Box::new([
        TypeRef::named([], Name::new("Val")),
        named_ref(
            &[],
            "Box",
            vec![TypeRef::named([], Name::new("T"))],
            Nullability::Unknown,
        ),
    ]));
    let inter_ty = resolve_type_ref_with_type_params(
        db,
        &fim,
        &inter_ref,
        &[("T", 0)],
        own_owner,
        Some((&[], owner_tid)),
    );
    let val_unk = applied(db, val_tid, Vec::new(), None, Nullability::Unknown);
    let own_t_unk = Type::new(
        db,
        TypeKind::TypeParam {
            owner: own_owner,
            index: 0,
        },
        Nullability::Unknown,
    );
    assert_eq!(
        inter_ty,
        Type::new(
            db,
            TypeKind::Intersection(Box::new([
                val_unk,
                applied(
                    db,
                    box_tid,
                    vec![TypeArg::Invariant(own_t_unk)],
                    None,
                    Nullability::Unknown,
                ),
            ])),
            Nullability::Unknown,
        )
    );

    // Function with context, receiver, params, ret referencing own & enclosing type params.
    let fn_ref = TypeRef::Function {
        context: Box::new([TypeRef::named([], Name::new("EncOnly"))]),
        receiver: Some(Box::new(TypeRef::named([], Name::new("Val")))),
        params: Box::new([TypeRef::named([], Name::new("T"))]),
        ret: Box::new(TypeRef::named([], Name::new("BodyVar"))),
        suspend: true,
        nullable: Nullability::NotNull,
    };
    let fn_ty = resolve_type_ref_with_type_params_scoped(
        db,
        &fim,
        &fn_ref,
        &[("T", 0)],
        own_owner,
        Some((&[("EncOnly", 1)], owner_tid)),
        Some(&local_lookup),
    );
    assert_eq!(
        fn_ty,
        Type::new(
            db,
            TypeKind::Function {
                receiver: Some(val_unk),
                params: Box::new([
                    Type::new(
                        db,
                        TypeKind::TypeParam {
                            owner: owner_tid,
                            index: 1,
                        },
                        Nullability::Unknown,
                    ),
                    own_t_unk,
                ]),
                ret: Type::new(
                    db,
                    TypeKind::TypeParam {
                        owner: body_tp_owner,
                        index: 0,
                    },
                    Nullability::Unknown,
                ),
                suspend: true,
            },
            Nullability::NotNull,
        )
    );
}

#[test]
fn resolve_type_ref_with_type_params_handles_definitely_non_null_on_type_param() {
    let (mut db, sf) = TestDb::single_kotlin("package k\nclass Box<T>\n");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let fim = file_import_map(db, sf);
    let box_tid = resolve_type_id_in_view(db, view, "k", "Box").unwrap();

    // `T & Any` on a type variable produces `Intersection([TypeParam(T), kotlin.Any])` (NotNull).
    let dnn_t = TypeRef::DefinitelyNonNull(Box::new(named_ref(
        &[],
        "T",
        Vec::new(),
        Nullability::NotNull,
    )));
    let resolved = resolve_type_ref_with_type_params(db, &fim, &dnn_t, &[("T", 0)], box_tid, None);
    let TypeKind::Intersection(parts) = resolved.kind(db) else {
        panic!("expected Intersection for T & Any, got {resolved:?}");
    };
    assert_eq!(parts.len(), 2);
    assert_eq!(
        parts[0].kind(db),
        &TypeKind::TypeParam {
            owner: box_tid,
            index: 0,
        }
    );
    assert!(matches!(
        parts[1].kind(db),
        TypeKind::Applied { base, .. }
            if base.fqn(db).package == "kotlin" && base.fqn(db).class_path.as_ref() == ["Any"]
    ));
    assert_eq!(resolved.nullability(db), Nullability::NotNull);
}

#[test]
fn resolve_type_ref_with_type_params_scoped_handles_member_alias_shadowing_and_wildcards() {
    let (mut db, sf) = TestDb::single_kotlin(
        "package k\n\
         class Target\n\
         class Other\n\
         class Box<T>\n\
         typealias TopAlias = Target\n\
         typealias TopCycle = TopCycle\n\
         class Holder<E> {\n\
             typealias MemberAlias = Other\n\
             typealias MemberCycle = MemberCycle\n\
             class Nested\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let fim = file_import_map(db, sf);

    let target = resolve_type_id_in_view(db, view, "k", "Target").unwrap();
    let other = resolve_type_id_in_view(db, view, "k", "Other").unwrap();
    let box_tid = resolve_type_id_in_view(db, view, "k", "Box").unwrap();
    let holder = resolve_type_id_in_view(db, view, "k", "Holder").unwrap();

    let method_owner = TypeId::new(
        db,
        DeclOrigin::MethodTypeParams {
            file: sf.file_id(db),
            top_level: 5,
            nesting: Box::new([]),
            member_index: 0,
        },
        FqName::from_segments("k", &["Holder", "m"]),
    );

    // Member scope (`enclosing = Some(Holder)`) expands Holder's `MemberAlias` -> `Other`.
    assert_eq!(
        resolve_type_ref_with_type_params(
            db,
            &fim,
            &named_ref(&[], "MemberAlias", Vec::new(), Nullability::NotNull),
            &[],
            method_owner,
            Some((&[("E", 0)], holder)),
        ),
        bare(db, other)
    );
    // Class header scope (`own = Holder, enclosing = None`) does NOT expand Holder's own `MemberAlias`.
    assert_eq!(
        resolve_type_ref_with_type_params(
            db,
            &fim,
            &named_ref(&[], "MemberAlias", Vec::new(), Nullability::NotNull),
            &[("E", 0)],
            holder,
            None,
        ),
        Type::new_error(db)
    );
    // Top-level alias & cyclic aliases in signature scope.
    assert_eq!(
        resolve_type_ref_with_type_params(
            db,
            &fim,
            &named_ref(&[], "TopAlias", Vec::new(), Nullability::NotNull),
            &[],
            method_owner,
            Some((&[("E", 0)], holder)),
        ),
        bare(db, target)
    );
    assert_eq!(
        resolve_type_ref_with_type_params(
            db,
            &fim,
            &named_ref(&[], "TopCycle", Vec::new(), Nullability::NotNull),
            &[],
            method_owner,
            Some((&[("E", 0)], holder)),
        ),
        Type::new_error(db)
    );
    assert_eq!(
        resolve_type_ref_with_type_params(
            db,
            &fim,
            &named_ref(&[], "MemberCycle", Vec::new(), Nullability::NotNull),
            &[],
            method_owner,
            Some((&[("E", 0)], holder)),
        ),
        Type::new_error(db)
    );

    // Local lookup `BodyTypeName::Class` shadows enclosing `Holder.Nested`.
    let shadow_lookup = |name: &str| (name == "Nested").then_some(BodyTypeName::Class(target));
    assert_eq!(
        resolve_type_ref_with_type_params_scoped(
            db,
            &fim,
            &named_ref(&[], "Nested", Vec::new(), Nullability::NotNull),
            &[],
            method_owner,
            Some((&[("E", 0)], holder)),
            Some(&shadow_lookup),
        ),
        bare(db, target)
    );

    // Wildcard arguments in signature scope: `Box<*>`, `Box<out E>`, `Box<in Target>`.
    let e_ty = Type::new(
        db,
        TypeKind::TypeParam {
            owner: holder,
            index: 0,
        },
        Nullability::NotNull,
    );
    for (arg_ref, expected_arg) in [
        (TypeRef::Wildcard { bound: None }, TypeArg::Star),
        (
            TypeRef::Wildcard {
                bound: Some((
                    WildcardBound::Extends,
                    Box::new(named_ref(&[], "E", Vec::new(), Nullability::NotNull)),
                )),
            },
            TypeArg::Covariant(e_ty),
        ),
        (
            TypeRef::Wildcard {
                bound: Some((
                    WildcardBound::Super,
                    Box::new(named_ref(&[], "Target", Vec::new(), Nullability::NotNull)),
                )),
            },
            TypeArg::Contravariant(bare(db, target)),
        ),
    ] {
        let box_ref = named_ref(&[], "Box", vec![arg_ref], Nullability::NotNull);
        assert_eq!(
            resolve_type_ref_with_type_params(
                db,
                &fim,
                &box_ref,
                &[],
                method_owner,
                Some((&[("E", 0)], holder)),
            ),
            applied(db, box_tid, vec![expected_arg], None, Nullability::NotNull)
        );
    }

    // Array, Annotated, Primitive, Wildcard, and Error in signature scope.
    assert_eq!(
        resolve_type_ref_with_type_params(
            db,
            &fim,
            &TypeRef::Array {
                element: Box::new(named_ref(&[], "E", Vec::new(), Nullability::NotNull)),
                nullable: Nullability::Nullable,
            },
            &[],
            method_owner,
            Some((&[("E", 0)], holder)),
        ),
        Type::new(db, TypeKind::Array(e_ty), Nullability::Nullable)
    );
    assert_eq!(
        resolve_type_ref_with_type_params(
            db,
            &fim,
            &TypeRef::Wildcard {
                bound: Some((
                    WildcardBound::Extends,
                    Box::new(named_ref(&[], "E", Vec::new(), Nullability::NotNull)),
                )),
            },
            &[],
            method_owner,
            Some((&[("E", 0)], holder)),
        ),
        e_ty
    );
    assert_eq!(
        resolve_type_ref_with_type_params(
            db,
            &fim,
            &TypeRef::Primitive(ItemPrimitiveType::Char),
            &[],
            method_owner,
            Some((&[("E", 0)], holder)),
        ),
        Type::new_primitive(db, PrimitiveType::Char)
    );
    assert_eq!(
        resolve_type_ref_with_type_params(
            db,
            &fim,
            &TypeRef::Error,
            &[],
            method_owner,
            Some((&[("E", 0)], holder)),
        ),
        Type::new_error(db)
    );
}
