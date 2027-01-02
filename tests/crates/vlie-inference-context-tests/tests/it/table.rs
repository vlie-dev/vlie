// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The inference variable table: sets of equal variables, the type a set
//! equals, and the default of what nothing decides.

use vlie_declaration_index::ClassViewKey;
use vlie_inference_context::table::InferenceTable;
use vlie_salsa::{Db, TestDb};
use vlie_type_model::{InferTy, InferenceVarId, PrimitiveType, Type, TypeKind};
use vlie_type_views::kotlin_view::builtin;

/// A table that reads literals as a Kotlin file does.
fn kotlin_table<'db>() -> InferenceTable<'db> {
    InferenceTable::new(ClassViewKey::POOL)
}

fn primitive(db: &dyn Db, of: PrimitiveType) -> InferTy<'_> {
    InferTy::Resolved(Type::new_primitive(db, of))
}

/// `N` fresh variables of `table`.
fn fresh<'db, const N: usize>(table: &mut InferenceTable<'db>) -> [InferTy<'db>; N] {
    std::array::from_fn(|_| table.fresh_var())
}

/// Unifies each pair of `vars` in turn, which must succeed.
fn unite<'db>(
    table: &mut InferenceTable<'db>,
    db: &'db dyn Db,
    vars: &[InferTy<'db>],
    pairs: &[(usize, usize)],
) {
    for &(a, b) in pairs {
        assert!(
            table.unify(db, vars[a].clone(), vars[b].clone()),
            "{a} and {b}"
        );
    }
}

/// A variable that no table here allocates.
fn foreign<'db>() -> InferTy<'db> {
    InferTy::Var(InferenceVarId::new(100))
}

#[test]
fn fresh_variables_are_distinct_and_stand_for_themselves() {
    let mut table = kotlin_table();
    let vars: [_; 3] = fresh(&mut table);
    for (index, var) in (0..).zip(&vars) {
        assert_eq!(*var, InferTy::Var(InferenceVarId::new(index)));
        assert_eq!(table.shallow_resolve(var.clone()), *var);
    }
}

#[test]
fn of_two_single_variables_the_first_represents_both() {
    let db = TestDb::new();
    let mut table = kotlin_table();
    let [a, b] = fresh(&mut table);
    assert!(table.unify(db.db(), a.clone(), b.clone()));
    assert_eq!(table.shallow_resolve(b), a);
    assert_eq!(table.shallow_resolve(a.clone()), a);
}

#[test]
fn a_set_of_higher_rank_keeps_its_representative() {
    let db = TestDb::new();
    let mut table = kotlin_table();
    let vars: [_; 3] = fresh(&mut table);
    unite(&mut table, db.db(), &vars, &[(0, 1), (2, 0)]);
    assert_eq!(table.shallow_resolve(vars[2].clone()), vars[0]);
}

#[test]
fn only_a_union_of_equal_ranks_raises_the_rank() {
    let db = TestDb::new();
    // (unions, the representative of 0 afterwards)
    let cases: [(&[(usize, usize)], usize); 2] = [
        // {0..3} has rank 2, so {4, 5} of rank 1 goes below it.
        (&[(0, 1), (2, 3), (0, 2), (4, 5), (4, 0)], 0),
        // {0, 1, 2} stays at rank 1, so {4, 5} ties with it and comes first.
        (&[(0, 1), (0, 2), (4, 5), (4, 0)], 4),
    ];
    for (pairs, representative) in cases {
        let mut table = kotlin_table();
        let vars: [_; 6] = fresh(&mut table);
        unite(&mut table, db.db(), &vars, pairs);
        assert_eq!(
            table.shallow_resolve(vars[0].clone()),
            vars[representative],
            "{pairs:?}"
        );
    }
}

#[test]
fn every_member_of_a_deep_tree_reaches_the_representative() {
    let db = TestDb::new();
    let mut table = kotlin_table();
    let vars: [_; 16] = fresh(&mut table);
    for width in [1, 2, 4, 8] {
        for start in (0..16).step_by(2 * width) {
            unite(&mut table, db.db(), &vars, &[(start, start + width)]);
        }
    }
    // 15 stands four links below 0 at first, fewer after the first search.
    for _ in 0..3 {
        assert_eq!(table.shallow_resolve(vars[15].clone()), vars[0]);
    }
    let long = Type::new_primitive(db.db(), PrimitiveType::Long);
    assert!(table.unify(db.db(), vars[15].clone(), InferTy::Resolved(long)));
    for (index, var) in vars.iter().enumerate() {
        assert_eq!(table.peek_resolved(var, db.db()), Some(long), "{index}");
    }
}

