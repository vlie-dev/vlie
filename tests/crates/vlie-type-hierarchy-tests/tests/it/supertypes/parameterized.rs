// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for parameterized_supertypes invalidation, forwarding, wildcards, body members, and diamonds.

use super::*;

/// reports on the next query.
#[test]
fn editing_a_supertype_invalidates_the_memo() {
    let (mut db, sf) = TestDb::single_java("class A {} class B {} class Leaf extends A {}");
    db.seal_workspace();

    fn names(db: &TestDb) -> Vec<String> {
        let tid = resolve_type_id(db.db(), "", "Leaf").expect("Leaf resolves");
        let leaf_ty = bare(db.db(), tid);
        parameterized_supertypes(db.db(), ClassViewKey::POOL, leaf_ty)
            .iter()
            .filter_map(|s| match s.kind(db.db()) {
                TypeKind::Applied { base, .. } => Some(base.fqn(db.db()).class_path[0].to_string()),
                _ => None,
            })
            .collect()
    }

    assert!(
        names(&db).contains(&"A".to_string()),
        "Leaf extends A, so A must be in its chain; got {:?}",
        names(&db)
    );

    let edited: Arc<str> = Arc::from("class A {} class B {} class Leaf extends B {}");
    sf.set_text(db.db_mut())
        .to(SourceText::Loaded(edited.clone()));
    sf.set_content_hash(db.db_mut())
        .to(ContentHash::of(&edited));

    let after = names(&db);
    assert!(
        after.contains(&"B".to_string()),
        "after editing `extends A` to `extends B`, B must appear; got {after:?}"
    );
    assert!(
        !after.contains(&"A".to_string()),
        "after the edit, the stale supertype A must be gone; got {after:?}"
    );
}

/// Editing a member of one class leaves another class of the same file
/// alone: its declaration compares equal, so Salsa backdates `type_decl`
/// and its supertypes are not computed again.
#[test]
fn editing_one_class_keeps_another_class_supertypes() {
    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let (sf, _) =
        db.add_java("class Base {} class Leaf extends Base {} class Other { void m() {} }");
    db.seal_workspace();

    fn supertypes_of_leaf(db: &TestDb) -> usize {
        let tid = resolve_type_id(db.db(), "", "Leaf").expect("Leaf resolves");
        parameterized_supertypes(db.db(), ClassViewKey::POOL, bare(db.db(), tid)).len()
    }

    let before = supertypes_of_leaf(&db);
    let edited: Arc<str> =
        Arc::from("class Base {} class Leaf extends Base {} class Other { long m() {} }");
    sf.set_text(db.db_mut())
        .to(SourceText::Loaded(edited.clone()));
    sf.set_content_hash(db.db_mut())
        .to(ContentHash::of(&edited));
    *logs.lock() = Some(Vec::new());
    assert_eq!(supertypes_of_leaf(&db), before);

    let executed = logs.lock().take().unwrap_or_default();
    assert!(
        executed.iter().any(|e| e.contains("item_tree")),
        "the edit must reach the file's item tree; ran {executed:#?}"
    );
    assert!(
        !executed.iter().any(|e| e.contains("supertypes_in_view")),
        "Leaf's supertypes must stay memoized after an edit to Other; ran {executed:#?}"
    );
}

#[test]
fn non_applied_returns_empty() {
    let db = TestDb::default();
    let ty = Type::new_primitive(db.db(), PrimitiveType::Int);
    let result = parameterized_supertypes(db.db(), ClassViewKey::POOL, ty);
    assert!(result.is_empty());
}

#[test]
fn two_hop_type_param_forwarding_substitutes_past_the_first_supertype() {
    let (mut db, _sf) = TestDb::single_java(
        "class Concrete {} \
         abstract class Grand<N> { protected N wrapped; } \
         abstract class Mid<N> extends Grand<N> {} \
         class Leaf extends Mid<Concrete> {}",
    );
    db.seal_workspace();
    let leaf_tid = resolve_type_id(db.db(), "", "Leaf").expect("Leaf resolves");
    let concrete_tid = resolve_type_id(db.db(), "", "Concrete").expect("Concrete resolves");
    let supers = parameterized_supertypes(db.db(), ClassViewKey::POOL, bare(db.db(), leaf_tid));
    let grand = supers
        .iter()
        .find_map(|s| match s.kind(db.db()) {
            TypeKind::Applied { base, args, .. } if base.fqn(db.db()).class_path[0] == "Grand" => {
                Some(args)
            }
            _ => None,
        })
        .expect("Grand must appear in Leaf's supertype chain");
    assert_eq!(grand.len(), 1);
    match &grand[0] {
        TypeArg::Invariant(t) => assert_eq!(
            *t.kind(db.db()),
            TypeKind::Applied {
                base: concrete_tid,
                args: Box::new([]),
                outer: None,
            },
            "Grand's N must resolve to Concrete, not degrade to Star two hops up"
        ),
        other => panic!("expected Grand<Concrete>, got {other:?}"),
    }
}

