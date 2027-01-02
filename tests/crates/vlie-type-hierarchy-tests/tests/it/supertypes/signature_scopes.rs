// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for body_class_signature_name, nested_type_in, and declared_nested_type_in.

use super::*;

#[test]
fn body_class_signature_name_separates_header_and_members_scopes() {
    let (mut db, sf) = TestDb::single_java(
        "package p;\n\
         class Member {}\n\
         class Super {\n\
             static class Inherited {}\n\
         }\n\
         class Host<H> {\n\
             <M> void f() {\n\
                 class Earlier {}\n\
                 class Local<L> extends Super {\n\
                     class Member {}\n\
                 }\n\
                 class Later {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let fim = file_import_map(db, sf);

    let pkg_member = resolve_type_id(db, "p", "Member").unwrap();
    let super_tid = resolve_type_id(db, "p", "Super").unwrap();
    let inherited_tid = declared_nested_type_id(db, super_tid, "Inherited").unwrap();
    let host_tid = resolve_type_id(db, "p", "Host").unwrap();

    let (func, bwsm) = top_level_func(db, sf, |b| !b.local_classes.is_empty());
    let earlier_tid = find_local(db, func, &bwsm.body, "Earlier");
    let local_tid = find_local(db, func, &bwsm.body, "Local");
    let local_member_tid = find_local(db, func, &bwsm.body, "Member");

    // Own name `Local` resolves in both Header and Members.
    assert!(matches!(
        body_class_signature_name(db, view, &fim, local_tid, SignatureScope::Header, "Local"),
        Some(SignatureTypeName::Class(tid)) if tid == local_tid
    ));
    assert!(matches!(
        body_class_signature_name(db, view, &fim, local_tid, SignatureScope::Members, "Local"),
        Some(SignatureTypeName::Class(tid)) if tid == local_tid
    ));

    // Own type param `L` resolves in both Header and Members.
    assert!(matches!(
        body_class_signature_name(db, view, &fim, local_tid, SignatureScope::Header, "L"),
        Some(SignatureTypeName::TypeVariable { owner, index: 0 }) if owner == local_tid
    ));
    assert!(matches!(
        body_class_signature_name(db, view, &fim, local_tid, SignatureScope::Members, "L"),
        Some(SignatureTypeName::TypeVariable { owner, index: 0 }) if owner == local_tid
    ));

    // `Member`: Header must see top-level `p.Member`, Members must see `Local.Member`.
    assert!(matches!(
        body_class_signature_name(db, view, &fim, local_tid, SignatureScope::Header, "Member"),
        Some(SignatureTypeName::Class(tid)) if tid == pkg_member
    ));
    assert!(matches!(
        body_class_signature_name(db, view, &fim, local_tid, SignatureScope::Members, "Member"),
        Some(SignatureTypeName::Class(tid)) if tid == local_member_tid
    ));

    // `Inherited`: Header must NOT see `Local`'s inherited member type; Members MUST.
    assert!(
        body_class_signature_name(
            db,
            view,
            &fim,
            local_tid,
            SignatureScope::Header,
            "Inherited",
        )
        .is_none()
    );
    assert!(matches!(
        body_class_signature_name(
            db,
            view,
            &fim,
            local_tid,
            SignatureScope::Members,
            "Inherited",
        ),
        Some(SignatureTypeName::Class(tid)) if tid == inherited_tid
    ));

    // Sibling local class declared before `Local` is visible in both; `Later` is visible in neither.
    assert!(matches!(
        body_class_signature_name(db, view, &fim, local_tid, SignatureScope::Header, "Earlier"),
        Some(SignatureTypeName::Class(tid)) if tid == earlier_tid
    ));
    assert!(matches!(
        body_class_signature_name(db, view, &fim, local_tid, SignatureScope::Members, "Earlier"),
        Some(SignatureTypeName::Class(tid)) if tid == earlier_tid
    ));
    assert!(
        body_class_signature_name(db, view, &fim, local_tid, SignatureScope::Header, "Later")
            .is_none()
    );
    assert!(
        body_class_signature_name(db, view, &fim, local_tid, SignatureScope::Members, "Later")
            .is_none()
    );

    // Enclosing method's type parameter `M` is visible in both Header and Members.
    assert!(matches!(
        body_class_signature_name(db, view, &fim, local_tid, SignatureScope::Header, "M"),
        Some(SignatureTypeName::TypeVariable { index: 0, .. })
    ));
    assert!(matches!(
        body_class_signature_name(db, view, &fim, local_tid, SignatureScope::Members, "M"),
        Some(SignatureTypeName::TypeVariable { index: 0, .. })
    ));

    // Enclosing class's type parameter `H` is visible in both Header and Members.
    assert!(matches!(
        body_class_signature_name(db, view, &fim, local_tid, SignatureScope::Header, "H"),
        Some(SignatureTypeName::TypeVariable { owner, index: 0 }) if owner == host_tid
    ));
    assert!(matches!(
        body_class_signature_name(db, view, &fim, local_tid, SignatureScope::Members, "H"),
        Some(SignatureTypeName::TypeVariable { owner, index: 0 }) if owner == host_tid
    ));

    // Unresolved name returns None.
    assert!(
        body_class_signature_name(db, view, &fim, local_tid, SignatureScope::Members, "Nope")
            .is_none()
    );
}

#[test]
fn body_class_signature_name_reports_ambiguous_inherited_member_type() {
    let (mut db, sf) = TestDb::single_java(
        "interface I1 { class Dup {} }\n\
         interface I2 { class Dup {} }\n\
         class Host {\n\
             void m() {\n\
                 class LocalAmb implements I1, I2 {}\n\
             }\n\
         }\n\
         class OuterAmb implements I1, I2 {\n\
             void m() {\n\
                 class LocalInsideOuterAmb {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let fim = file_import_map(db, sf);

    let (host_fn, host_bwsm) = top_level_func(db, sf, |b| {
        b.local_classes
            .iter()
            .any(|c| c.name.as_str() == "LocalAmb")
    });
    let local_amb = find_local(db, host_fn, &host_bwsm.body, "LocalAmb");

    let local_dup =
        body_class_signature_name(db, view, &fim, local_amb, SignatureScope::Members, "Dup")
            .expect("ambiguous Dup");
    assert!(
        matches!(local_dup, SignatureTypeName::Ambiguous(_)),
        "LocalAmb inheriting Dup from I1 and I2 must be Ambiguous; got {local_dup:?}"
    );
    // `body_type_name()` lowers `Ambiguous(tid)` to `BodyTypeName::Class(tid)`.
    assert!(matches!(local_dup.body_type_name(), BodyTypeName::Class(_)));

    let (outer_fn, outer_bwsm) = top_level_func(db, sf, |b| {
        b.local_classes
            .iter()
            .any(|c| c.name.as_str() == "LocalInsideOuterAmb")
    });
    let inside_outer = find_local(db, outer_fn, &outer_bwsm.body, "LocalInsideOuterAmb");
    let outer_dup =
        body_class_signature_name(db, view, &fim, inside_outer, SignatureScope::Members, "Dup")
            .expect("ambiguous Dup on enclosing OuterAmb");
    assert!(
        matches!(outer_dup, SignatureTypeName::Ambiguous(_)),
        "enclosing OuterAmb inheriting Dup from I1 and I2 must be Ambiguous; got {outer_dup:?}"
    );
}

#[test]
fn members_scope_name_prefers_declared_nested_type_over_enclosing_type_variable() {
    // Regression test: `members_scope_name` must check `declared_nested_type_in`
    // before returning `TypeVariable` on a named enclosing class:
    // `class Outer<T> { static class T {} void f() { class Local {} } }`
    // must resolve `T` to `Outer.T`, not `Outer`'s type variable `T`.
    let (mut db, sf) = TestDb::single_java(
        "class Outer<T, U> {\n\
             static class T {}\n\
             void f() {\n\
                 class Local {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let fim = file_import_map(db, sf);

    let outer_tid = resolve_type_id(db, "", "Outer").unwrap();
    let outer_t_class = declared_nested_type_id(db, outer_tid, "T").unwrap();

    let (func, bwsm) = top_level_func(db, sf, |b| !b.local_classes.is_empty());
    let local_tid = find_local(db, func, &bwsm.body, "Local");

    // `T` resolves to `Outer.T` (the declared nested class) in both Header and Members.
    for scope in [SignatureScope::Header, SignatureScope::Members] {
        let resolved_t = body_class_signature_name(db, view, &fim, local_tid, scope, "T");
        assert!(
            matches!(resolved_t, Some(SignatureTypeName::Class(tid)) if tid == outer_t_class),
            "in {scope:?}, `T` must resolve to Outer.T rather than Outer's type variable; got {resolved_t:?}"
        );
        // `U` has no nested class of the same name, so it resolves to Outer's type variable.
        let resolved_u = body_class_signature_name(db, view, &fim, local_tid, scope, "U");
        assert!(
            matches!(resolved_u, Some(SignatureTypeName::TypeVariable { owner, index: 1 }) if owner == outer_tid),
            "in {scope:?}, `U` must resolve to Outer's type variable U; got {resolved_u:?}"
        );
    }

    // Verify SignatureTypeName::body_type_name() conversion for Class and TypeVariable.
    assert!(matches!(
        SignatureTypeName::Class(outer_t_class).body_type_name(),
        BodyTypeName::Class(tid) if tid == outer_t_class
    ));
    assert!(matches!(
        SignatureTypeName::TypeVariable {
            owner: outer_tid,
            index: 1,
        }
        .body_type_name(),
        BodyTypeName::TypeVariable { owner, index: 1 } if owner == outer_tid
    ));
}

#[test]
fn body_class_signature_name_ignores_broken_single_type_import() {
    let (mut db, sf) = TestDb::single_java(
        "import nonexistent.Ghost;\n\
         class Host {\n\
             void m() {\n\
                 class Local {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let fim = file_import_map(db, sf);

    let (func, bwsm) = top_level_func(db, sf, |b| !b.local_classes.is_empty());
    let local_tid = find_local(db, func, &bwsm.body, "Local");

    assert!(
        body_class_signature_name(db, view, &fim, local_tid, SignatureScope::Members, "Ghost")
            .is_none(),
        "a single-type import of a missing class must not yield a DeclOrigin::Error Class"
    );
}

// ============================================================================
// nested_type_in, declared_nested_type_in, view_matters
// ============================================================================

#[test]
fn nested_type_in_and_declared_nested_type_in_cover_named_local_and_anonymous() {
    let (mut db, sf) = TestDb::single_java(
        "class Super {\n\
             static class Inherited {}\n\
         }\n\
         class Sub extends Super {\n\
             static class Direct {}\n\
         }\n\
         class Host {\n\
             void m() {\n\
                 class LocalSub extends Super {\n\
                     class LocalDirect {}\n\
                 }\n\
                 new Super() {\n\
                     class AnonDirect {}\n\
                 };\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    let super_tid = resolve_type_id(db, "", "Super").unwrap();
    let inherited = declared_nested_type_id(db, super_tid, "Inherited").unwrap();
    let sub_tid = resolve_type_id(db, "", "Sub").unwrap();
    let direct = declared_nested_type_id(db, sub_tid, "Direct").unwrap();

    // Named class: direct vs inherited vs absent.
    assert_eq!(nested_type_in(db, view, sub_tid, "Direct"), Some(direct));
    assert_eq!(
        declared_nested_type_in(db, view, sub_tid, "Direct"),
        Some(direct)
    );
    assert_eq!(
        nested_type_in(db, view, sub_tid, "Inherited"),
        Some(inherited)
    );
    assert_eq!(
        declared_nested_type_in(db, view, sub_tid, "Inherited"),
        None
    );
    assert_eq!(nested_type_in(db, view, sub_tid, "Missing"), None);
    assert_eq!(declared_nested_type_in(db, view, sub_tid, "Missing"), None);

    // Local & anonymous classes: direct vs inherited vs absent.
    let (func, bwsm) = top_level_func(db, sf, |b| !b.local_classes.is_empty());
    let local_sub = find_local(db, func, &bwsm.body, "LocalSub");
    let local_direct = find_local(db, func, &bwsm.body, "LocalDirect");
    let anon_direct = find_local(db, func, &bwsm.body, "AnonDirect");
    let anon = anonymous_class_type_id(db, func, 0);

    assert_eq!(
        nested_type_in(db, view, local_sub, "LocalDirect"),
        Some(local_direct)
    );
    assert_eq!(
        declared_nested_type_in(db, view, local_sub, "LocalDirect"),
        Some(local_direct)
    );
    assert_eq!(
        nested_type_in(db, view, local_sub, "Inherited"),
        Some(inherited)
    );
    assert_eq!(
        declared_nested_type_in(db, view, local_sub, "Inherited"),
        None
    );

    assert_eq!(
        nested_type_in(db, view, anon, "AnonDirect"),
        Some(anon_direct)
    );
    assert_eq!(
        declared_nested_type_in(db, view, anon, "AnonDirect"),
        Some(anon_direct)
    );
    assert_eq!(nested_type_in(db, view, anon, "Inherited"), Some(inherited));
    assert_eq!(declared_nested_type_in(db, view, anon, "Inherited"), None);
}

#[test]
fn body_class_signature_name_covers_constructor_tp_nested_locals_and_anonymous_classes() {
    let (mut db, sf) = TestDb::single_java(
        "class Super { static class Inherited {} }\n\
         class Host<H> {\n\
             <C> Host() {\n\
                 class InCtor {}\n\
             }\n\
             <M> void m() {\n\
                 class Sibling {}\n\
                 class OuterLocal<A> {\n\
                     class MidLocal<B> {\n\
                         class InnerLocal {}\n\
                     }\n\
                 }\n\
                 new Super() {\n\
                     class AnonNested {}\n\
                 };\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let fim = file_import_map(db, sf);

    let super_tid = resolve_type_id(db, "", "Super").unwrap();
    let inherited = declared_nested_type_id(db, super_tid, "Inherited").unwrap();
    let host_tid = resolve_type_id(db, "", "Host").unwrap();

    // Local class inside generic constructor sees constructor's `C` and class's `H`.
    let (ctor_fn, ctor_bwsm) = top_level_func(db, sf, |b| {
        b.local_classes.iter().any(|c| c.name.as_str() == "InCtor")
    });
    let in_ctor = find_local(db, ctor_fn, &ctor_bwsm.body, "InCtor");
    assert!(matches!(
        body_class_signature_name(db, view, &fim, in_ctor, SignatureScope::Header, "C"),
        Some(SignatureTypeName::TypeVariable { index: 0, .. })
    ));
    assert!(matches!(
        body_class_signature_name(db, view, &fim, in_ctor, SignatureScope::Members, "H"),
        Some(SignatureTypeName::TypeVariable { owner, index: 0 }) if owner == host_tid
    ));

    // Three-level nested local class sees B, A, Sibling, M, and H.
    let (m_fn, m_bwsm) = top_level_func(db, sf, |b| {
        b.local_classes
            .iter()
            .any(|c| c.name.as_str() == "InnerLocal")
    });
    let sibling = find_local(db, m_fn, &m_bwsm.body, "Sibling");
    let outer_local = find_local(db, m_fn, &m_bwsm.body, "OuterLocal");
    let mid_local = find_local(db, m_fn, &m_bwsm.body, "MidLocal");
    let inner_local = find_local(db, m_fn, &m_bwsm.body, "InnerLocal");
    let anon = anonymous_class_type_id(db, m_fn, 0);
    let anon_nested = find_local(db, m_fn, &m_bwsm.body, "AnonNested");

    assert!(matches!(
        body_class_signature_name(db, view, &fim, inner_local, SignatureScope::Members, "B"),
        Some(SignatureTypeName::TypeVariable { owner, index: 0 }) if owner == mid_local
    ));
    assert!(matches!(
        body_class_signature_name(db, view, &fim, inner_local, SignatureScope::Members, "A"),
        Some(SignatureTypeName::TypeVariable { owner, index: 0 }) if owner == outer_local
    ));
    assert!(matches!(
        body_class_signature_name(db, view, &fim, inner_local, SignatureScope::Members, "Sibling"),
        Some(SignatureTypeName::Class(tid)) if tid == sibling
    ));
    assert!(matches!(
        body_class_signature_name(db, view, &fim, inner_local, SignatureScope::Members, "M"),
        Some(SignatureTypeName::TypeVariable { index: 0, .. })
    ));
    assert!(matches!(
        body_class_signature_name(db, view, &fim, inner_local, SignatureScope::Members, "H"),
        Some(SignatureTypeName::TypeVariable { owner, index: 0 }) if owner == host_tid
    ));

    // Anonymous class: Header does NOT see AnonNested or Inherited, Members sees both.
    assert!(
        body_class_signature_name(db, view, &fim, anon, SignatureScope::Header, "AnonNested")
            .is_none()
    );
    assert!(
        body_class_signature_name(db, view, &fim, anon, SignatureScope::Header, "Inherited")
            .is_none()
    );
    assert!(matches!(
        body_class_signature_name(db, view, &fim, anon, SignatureScope::Members, "AnonNested"),
        Some(SignatureTypeName::Class(tid)) if tid == anon_nested
    ));
    assert!(matches!(
        body_class_signature_name(db, view, &fim, anon, SignatureScope::Members, "Inherited"),
        Some(SignatureTypeName::Class(tid)) if tid == inherited
    ));
    // Member class of anonymous class sees anonymous class's inherited member and outer sibling.
    assert!(matches!(
        body_class_signature_name(db, view, &fim, anon_nested, SignatureScope::Members, "Inherited"),
        Some(SignatureTypeName::Class(tid)) if tid == inherited
    ));
    assert!(matches!(
        body_class_signature_name(db, view, &fim, anon_nested, SignatureScope::Members, "Sibling"),
        Some(SignatureTypeName::Class(tid)) if tid == sibling
    ));
}