/// Generated unions against a model that labels each variable with its set.
#[test]
fn two_variables_share_a_representative_exactly_when_their_sets_were_united() {
    const COUNT: usize = 24;
    let db = TestDb::new();
    for seed in 1_u64..=20 {
        let mut state = seed;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            usize::try_from(state >> 33).expect("31 bits") % COUNT
        };
        let mut table = kotlin_table();
        let vars: [_; COUNT] = fresh(&mut table);
        let mut labels: [usize; COUNT] = std::array::from_fn(|index| index);
        for _ in 0..COUNT {
            let (a, b) = (next(), next());
            unite(&mut table, db.db(), &vars, &[(a, b)]);
            let (kept, gone) = (labels[a], labels[b]);
            for label in &mut labels {
                if *label == gone {
                    *label = kept;
                }
            }
            for x in 0..COUNT {
                for y in 0..COUNT {
                    let same = table.shallow_resolve(vars[x].clone())
                        == table.shallow_resolve(vars[y].clone());
                    assert_eq!(same, labels[x] == labels[y], "seed {seed}: {x} and {y}");
                }
            }
        }
    }
}

#[test]
fn a_variable_unified_with_itself_stays_unconstrained() {
    let db = TestDb::new();
    let mut table = kotlin_table();
    let [a, b] = fresh(&mut table);
    for (left, right) in [(&a, &a), (&a, &b), (&b, &a)] {
        assert!(table.unify(db.db(), left.clone(), right.clone()));
    }
    assert!(table.is_wholly_unconstrained(&b));
}

#[test]
fn a_type_met_before_or_after_the_union_belongs_to_the_whole_set() {
    let db = TestDb::new();
    let int = primitive(db.db(), PrimitiveType::Int);
    for (order, type_first) in [("type first", true), ("union first", false)] {
        for known in [0, 1] {
            let mut table = kotlin_table();
            let vars: [_; 2] = fresh(&mut table);
            if !type_first {
                unite(&mut table, db.db(), &vars, &[(0, 1)]);
            }
            assert!(table.unify(db.db(), int.clone(), vars[known].clone()));
            if type_first {
                unite(&mut table, db.db(), &vars, &[(0, 1)]);
            }
            for var in &vars {
                assert_eq!(
                    table.shallow_resolve(var.clone()),
                    int,
                    "{order}, {known} known: {var:?}"
                );
                assert!(!table.is_wholly_unconstrained(var), "{order}");
            }
        }
    }
}

#[test]
fn a_contradiction_keeps_the_type_known_first() {
    let db = TestDb::new();
    let mut table = kotlin_table();
    let [a, b] = fresh(&mut table);
    let int = primitive(db.db(), PrimitiveType::Int);
    let boolean = primitive(db.db(), PrimitiveType::Boolean);
    assert!(table.unify(db.db(), a.clone(), int.clone()));
    assert!(table.unify(db.db(), b.clone(), boolean.clone()));
    assert!(!table.unify(db.db(), a.clone(), boolean.clone()));
    assert!(!table.unify(db.db(), a.clone(), b.clone()));
    assert_eq!(table.shallow_resolve(a), int);
    assert_eq!(table.shallow_resolve(b), boolean);
}

#[test]
fn nullability_belongs_to_the_type_a_variable_equals() {
    let db = TestDb::new();
    let mut table = kotlin_table();
    let var = table.fresh_var();
    let null = InferTy::Resolved(Type::null_type(db.db()));
    let never = InferTy::Resolved(Type::new_never(
        db.db(),
        vlie_type_model::Nullability::NotNull,
    ));
    assert!(table.unify(db.db(), var.clone(), null.clone()));
    assert_eq!(table.shallow_resolve(var.clone()), null);
    assert!(!table.unify(db.db(), var, never));
}