#[test]
fn an_unresolved_supertype_argument_is_unknown_and_a_wildcard_stays_a_wildcard() {
    let (mut db, _sf) = TestDb::single_java(
        "class Box<T> {} \
         class Wild extends Box<Box<?>> {} \
         class Named extends Box<Missing> {} \
         class Arr extends Box<Missing[]> {} \
         class Bounded extends Box<Box<? extends Missing>> {}",
    );
    db.seal_workspace();
    let db = db.db();
    let box_arg = |name: &str| -> TypeArg<'_> {
        let tid = resolve_type_id(db, "", name).expect("class resolves");
        parameterized_supertypes(db, ClassViewKey::POOL, bare(db, tid))
            .iter()
            .find_map(|s| match s.kind(db) {
                TypeKind::Applied { base, args, .. } if base.fqn(db).class_path[0] == "Box" => {
                    args.first().cloned()
                }
                _ => None,
            })
            .expect("Box is a supertype")
    };
    fn inner<'db>(db: &'db dyn Db, arg: &TypeArg<'db>) -> TypeArg<'db> {
        match arg {
            TypeArg::Invariant(t) => match t.kind(db) {
                TypeKind::Applied { args, .. } => args[0].clone(),
                other => panic!("expected Box<...>, got {other:?}"),
            },
            other => panic!("expected an invariant Box<...>, got {other:?}"),
        }
    }
    let is_error =
        |arg: &TypeArg<'_>| matches!(arg, TypeArg::Invariant(t) if *t.kind(db) == TypeKind::Error);
    assert_eq!(inner(db, &box_arg("Wild")), TypeArg::Star);
    assert!(is_error(&box_arg("Named")));
    assert!(is_error(&box_arg("Arr")));
    assert!(is_error(&inner(db, &box_arg("Bounded"))));
}

#[test]
fn error_type_returns_empty() {
    let db = TestDb::default();
    let ty = Type::new_error(db.db());
    let result = parameterized_supertypes(db.db(), ClassViewKey::POOL, ty);
    assert!(result.is_empty());
}

#[test]
fn applied_with_empty_index_returns_empty() {
    let db = TestDb::default();
    let base = TypeId::new(db.db(), DeclOrigin::Error, FqName::empty());
    let result = parameterized_supertypes(db.db(), ClassViewKey::POOL, bare(db.db(), base));
    assert!(result.is_empty());
}

#[test]
fn unit_type_returns_empty() {
    let db = TestDb::default();
    let ty = Type::new_unit(db.db());
    let result = parameterized_supertypes(db.db(), ClassViewKey::POOL, ty);
    assert!(result.is_empty());
}

/// The argument a `?` gives `Y` when `class` is read with every argument `?`.
pub(super) fn y_arg_of_wildcard_class<'db>(
    db: &'db dyn Db,
    class: &str,
    arity: usize,
) -> TypeArg<'db> {
    let tid = resolve_type_id(db, "", class).expect("class resolves");
    let ty = applied(db, tid, vec![TypeArg::Star; arity]);
    parameterized_supertypes(db, ClassViewKey::POOL, ty)
        .iter()
        .find_map(|s| match s.kind(db) {
            TypeKind::Applied { base, args, .. } if base.fqn(db).class_path[0] == "Y" => {
                args.first().cloned()
            }
            _ => None,
        })
        .expect("Y is a supertype")
}

