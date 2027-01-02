// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

// ── Common supertype (LUB) ────────────────────────────────────────────

#[test]
fn common_supertype_same_type() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let result = chk.common_supertype(s, s);
    assert_eq!(result, s);
}

#[test]
fn common_supertype_error_transparent() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let result = chk.common_supertype(error_ty(db.db()), s);
    assert_eq!(result, s);
    let result = chk.common_supertype(s, error_ty(db.db()));
    assert_eq!(result, s);
}

#[test]
fn common_supertype_both_error() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let result = chk.common_supertype(error_ty(db.db()), error_ty(db.db()));
    assert_eq!(result, error_ty(db.db()));
}

#[test]
fn common_supertype_never_transparent() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let result = chk.common_supertype(never_ty(db.db()), s);
    assert_eq!(result, s);
}

#[test]
fn common_supertype_postponed_transparent() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let p = postponed_ty(db.db(), 0);
    let result = chk.common_supertype(p, s);
    assert_eq!(result, s);
    let result = chk.common_supertype(s, p);
    assert_eq!(result, s);
}

#[test]
fn common_supertype_unrelated_to_object() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let i = int_ty(db.db());
    let result = chk.common_supertype(s, i);
    assert_eq!(result.nullability(db.db()), Nullability::NotNull);
    assert!(matches!(result.kind(db.db()), TypeKind::Applied { .. }));
}

#[test]
fn common_supertype_string_and_nullable_string() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let s_nullable = nullable_ty(s, db.db());
    let result = chk.common_supertype(s, s_nullable);
    assert_eq!(result.nullability(db.db()), Nullability::Nullable);
}

#[test]
fn common_supertype_merges_matching_invariant_positions_instead_of_starring_both() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let tuple2 = make_type_id(db.db(), "", "Tuple2");
    let integer = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "Integer"), &[]);
    let object = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "Object"), &[]);
    let a = applied_ty(
        db.db(),
        tuple2,
        &[
            TypeArg::Invariant(integer),
            TypeArg::Invariant(never_ty(db.db())),
        ],
    );
    let b = applied_ty(
        db.db(),
        tuple2,
        &[TypeArg::Invariant(integer), TypeArg::Invariant(object)],
    );
    let result = chk.common_supertype(a, b);
    let TypeKind::Applied { base, args, .. } = result.kind(db.db()) else {
        panic!("expected an Applied type, got {result:?}");
    };
    assert_eq!(*base, tuple2);
    assert_eq!(
        args.as_ref(),
        &[TypeArg::Invariant(integer), TypeArg::Invariant(object)],
        "position 0 (Integer == Integer) must merge to Integer, and \
         position 1 (Never vs Object) must yield to Object — neither \
         should collapse to Star, got {result:?}"
    );
}

#[test]
fn nested_unresolved_marker_in_an_invariant_type_arg_stays_compatible() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let list = make_type_id(db.db(), "", "ListX");
    let tuple2 = make_type_id(db.db(), "", "Tuple2");
    let string = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let t1 = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: tuple2,
            index: 1,
        },
        Nullability::NotNull,
    );
    let with_postponed = applied_ty(
        db.db(),
        list,
        &[TypeArg::Invariant(applied_ty(
            db.db(),
            tuple2,
            &[
                TypeArg::Invariant(string),
                TypeArg::Invariant(postponed_ty(db.db(), 7)),
            ],
        ))],
    );
    let with_type_param = applied_ty(
        db.db(),
        list,
        &[TypeArg::Invariant(applied_ty(
            db.db(),
            tuple2,
            &[TypeArg::Invariant(string), TypeArg::Invariant(t1)],
        ))],
    );
    assert!(
        chk.is_subtype(with_postponed, with_type_param),
        "a nested Postponed marker must not manufacture a mismatch against \
         the candidate's own still-unsolved type parameter"
    );
}