/// An unallocated variable index cannot be unified, even with itself.
#[test]
fn an_unallocated_variable_unifies_with_nothing() {
    let db = TestDb::new();
    let mut table = kotlin_table();
    let own = table.fresh_var();
    let int = primitive(db.db(), PrimitiveType::Int);
    for (a, b) in [
        (foreign(), foreign()),
        (foreign(), own.clone()),
        (own.clone(), foreign()),
        (foreign(), int.clone()),
        (int, foreign()),
    ] {
        assert!(!table.unify(db.db(), a.clone(), b.clone()), "{a:?} {b:?}");
    }
    assert!(table.is_wholly_unconstrained(&own));
    assert_eq!(table.shallow_resolve(foreign()), foreign());
    assert_eq!(table.peek_resolved(&foreign(), db.db()), None);
    assert!(
        table
            .resolve_completely(foreign(), None, db.db())
            .has_error(db.db())
    );
}

#[test]
fn a_literal_unifies_with_the_types_of_its_numeric_family() {
    let db = TestDb::new();
    let integral = [
        PrimitiveType::Byte,
        PrimitiveType::Short,
        PrimitiveType::Int,
        PrimitiveType::Long,
        PrimitiveType::Char,
    ];
    let floating = [PrimitiveType::Float, PrimitiveType::Double];
    let all = integral
        .iter()
        .chain(&floating)
        .chain(&[PrimitiveType::Boolean]);
    for &of in all {
        for (literal, family) in [
            (InferTy::IntLiteral, &integral[..]),
            (InferTy::LongLiteral, &integral[..]),
            (InferTy::FloatLiteral, &floating[..]),
            (InferTy::DoubleLiteral, &floating[..]),
        ] {
            let fits = family.contains(&of);
            let class = InferTy::Resolved(builtin(db.db(), ClassViewKey::POOL, of.kotlin_name()));
            for ty in [primitive(db.db(), of), class] {
                let mut table = kotlin_table();
                assert_eq!(
                    table.unify(db.db(), literal.clone(), ty.clone()),
                    fits,
                    "{literal:?} with {of:?}"
                );
                assert_eq!(
                    table.unify(db.db(), ty, literal.clone()),
                    fits,
                    "{of:?} with {literal:?}"
                );
            }
        }
    }
}

#[test]
fn two_literals_unify_only_when_they_are_of_one_kind() {
    let db = TestDb::new();
    let literals = [
        InferTy::IntLiteral,
        InferTy::LongLiteral,
        InferTy::FloatLiteral,
        InferTy::DoubleLiteral,
    ];
    for a in &literals {
        for b in &literals {
            assert_eq!(
                kotlin_table().unify(db.db(), a.clone(), b.clone()),
                a == b,
                "{a:?} {b:?}"
            );
        }
    }
}

#[test]
fn only_a_variable_nothing_is_known_of_is_wholly_unconstrained() {
    let db = TestDb::new();
    let mut table = kotlin_table();
    let [free, united, literal] = fresh(&mut table);
    assert!(table.unify(db.db(), free.clone(), united.clone()));
    assert!(table.unify(db.db(), literal.clone(), InferTy::IntLiteral));
    for (ty, expected) in [
        (free, true),
        (united, true),
        (literal, false),
        (InferTy::IntLiteral, false),
        (InferTy::Resolved(Type::new_error(db.db())), false),
    ] {
        assert_eq!(table.is_wholly_unconstrained(&ty), expected, "{ty:?}");
    }
}

/// A literal is a class to Kotlin, `kotlin.Int`, and a primitive to Java.
#[test]
fn a_literal_defaults_to_the_type_its_suffix_implies_to_the_reader() {
    let (db, file) = crate::support::java("class A {}");
    let java = ClassViewKey::of_file(db.db(), file.file_id(db.db()));
    for (literal, of) in [
        (InferTy::IntLiteral, PrimitiveType::Int),
        (InferTy::LongLiteral, PrimitiveType::Long),
        (InferTy::FloatLiteral, PrimitiveType::Float),
        (InferTy::DoubleLiteral, PrimitiveType::Double),
    ] {
        let class = builtin(db.db(), ClassViewKey::POOL, of.kotlin_name());
        assert!(matches!(class.kind(db.db()), TypeKind::Applied { .. }));
        for (view, expected) in [
            (ClassViewKey::POOL, class),
            (java, Type::new_primitive(db.db(), of)),
        ] {
            let mut table = InferenceTable::new(view);
            let var = table.fresh_var();
            assert!(table.unify(db.db(), var.clone(), literal.clone()));
            for ty in [&literal, &var] {
                assert_eq!(
                    table.peek_resolved(ty, db.db()),
                    Some(expected),
                    "{literal:?}"
                );
                assert_eq!(
                    table.resolve_completely(ty.clone(), None, db.db()),
                    expected,
                    "{literal:?}"
                );
            }
        }
    }
}