#[test]
fn a_wildcard_takes_its_parameters_declared_bound_into_the_supertype() {
    let (mut db, _sf) = TestDb::single_java(
        "class Base {} interface Y<T> {} class N<C extends Base> implements Y<C> {}",
    );
    db.seal_workspace();
    let db = db.db();
    let base = resolve_type_id(db, "", "Base").expect("Base resolves");
    match y_arg_of_wildcard_class(db, "N", 1) {
        TypeArg::Covariant(bound) => assert!(
            matches!(bound.kind(db), TypeKind::Applied { base: b, .. } if *b == base),
            "N<?>'s Y must be Y<? extends Base>, got Y<? extends {:?}>",
            bound.kind(db)
        ),
        other => panic!("expected Y<? extends Base>, got Y<{other:?}>"),
    }
}

#[test]
fn a_wildcard_bound_naming_another_parameter_stays_a_wildcard() {
    let (mut db, _sf) =
        TestDb::single_java("interface Y<T> {} class X<A, B extends A> implements Y<B> {}");
    db.seal_workspace();
    let db = db.db();
    assert_eq!(y_arg_of_wildcard_class(db, "X", 2), TypeArg::Star);
}

#[test]
fn java_body_member_class_preserves_parameterized_supertype() {
    let (mut db, sf) = TestDb::single_java(
        "class String {} \
         class Holder { \
             void m() { \
                 class L { \
                     class B<T> { T get() { return null; } } \
                     class C extends B<String> {} \
                 } \
             } \
         }",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let (func, bwsm) = top_level_func(db, sf, |b| {
        b.local_classes.iter().any(|c| c.name.as_str() == "B")
    });
    let b_tid = find_local(db, func, &bwsm.body, "B");
    let c_tid = find_local(db, func, &bwsm.body, "C");
    let string_tid = resolve_type_id(db, "", "String").expect("String tid");
    let b_args = parameterized_supertypes(db, view, bare(db, c_tid))
        .iter()
        .find_map(|s| match s.kind(db) {
            TypeKind::Applied { base, args, .. } if *base == b_tid => Some(args.clone()),
            _ => None,
        })
        .expect("B must appear in C's parameterized supertypes");
    assert_eq!(b_args.len(), 1, "C extends B<String> must not become raw B");
    assert!(
        matches!(
            &b_args[0],
            TypeArg::Invariant(arg)
                if matches!(arg.kind(db), TypeKind::Applied { base, .. } if *base == string_tid)
        ),
        "expected B<String>, got B<{b_args:?}>"
    );
}

#[test]
fn kotlin_body_member_class_preserves_parameterized_supertype() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Tag\n\
         fun m() {\n\
             class L {\n\
                 open inner class B<T> {\n\
                     fun get(): T = TODO()\n\
                 }\n\
                 inner class C : B<Tag>()\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let func = file_functions(db, sf)
        .iter()
        .copied()
        .find(|f| f.inner_class(db).is_none())
        .expect("fun m");
    let bwsm = function_body(db, func);
    let b_tid = find_local(db, func, &bwsm.body, "B");
    let c_tid = find_local(db, func, &bwsm.body, "C");
    let tag_tid = resolve_type_id(db, "", "Tag").expect("Tag tid");
    let b_args = parameterized_supertypes(db, view, bare(db, c_tid))
        .iter()
        .find_map(|s| match s.kind(db) {
            TypeKind::Applied { base, args, .. } if *base == b_tid => Some(args.clone()),
            _ => None,
        })
        .expect("B must appear in C's parameterized supertypes");
    assert_eq!(b_args.len(), 1, "C : B<Tag>() must retain Tag");
    assert!(
        matches!(
            &b_args[0],
            TypeArg::Invariant(arg)
                if matches!(arg.kind(db), TypeKind::Applied { base, .. } if *base == tag_tid)
        ),
        "expected B<Tag>, got B<{b_args:?}>"
    );
}

#[test]
fn hierarchy_resolved_handles_intersections() {
    let (mut db, _) = TestDb::single_java(
        "interface A {}\n\
         interface B {}\n\
         interface Bad extends Missing {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let make = |name| bare(db, resolve_type_id(db, "", name).expect("class"));
    let a = make("A");
    let b = make("B");
    let bad = make("Bad");

    let ok = Type::new(
        db,
        TypeKind::Intersection(Box::new([a, b])),
        Nullability::NotNull,
    );
    assert!(hierarchy_resolved(db, ClassViewKey::POOL, ok));

    let unresolved = Type::new(
        db,
        TypeKind::Intersection(Box::new([a, bad])),
        Nullability::NotNull,
    );
    assert!(!hierarchy_resolved(db, ClassViewKey::POOL, unresolved));

    let with_error = Type::new(
        db,
        TypeKind::Intersection(Box::new([a, Type::new_error(db)])),
        Nullability::NotNull,
    );
    assert!(!hierarchy_resolved(db, ClassViewKey::POOL, with_error));
}

#[test]
fn diamond_supertypes_are_deduplicated() {
    let (mut db, _) = TestDb::single_java(
        "interface Root<T> {}\n\
         interface Left<T> extends Root<T> {}\n\
         interface Right<T> extends Root<T> {}\n\
         class Diamond<T> implements Left<T>, Right<T> {}\n\
         class Item {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let diamond_tid = resolve_type_id(db, "", "Diamond").expect("Diamond");
    let root_tid = resolve_type_id(db, "", "Root").expect("Root");
    let item_ty = bare(db, resolve_type_id(db, "", "Item").expect("Item"));
    let diamond_ty = applied(db, diamond_tid, vec![TypeArg::Invariant(item_ty)]);
    let supertypes = parameterized_supertypes(db, ClassViewKey::POOL, diamond_ty);
    let root_count = supertypes
        .iter()
        .filter(|t| matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == root_tid))
        .count();
    assert_eq!(
        root_count, 1,
        "diamond Root<Item> must appear once: {supertypes:?}"
    );
}

#[test]
fn editing_interface_hierarchy_updates_direct_resolved_and_parameterized_supertypes() {
    let (mut db, sf) = TestDb::single_java(
        "interface A {}\n\
         interface B {}\n\
         class Leaf implements A {}\n",
    );
    db.seal_workspace();

    {
        let a_tid = resolve_type_id(db.db(), "", "A").unwrap();
        let b_tid = resolve_type_id(db.db(), "", "B").unwrap();
        let leaf_tid = resolve_type_id(db.db(), "", "Leaf").unwrap();
        let view = ClassViewKey::of_file(db.db(), sf.file_id(db.db()));

        assert!(direct_supertypes(db.db(), view, leaf_tid).contains(&a_tid));
        assert!(!direct_supertypes(db.db(), view, leaf_tid).contains(&b_tid));
        assert!(supertypes_resolved(db.db(), view, leaf_tid));
    }

    // Edit Leaf to implement B and an unresolved interface Missing.
    db.set_file_text(
        sf,
        "interface A {}\n\
         interface B {}\n\
         class Leaf implements B, Missing {}\n",
    );
    {
        let a_tid = resolve_type_id(db.db(), "", "A").unwrap();
        let b_tid = resolve_type_id(db.db(), "", "B").unwrap();
        let leaf_tid = resolve_type_id(db.db(), "", "Leaf").unwrap();
        let view = ClassViewKey::of_file(db.db(), sf.file_id(db.db()));
        let direct = resolve_direct_supertypes(db.db(), view, leaf_tid);
        assert!(!direct.complete);
        assert!(direct.ids.contains(&b_tid));
        assert!(!direct.ids.contains(&a_tid));
        assert!(!supertypes_resolved(db.db(), view, leaf_tid));
    }

    // Fix Missing -> A; now both B and A resolve completely.
    db.set_file_text(
        sf,
        "interface A {}\n\
         interface B {}\n\
         class Leaf implements B, A {}\n",
    );
    let a_tid = resolve_type_id(db.db(), "", "A").unwrap();
    let b_tid = resolve_type_id(db.db(), "", "B").unwrap();
    let leaf_tid = resolve_type_id(db.db(), "", "Leaf").unwrap();
    let view = ClassViewKey::of_file(db.db(), sf.file_id(db.db()));
    assert!(supertypes_resolved(db.db(), view, leaf_tid));
    let supers = parameterized_supertypes(db.db(), view, bare(db.db(), leaf_tid));
    assert!(
        supers
            .iter()
            .any(|t| matches!(t.kind(db.db()), TypeKind::Applied { base, .. } if *base == b_tid))
    );
    assert!(
        supers
            .iter()
            .any(|t| matches!(t.kind(db.db()), TypeKind::Applied { base, .. } if *base == a_tid))
    );
}