#[test]
fn nested_concrete_mismatch_in_an_invariant_type_arg_is_still_rejected() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let list = make_type_id(db.db(), "", "ListX");
    let tuple2 = make_type_id(db.db(), "", "Tuple2");
    let string = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let integer = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "Integer"), &[]);
    let nested = |snd| {
        applied_ty(
            db.db(),
            list,
            &[TypeArg::Invariant(applied_ty(
                db.db(),
                tuple2,
                &[TypeArg::Invariant(string), TypeArg::Invariant(snd)],
            ))],
        )
    };
    assert!(
        !chk.is_subtype(nested(integer), nested(string)),
        "ListX<Tuple2<String, Integer>> must still be incompatible with \
         ListX<Tuple2<String, String>> — invariant generics require the same \
         type, and the recursion must not weaken that"
    );
}

// ── Edge cases ────────────────────────────────────────────────────────

#[test]
fn not_subtype_primitive_vs_applied() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    assert!(!chk.is_subtype(int_ty(db.db()), s));
    assert!(!chk.is_subtype(s, int_ty(db.db())));
}

#[test]
fn not_subtype_unit_vs_applied() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    assert!(!chk.is_subtype(unit_ty(db.db()), s));
}

#[test]
fn not_subtype_unit_vs_primitive() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(!chk.is_subtype(unit_ty(db.db()), int_ty(db.db())));
}

#[test]
fn cycle_does_not_infinite_loop() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    // Self-check via identity (Rule 1) short-circuits before recursion
    assert!(chk.is_subtype(int_ty(db.db()), int_ty(db.db())));
}

#[test]
fn never_nullable_is_subtype_of_nullable_reference() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = nullable_ty(
        applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]),
        db.db(),
    );
    assert!(chk.is_subtype(never_nullable(db.db()), s));
}

/// JLS 4.10.4: two unrelated final classes that share two interfaces, one of
/// them generic, have the intersection of those two as their lub, the shape
/// of `lub(Integer, String)` with its `Serializable` and `Comparable`.
#[test]
fn jls_lub_of_unrelated_classes_is_the_intersection_of_shared_interfaces() {
    let mut db = new_db();
    db.add_java("interface Ser {}");
    db.add_java("interface Cmp<T> {}");
    db.add_java("final class I implements Ser, Cmp<I> {}");
    db.add_java("final class S implements Ser, Cmp<S> {}");
    db.seal_workspace();
    let index = workspace_type_index(db.db());
    let id = |name: &str| index.lookup("", name).first().copied().unwrap();
    let (i, s, ser, cmp) = (id("I"), id("S"), id("Ser"), id("Cmp"));
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let lub = chk.jls_lub(&[applied_ty(db.db(), i, &[]), applied_ty(db.db(), s, &[])]);
    let ser_ty = applied_ty(db.db(), ser, &[]);
    let inner = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([
            applied_ty(db.db(), cmp, &[TypeArg::Star]),
            ser_ty,
        ])),
        Nullability::NotNull,
    );
    let expected = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([
            applied_ty(db.db(), cmp, &[TypeArg::Covariant(inner)]),
            ser_ty,
        ])),
        Nullability::NotNull,
    );
    assert_eq!(lub, expected, "{lub:?}");
}

/// The Java declarations of the permutation tests below: `Integer`, `Long`
/// and `Short` under one `Number`, and generic lists of them.
fn number_lists(db: &mut TestDb) {
    db.add_java("interface Ser {}");
    db.add_java("abstract class Num implements Ser {}");
    db.add_java("interface Cmp<T> {}");
    db.add_java("final class Int extends Num implements Cmp<Int> {}");
    db.add_java("final class Lng extends Num implements Cmp<Lng> {}");
    db.add_java("final class Sht extends Num implements Cmp<Sht> {}");
    db.add_java("interface Lst<E> {}");
    db.seal_workspace();
}

/// Every ordering of `types`.
fn permutations<T: Copy>(types: &[T]) -> Vec<Vec<T>> {
    if types.len() <= 1 {
        return vec![types.to_vec()];
    }
    let mut out = Vec::new();
    for i in 0..types.len() {
        let mut rest = types.to_vec();
        let head = rest.remove(i);
        for mut tail in permutations(&rest) {
            tail.insert(0, head);
            out.push(tail);
        }
    }
    out
}

