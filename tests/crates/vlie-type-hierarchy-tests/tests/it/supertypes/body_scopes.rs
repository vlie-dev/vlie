// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for resolve_body_class_member_type, body_declaration_position, body_class_named, and body_scope_name.

use super::*;

#[test]
fn resolve_body_class_member_type_resolves_declared_inherited_and_type_params() {
    let (mut db, sf) = TestDb::single_java(
        "class Box<X> {}\n\
         class Super {\n\
             static class Inherited {}\n\
         }\n\
         class Host<E> {\n\
             void m() {\n\
                 class Local<T> extends Super {\n\
                     class OwnMember {}\n\
                 }\n\
                 new Super() {\n\
                     class AnonMember {}\n\
                 };\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let fim = file_import_map(db, sf);

    let box_tid = resolve_type_id(db, "", "Box").unwrap();
    let super_tid = resolve_type_id(db, "", "Super").unwrap();
    let inherited_tid = declared_nested_type_id(db, super_tid, "Inherited").unwrap();
    let host_tid = resolve_type_id(db, "", "Host").unwrap();

    let (func, bwsm) = top_level_func(db, sf, |b| !b.local_classes.is_empty());
    let local_tid = find_local(db, func, &bwsm.body, "Local");
    let own_member_tid = find_local(db, func, &bwsm.body, "OwnMember");
    let anon_member_tid = find_local(db, func, &bwsm.body, "AnonMember");
    let anon_tid = anonymous_class_type_id(db, func, 0);

    // Local class declared member type.
    let own_ty = resolve_body_class_member_type(
        db,
        view,
        &fim,
        local_tid,
        &TypeRef::named([], Name::new("OwnMember")),
    );
    assert!(matches!(
        own_ty.kind(db),
        TypeKind::Applied { base, .. } if *base == own_member_tid
    ));

    // Local class inherited member type.
    let inh_ty = resolve_body_class_member_type(
        db,
        view,
        &fim,
        local_tid,
        &TypeRef::named([], Name::new("Inherited")),
    );
    assert!(matches!(
        inh_ty.kind(db),
        TypeKind::Applied { base, .. } if *base == inherited_tid
    ));

    // Own type parameter T and enclosing class type parameter E.
    let t_ty = resolve_body_class_member_type(
        db,
        view,
        &fim,
        local_tid,
        &TypeRef::named([], Name::new("T")),
    );
    assert_eq!(
        t_ty.kind(db),
        &TypeKind::TypeParam {
            owner: local_tid,
            index: 0,
        }
    );
    let e_ty = resolve_body_class_member_type(
        db,
        view,
        &fim,
        local_tid,
        &TypeRef::named([], Name::new("E")),
    );
    assert_eq!(
        e_ty.kind(db),
        &TypeKind::TypeParam {
            owner: host_tid,
            index: 0,
        }
    );

    // Parameterized `Box<OwnMember>` on local class.
    let box_of_own = TypeRef::Named {
        qualifier: Box::default(),
        name: Name::new("Box"),
        type_args: Box::new([TypeRef::named([], Name::new("OwnMember"))]),
        qualifier_args: Box::default(),
        nullable: Nullability::Unknown,
    };
    let resolved_box = resolve_body_class_member_type(db, view, &fim, local_tid, &box_of_own);
    assert!(matches!(
        resolved_box.kind(db),
        TypeKind::Applied { base, args, .. }
            if *base == box_tid
                && args.len() == 1
                && matches!(&args[0], TypeArg::Invariant(t)
                    if matches!(t.kind(db), TypeKind::Applied { base: m, .. } if *m == own_member_tid))
    ));

    // Anonymous class own and inherited member types.
    let anon_own_ty = resolve_body_class_member_type(
        db,
        view,
        &fim,
        anon_tid,
        &TypeRef::named([], Name::new("AnonMember")),
    );
    assert!(matches!(
        anon_own_ty.kind(db),
        TypeKind::Applied { base, .. } if *base == anon_member_tid
    ));
    let anon_inh_ty = resolve_body_class_member_type(
        db,
        view,
        &fim,
        anon_tid,
        &TypeRef::named([], Name::new("Inherited")),
    );
    assert!(matches!(
        anon_inh_ty.kind(db),
        TypeKind::Applied { base, .. } if *base == inherited_tid
    ));
}

// ============================================================================
// body_declaration_position, body_class_named, body_scope_name
// ============================================================================

#[test]
fn body_declaration_position_distinguishes_body_declared_from_member_and_named_classes() {
    let (mut db, sf) = TestDb::single_java(
        "class Host {\n\
             void m() {\n\
                 class First {\n\
                     class MemberOfLocal {}\n\
                 }\n\
                 class Second {}\n\
                 new Object() {\n\
                     class MemberOfAnon {}\n\
                 };\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let host = resolve_type_id(db, "", "Host").unwrap();
    let (func, bwsm) = top_level_func(db, sf, |b| !b.local_classes.is_empty());

    let first = find_local(db, func, &bwsm.body, "First");
    let member_of_local = find_local(db, func, &bwsm.body, "MemberOfLocal");
    let second = find_local(db, func, &bwsm.body, "Second");
    let member_of_anon = find_local(db, func, &bwsm.body, "MemberOfAnon");
    let anon = anonymous_class_type_id(db, func, 0);

    let first_pos = body_declaration_position(db, first).expect("First has body position");
    let second_pos = body_declaration_position(db, second).expect("Second has body position");
    let anon_pos = body_declaration_position(db, anon).expect("anon has body position");
    assert!(first_pos < second_pos);
    assert!(second_pos < anon_pos);

    assert_eq!(body_declaration_position(db, member_of_local), None);
    assert_eq!(body_declaration_position(db, member_of_anon), None);
    assert_eq!(body_declaration_position(db, host), None);
}

#[test]
fn body_class_named_and_body_scope_name_respect_block_scoping_and_shadowing() {
    let (mut db, sf) = TestDb::single_java(
        "class Host {\n\
             void m() {\n\
                 int before = 0;\n\
                 class OuterLocal {\n\
                     class MemberOnly {}\n\
                 }\n\
                 {\n\
                     class BlockOnly {}\n\
                     class OuterLocal {}\n\
                 }\n\
                 int after = 1;\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let (func, bwsm) = top_level_func(db, sf, |b| !b.local_classes.is_empty());
    let sites = body_sites(db, func);

    let outer_idx = bwsm
        .body
        .local_classes
        .iter()
        .position(|c| c.name.as_str() == "OuterLocal" && c.parent_local_index.is_none())
        .unwrap();
    let block_only_idx = bwsm
        .body
        .local_classes
        .iter()
        .position(|c| c.name.as_str() == "BlockOnly")
        .unwrap();
    let inner_shadow_idx = bwsm
        .body
        .local_classes
        .iter()
        .rposition(|c| c.name.as_str() == "OuterLocal" && c.parent_local_index.is_none())
        .unwrap();
    assert_ne!(outer_idx, inner_shadow_idx);

    let outer_tid = local_class_type_id(db, &bwsm.body, func, outer_idx as u32).unwrap();
    let block_only_tid = local_class_type_id(db, &bwsm.body, func, block_only_idx as u32).unwrap();
    let inner_shadow_tid =
        local_class_type_id(db, &bwsm.body, func, inner_shadow_idx as u32).unwrap();

    let outer_scope = sites.local_class_scope_in_body(outer_idx).unwrap();
    let block_scope = sites.local_class_scope_in_body(block_only_idx).unwrap();
    let shadow_scope = sites.local_class_scope_in_body(inner_shadow_idx).unwrap();

    // Before OuterLocal is declared: neither OuterLocal nor BlockOnly is visible.
    let before_outer = outer_scope.declared_in_body().start() - TextSize::from(1);
    assert_eq!(
        body_class_named(db, view, func, &bwsm.body, "OuterLocal", before_outer),
        None
    );
    assert_eq!(
        body_class_named(db, view, func, &bwsm.body, "BlockOnly", before_outer),
        None
    );

    // At OuterLocal declaration: OuterLocal is visible, MemberOnly is NOT (it's a member class).
    let at_outer = outer_scope.declared_in_body().start();
    assert_eq!(
        body_class_named(db, view, func, &bwsm.body, "OuterLocal", at_outer),
        Some(outer_tid)
    );
    assert_eq!(
        body_class_named(db, view, func, &bwsm.body, "MemberOnly", at_outer),
        None
    );

    // Inside nested block at BlockOnly (before inner shadow OuterLocal): sees BlockOnly and outer OuterLocal.
    let at_block_only = block_scope.declared_in_body().start();
    assert_eq!(
        body_class_named(db, view, func, &bwsm.body, "BlockOnly", at_block_only),
        Some(block_only_tid)
    );
    assert_eq!(
        body_class_named(db, view, func, &bwsm.body, "OuterLocal", at_block_only),
        Some(outer_tid)
    );

    // At inner shadow OuterLocal inside nested block: inner shadows outer.
    let at_shadow = shadow_scope.declared_in_body().start();
    assert_eq!(
        body_class_named(db, view, func, &bwsm.body, "OuterLocal", at_shadow),
        Some(inner_shadow_tid)
    );

    // After the nested block ends: BlockOnly is gone, outer OuterLocal is restored.
    let after_block = block_scope.block_in_body().end();
    assert_eq!(
        body_class_named(db, view, func, &bwsm.body, "BlockOnly", after_block),
        None
    );
    assert_eq!(
        body_class_named(db, view, func, &bwsm.body, "OuterLocal", after_block),
        Some(outer_tid)
    );

    // `at: None` finds the body's first local class of that name without position filtering.
    assert!(matches!(
        body_scope_name(
            db,
            view,
            func,
            &bwsm.body,
            TypeParameterScope::All,
            "OuterLocal",
            None,
        ),
        Some(BodyTypeName::Class(tid)) if tid == outer_tid
    ));
}

#[test]
fn body_scope_name_handles_type_parameter_scope_all_vs_hidden_and_member_shadowing() {
    let (mut db, sf) = TestDb::single_java(
        "class Super { static class Inherited {} }\n\
         class Host {\n\
             void m() {\n\
                 class Sibling {}\n\
                 class Local<T, S> extends Super {\n\
                     class S {}\n\
                     void work() {\n\
                         int x = 0;\n\
                     }\n\
                 }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    let super_tid = resolve_type_id(db, "", "Super").unwrap();
    let inherited_tid = declared_nested_type_id(db, super_tid, "Inherited").unwrap();

    let (m_func, m_bwsm) = top_level_func(db, sf, |b| !b.local_classes.is_empty());
    let sibling_tid = find_local(db, m_func, &m_bwsm.body, "Sibling");
    let local_tid = find_local(db, m_func, &m_bwsm.body, "Local");
    let local_s_tid = find_local(db, m_func, &m_bwsm.body, "S");

    let work_func = find_inner_method(db, sf, "work");
    let work_bwsm = function_body(db, work_func);

    // TypeParameterScope::All finds local class's T as TypeVariable.
    assert!(matches!(
        body_scope_name(
            db,
            view,
            work_func,
            &work_bwsm.body,
            TypeParameterScope::All,
            "T",
            None,
        ),
        Some(BodyTypeName::TypeVariable { owner, index: 0 }) if owner == local_tid
    ));

    // TypeParameterScope::Hidden suppresses T.
    assert!(
        body_scope_name(
            db,
            view,
            work_func,
            &work_bwsm.body,
            TypeParameterScope::Hidden,
            "T",
            None,
        )
        .is_none()
    );
    assert_eq!(
        body_class_named(db, view, work_func, &work_bwsm.body, "T", TextSize::from(0)),
        None
    );

    // Declared member class S shadows own type parameter S in both All and Hidden.
    assert!(matches!(
        body_scope_name(
            db,
            view,
            work_func,
            &work_bwsm.body,
            TypeParameterScope::All,
            "S",
            None,
        ),
        Some(BodyTypeName::Class(tid)) if tid == local_s_tid
    ));
    assert!(matches!(
        body_scope_name(
            db,
            view,
            work_func,
            &work_bwsm.body,
            TypeParameterScope::Hidden,
            "S",
            None,
        ),
        Some(BodyTypeName::Class(tid)) if tid == local_s_tid
    ));

    // Inherited member type and sibling local class from enclosing body are visible.
    assert!(matches!(
        body_scope_name(
            db,
            view,
            work_func,
            &work_bwsm.body,
            TypeParameterScope::All,
            "Inherited",
            None,
        ),
        Some(BodyTypeName::Class(tid)) if tid == inherited_tid
    ));
    assert!(matches!(
        body_scope_name(
            db,
            view,
            work_func,
            &work_bwsm.body,
            TypeParameterScope::All,
            "Sibling",
            None,
        ),
        Some(BodyTypeName::Class(tid)) if tid == sibling_tid
    ));
}

#[test]
fn body_scope_name_narrows_captured_type_parameter_scope_across_static_member_of_local() {
    // Regression test: crossing out of a static/non-inner member class inside a
    // generic local class must narrow `TypeParameterScope::Captured` so the
    // outer local class's type parameter `T` is not visible inside the static
    // member class, while a non-static/inner member class keeps `T` in scope.
    let (mut db, sf) = TestDb::single_java(
        "class Host {\n\
             void m() {\n\
                 class Local<T> {\n\
                     static class StaticMember {\n\
                         void inStatic() {}\n\
                     }\n\
                     class InnerMember {\n\
                         void inInner() {}\n\
                     }\n\
                 }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    let (m_func, m_bwsm) = top_level_func(db, sf, |b| !b.local_classes.is_empty());
    let local_tid = find_local(db, m_func, &m_bwsm.body, "Local");

    let in_static = find_inner_method(db, sf, "inStatic");
    let in_static_bwsm = function_body(db, in_static);
    let in_inner = find_inner_method(db, sf, "inInner");
    let in_inner_bwsm = function_body(db, in_inner);

    // Inside non-static inner member: Captured still sees Local's T.
    assert!(matches!(
        body_scope_name(
            db,
            view,
            in_inner,
            &in_inner_bwsm.body,
            TypeParameterScope::Captured,
            "T",
            None,
        ),
        Some(BodyTypeName::TypeVariable { owner, index: 0 }) if owner == local_tid
    ));

    // Inside static member: Captured must narrow past StaticMember so outer T is hidden.
    assert!(
        body_scope_name(
            db,
            view,
            in_static,
            &in_static_bwsm.body,
            TypeParameterScope::Captured,
            "T",
            None,
        )
        .is_none(),
        "outer local T must not be visible through TypeParameterScope::Captured inside static member class"
    );

    // Java's TypeParameterScope::All still finds T lexically (for downstream static-context checking).
    assert!(matches!(
        body_scope_name(
            db,
            view,
            in_static,
            &in_static_bwsm.body,
            TypeParameterScope::All,
            "T",
            None,
        ),
        Some(BodyTypeName::TypeVariable { owner, index: 0 }) if owner == local_tid
    ));
}