#[test]
fn an_unsolved_variable_has_no_type_to_peek_at_and_ends_as_the_error_type() {
    let db = TestDb::new();
    let mut table = kotlin_table();
    let [a, b] = fresh(&mut table);
    let int = primitive(db.db(), PrimitiveType::Int);
    assert!(table.unify(db.db(), a.clone(), b.clone()));
    for var in [a, b] {
        assert_eq!(table.peek_resolved(&var, db.db()), None);
        // What is expected of it decides nothing either.
        assert_eq!(
            table.resolve_completely(var, Some(&int), db.db()),
            Type::new_error(db.db())
        );
    }
}

/// JLS 5.2: only an unsuffixed literal takes the type expected of it, and
/// only one of its own numeric family.
#[test]
fn an_unsuffixed_literal_takes_an_expected_type_of_its_family() {
    let db = TestDb::new();
    let view = ClassViewKey::POOL;
    let class = |of: PrimitiveType| builtin(db.db(), view, of.kotlin_name());
    let int = class(PrimitiveType::Int);
    let double = class(PrimitiveType::Double);
    for (literal, expected, result) in [
        (InferTy::IntLiteral, PrimitiveType::Byte, None),
        (InferTy::IntLiteral, PrimitiveType::Short, None),
        (InferTy::IntLiteral, PrimitiveType::Char, None),
        (InferTy::IntLiteral, PrimitiveType::Long, None),
        (InferTy::IntLiteral, PrimitiveType::Double, Some(int)),
        (InferTy::IntLiteral, PrimitiveType::Boolean, Some(int)),
        (InferTy::DoubleLiteral, PrimitiveType::Float, None),
        (InferTy::DoubleLiteral, PrimitiveType::Int, Some(double)),
        (
            InferTy::LongLiteral,
            PrimitiveType::Int,
            Some(class(PrimitiveType::Long)),
        ),
        (
            InferTy::FloatLiteral,
            PrimitiveType::Double,
            Some(class(PrimitiveType::Float)),
        ),
    ] {
        let expected_ty = Type::new_primitive(db.db(), expected);
        let result = result.unwrap_or(expected_ty);
        let mut table = kotlin_table();
        let var = table.fresh_var();
        assert!(table.unify(db.db(), var.clone(), InferTy::Resolved(expected_ty)));
        // Written as a type, or through a variable that equals it.
        for target in [InferTy::Resolved(expected_ty), var] {
            assert_eq!(
                table.resolve_completely(literal.clone(), Some(&target), db.db()),
                result,
                "{literal:?} for {expected:?}"
            );
        }
    }
}

#[test]
fn what_is_expected_changes_no_resolved_type_and_helps_no_literal_while_open() {
    let db = TestDb::new();
    let mut table = kotlin_table();
    let open = table.fresh_var();
    let boolean = Type::new_primitive(db.db(), PrimitiveType::Boolean);
    let int = primitive(db.db(), PrimitiveType::Int);
    assert_eq!(
        table.resolve_completely(InferTy::Resolved(boolean), Some(&int), db.db()),
        boolean
    );
    for target in [open, InferTy::LongLiteral] {
        assert_eq!(
            table.resolve_completely(InferTy::IntLiteral, Some(&target), db.db()),
            builtin(db.db(), ClassViewKey::POOL, "Int"),
            "{target:?}"
        );
    }
}

#[test]
fn variable_indexes_address_the_table_that_receives_them() {
    let db = TestDb::new();
    let mut first = kotlin_table();
    let mut second = kotlin_table();
    let a = first.fresh_var();
    let b = second.fresh_var();
    assert_eq!(a, b);
    let int = primitive(db.db(), PrimitiveType::Int);
    assert!(first.unify(db.db(), a.clone(), int.clone()));
    assert_eq!(first.shallow_resolve(a), int);
    assert!(second.unify(db.db(), b.clone(), b.clone()));
    assert!(second.is_wholly_unconstrained(&b));
}