/// ADR-0703: the lub of a set gives one result for every order of its
/// operands, for three and for four operands.
#[test]
fn jls_lub_gives_one_result_for_every_order_of_its_operands() {
    let mut db = new_db();
    number_lists(&mut db);
    let index = workspace_type_index(db.db());
    let id = |name: &str| index.lookup("", name).first().copied().unwrap();
    let class = |name: &str| applied_ty(db.db(), id(name), &[]);
    let list_of = |name: &str| applied_ty(db.db(), id("Lst"), &[TypeArg::Invariant(class(name))]);
    let lists = [
        list_of("Int"),
        list_of("Lng"),
        list_of("Num"),
        list_of("Sht"),
    ];
    let expected = applied_ty(db.db(), id("Lst"), &[TypeArg::Covariant(class("Num"))]);
    for operands in [&lists[..3], &lists[..]] {
        for order in permutations(operands) {
            let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
            assert_eq!(chk.jls_lub(&order), expected, "order {order:?}");
        }
    }
    let classes = [class("Int"), class("Lng"), class("Sht"), class("Num")];
    for operands in [&classes[..3], &classes[..]] {
        let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
        let first = chk.jls_lub(operands);
        for order in permutations(operands) {
            let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
            assert_eq!(chk.jls_lub(&order), first, "order {order:?}");
        }
    }
}

/// ADR-0703: the memo on the lub keys on the operand set, so one checker
/// asked for the same set in another order, or with a repeat, finds the
/// entry the first order made and gives the result a fresh checker computes.
#[test]
fn jls_lub_memo_keys_on_the_operand_set() {
    let mut db = new_db();
    number_lists(&mut db);
    let index = workspace_type_index(db.db());
    let id = |name: &str| index.lookup("", name).first().copied().unwrap();
    let class = |name: &str| applied_ty(db.db(), id(name), &[]);
    let list_of = |name: &str| applied_ty(db.db(), id("Lst"), &[TypeArg::Invariant(class(name))]);
    let (int, lng) = (list_of("Int"), list_of("Lng"));
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let first = chk.jls_lub(&[int, lng]);
    let reversed = chk.jls_lub(&[lng, int, lng]);
    assert_eq!(reversed, first);
    assert_eq!(chk.lub_memo.len(), 1, "{:?}", chk.lub_memo);
    let mut fresh = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert_eq!(fresh.jls_lub(&[lng, int]), first);
}

/// ADR-0703: an argument that contains the others is the merged argument,
/// as javac's merge keeps it, and two arguments whose lub is an intersection
/// give `? extends` that intersection rather than `?`.
#[test]
fn jls_lub_keeps_a_containing_argument_and_an_intersection_bound() {
    let mut db = new_db();
    number_lists(&mut db);
    let index = workspace_type_index(db.db());
    let id = |name: &str| index.lookup("", name).first().copied().unwrap();
    let class = |name: &str| applied_ty(db.db(), id(name), &[]);
    let lst = |arg| applied_ty(db.db(), id("Lst"), &[arg]);
    let wide = lst(TypeArg::Covariant(class("Num")));
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert_eq!(
        chk.jls_lub(&[lst(TypeArg::Invariant(class("Int"))), wide]),
        wide
    );
    let cmp_int = applied_ty(db.db(), id("Cmp"), &[TypeArg::Invariant(class("Int"))]);
    let cmp_lng = applied_ty(db.db(), id("Cmp"), &[TypeArg::Invariant(class("Lng"))]);
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let merged = chk.jls_lub(&[cmp_int, cmp_lng]);
    let TypeKind::Applied { args, .. } = merged.kind(db.db()) else {
        panic!("expected a parameterization of Cmp, got {merged:?}");
    };
    assert!(
        matches!(&args[..], [TypeArg::Covariant(bound)]
            if matches!(bound.kind(db.db()), TypeKind::Intersection(_))),
        "{merged:?}"
    );
}
