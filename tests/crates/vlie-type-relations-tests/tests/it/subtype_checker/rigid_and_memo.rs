// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn check_assignable_expands_alias_checks_receiver_arity_and_rejects_suspend_sam() {
    let mut db = new_db();
    let (file, kt_file) = db.add_kotlin(
        "fun interface Action0 { fun run() }\n\
         fun interface Action1 { fun run(x: Int) }\n\
         fun interface SuspendAction0 { suspend fun run() }\n\
         typealias Act1Alias = Action1\n\
         typealias ExtFnAlias = Int.() -> Unit",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let lookup = |name: &str| {
        workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let action0 = applied_ty(db, lookup("Action0"), &[]);
    let action1 = applied_ty(db, lookup("Action1"), &[]);
    let suspend_action0 = applied_ty(db, lookup("SuspendAction0"), &[]);
    let kt_int = value_type(db, view, PrimitiveType::Int);
    let kt_unit = unit_type(db, view);

    let ext_fn = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(kt_int),
            params: Box::new([]),
            ret: kt_unit,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let suspend_fn0 = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: kt_unit,
            suspend: true,
        },
        Nullability::NotNull,
    );
    let imports = file_import_map(db, file);
    let resolve =
        |name: &str| resolve_type_ref_impl(db, &imports, &TypeRef::named([], Name::new(name)));
    let alias_action1 = resolve("Act1Alias");
    let alias_ext_fn = resolve("ExtFnAlias");
    assert_eq!(alias_action1, action1);
    assert_eq!(alias_ext_fn, ext_fn);
    let mut chk = SubtypeChecker::new(db, view).with_sam_rule(SamRule::Kotlin);
    assert!(!chk.is_assignable(ext_fn, action0));
    assert!(chk.is_assignable(ext_fn, action1));
    assert!(chk.is_assignable(alias_ext_fn, alias_action1));
    assert!(!chk.is_assignable(suspend_fn0, action0));
    assert!(chk.is_assignable(suspend_fn0, suspend_action0));

    assert!(is_kotlin_function_type(db, alias_ext_fn));
    assert!(!is_kotlin_function_type(db, alias_action1));
}

#[test]
fn strict_rejects_raw_enclosing_type_against_parameterized_outer() {
    let mut db = new_db();
    let (_, java_file) = db.add_java("class Outer<T> { class Inner {} }");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let outer_id = TypeId::new(
        db,
        DeclOrigin::Source(java_file),
        FqName::from_segments("", &["Outer"]),
    );
    let inner_id = TypeId::new(
        db,
        DeclOrigin::Source(java_file),
        FqName::from_segments("", &["Outer", "Inner"]),
    );
    let string = applied_ty(db, make_type_id(db, "java.lang", "String"), &[]);
    let param_outer = applied_ty(db, outer_id, &[TypeArg::Invariant(string)]);
    let raw_outer = applied_ty(db, outer_id, &[]);
    let inner_no_outer = applied_ty(db, inner_id, &[]);
    let inner_param_outer = applied_with_outer(db, inner_id, &[], param_outer);
    let inner_raw_outer = applied_with_outer(db, inner_id, &[], raw_outer);

    let mut strict = SubtypeChecker::new(db, view).strict();
    assert!(!strict.is_subtype(inner_no_outer, inner_param_outer));
    assert!(strict.is_subtype(inner_no_outer, inner_raw_outer));
    let mut lenient = SubtypeChecker::new(db, view);
    assert!(lenient.is_subtype(inner_no_outer, inner_param_outer));
}

#[test]
fn invariant_arg_compatible_is_symmetric_and_type_param_bounds_preserve_args_and_nullability() {
    let mut db = new_db();
    let (_, kt_file) = db.add_kotlin(
        "open class Animal\n\
         class Dog : Animal()\n\
         class Box<T>\n\
         class Cov<out T>\n\
         class Bounded<T : Box<Dog>, U : Animal?>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let lookup = |name: &str| {
        workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let animal = applied_ty(db, lookup("Animal"), &[]);
    let animal_nullable = nullable_ty(animal, db);
    let dog = applied_ty(db, lookup("Dog"), &[]);
    let box_id = lookup("Box");
    let cov_id = lookup("Cov");
    let bounded_id = lookup("Bounded");

    let mut chk = SubtypeChecker::new(db, view);
    let cov_dog = applied_ty(db, cov_id, &[TypeArg::Invariant(dog)]);
    let cov_animal = applied_ty(db, cov_id, &[TypeArg::Invariant(animal)]);
    assert!(chk.is_subtype(cov_dog, cov_animal));
    let box_cov_dog = applied_ty(db, box_id, &[TypeArg::Invariant(cov_dog)]);
    let box_cov_animal = applied_ty(db, box_id, &[TypeArg::Invariant(cov_animal)]);
    assert!(!chk.is_subtype(box_cov_dog, box_cov_animal));
    assert!(!chk.is_subtype(box_cov_animal, box_cov_dog));

    let t_param = Type::new(
        db,
        TypeKind::TypeParam {
            owner: bounded_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let box_dog = applied_ty(db, box_id, &[TypeArg::Invariant(dog)]);
    let box_animal = applied_ty(db, box_id, &[TypeArg::Invariant(animal)]);
    assert!(chk.is_subtype(t_param, box_dog));
    assert!(!chk.is_subtype(t_param, box_animal));

    let u_param = Type::new(
        db,
        TypeKind::TypeParam {
            owner: bounded_id,
            index: 1,
        },
        Nullability::NotNull,
    );
    assert!(chk.is_subtype(u_param, animal_nullable));
    assert!(!chk.is_subtype(u_param, animal));
}

#[test]
fn definitely_non_null_kotlin_type_param_satisfies_non_null_bound() {
    let mut db = new_db();
    let (_, kt_file) = db.add_kotlin(
        "interface Named\n\
         class Holder<T : Named?, U : T>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let lookup = |name: &str| {
        workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let named = applied_ty(db, lookup("Named"), &[]);
    let holder_id = lookup("Holder");
    let t_param = Type::new(
        db,
        TypeKind::TypeParam {
            owner: holder_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let u_param = Type::new(
        db,
        TypeKind::TypeParam {
            owner: holder_id,
            index: 1,
        },
        Nullability::NotNull,
    );
    let t_dnn = non_null(db, view, t_param);
    let u_dnn = non_null(db, view, u_param);

    let mut chk = SubtypeChecker::new(db, view);
    assert!(!chk.is_subtype(t_param, named));
    assert!(chk.is_subtype(t_dnn, named));
    assert!(!chk.is_subtype(u_param, named));
    assert!(chk.is_subtype(u_dnn, named));
}

fn count_invariant_memo_misses<R>(f: impl FnOnce() -> R) -> (R, usize) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tracing::span::{Attributes, Id, Record};
    use tracing::{Event, Metadata, Subscriber};

    struct MissCounter(Arc<AtomicUsize>);

    impl Subscriber for MissCounter {
        fn enabled(&self, metadata: &Metadata<'_>) -> bool {
            metadata.target() == "vlie_type_relations::subtype"
        }
        fn new_span(&self, _span: &Attributes<'_>) -> Id {
            Id::from_u64(1)
        }
        fn record(&self, _span: &Id, _values: &Record<'_>) {}
        fn record_follows_from(&self, _span: &Id, _follows: &Id) {}
        fn event(&self, event: &Event<'_>) {
            if event.metadata().target() == "vlie_type_relations::subtype" {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
        fn enter(&self, _span: &Id) {}
        fn exit(&self, _span: &Id) {}
    }

    let counter = Arc::new(AtomicUsize::new(0));
    let sub = MissCounter(Arc::clone(&counter));
    let out = tracing::subscriber::with_default(sub, f);
    (out, counter.load(Ordering::Relaxed))
}

#[test]
fn deeply_nested_invariant_generics_stay_linear_via_memoization() {
    // 2-parameter diamond `Pair<prev, prev>` at depth 25 has 2^25 distinct
    // structural paths; memoization keeps total invariant-arg evaluations
    // strictly linear in depth (<= 26 misses across both directions, vs 2^25
    // unmemoized or > 300 if keys were recomputed quadratically).
    let mut db = new_db();
    let (_, java_file) = db.add_java("class Pair<A, B> {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let pair_id = TypeId::new(
        db,
        DeclOrigin::Source(java_file),
        FqName::from_segments("", &["Pair"]),
    );
    let string_id = make_type_id(db, "java.lang", "String");
    let mut a = Type::new(
        db,
        TypeKind::Applied {
            base: string_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let mut b = Type::new(
        db,
        TypeKind::Applied {
            base: string_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    );
    for _ in 0..25 {
        a = applied_ty(db, pair_id, &[TypeArg::Invariant(a), TypeArg::Invariant(a)]);
        b = applied_ty(db, pair_id, &[TypeArg::Invariant(b), TypeArg::Invariant(b)]);
    }
    assert_ne!(a, b);

    let mut chk = SubtypeChecker::new(db, view);
    let ((ab, ba), misses) =
        count_invariant_memo_misses(|| (chk.is_subtype(a, b), chk.is_subtype(b, a)));
    assert!(ab);
    assert!(ba);
    assert!(
        misses <= 26,
        "expected linear invariant_arg_compatible work at depth 25 (<= 26 misses), got {misses}"
    );
    assert!(
        chk.invariant_memo.len() <= 32,
        "expected linear invariant memo population at depth 25, got {} entries",
        chk.invariant_memo.len()
    );
}

#[test]
fn saturated_memo_stays_linear_on_fresh_deep_invariant_generics() {
    // After saturating both memos, a fresh depth-45 diamond `Pair<prev, prev>`
    // (2^45 ~= 3.5e13 paths without memoization) clears once and evaluates
    // strictly linearly (<= 46 misses across both directions).
    let mut db = new_db();
    let (_, java_file) = db.add_java("class Pair<A, B> {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let pair_id = TypeId::new(
        db,
        DeclOrigin::Source(java_file),
        FqName::from_segments("", &["Pair"]),
    );

    let mut chk = SubtypeChecker::new(db, view);

    let dummies: Vec<Type<'_>> = (0..65)
        .map(|i| applied_ty(db, make_type_id(db, "p", &format!("D{i}")), &[]))
        .collect();
    'saturate: for (i, &lhs_dummy) in dummies.iter().enumerate() {
        for &rhs_dummy in &dummies[i + 1..] {
            if chk.subtype_memo.len() >= MAX_SUBTYPE_MEMO
                && chk.invariant_memo.len() >= MAX_SUBTYPE_MEMO
            {
                break 'saturate;
            }
            let lhs = applied_ty(
                db,
                pair_id,
                &[TypeArg::Invariant(lhs_dummy), TypeArg::Invariant(lhs_dummy)],
            );
            let rhs = applied_ty(
                db,
                pair_id,
                &[TypeArg::Invariant(rhs_dummy), TypeArg::Invariant(rhs_dummy)],
            );
            assert!(!chk.is_subtype(lhs, rhs));
        }
    }
    assert_eq!(chk.subtype_memo.len(), MAX_SUBTYPE_MEMO);
    assert_eq!(chk.invariant_memo.len(), MAX_SUBTYPE_MEMO);

    let string_id = make_type_id(db, "java.lang", "String");
    let mut a = Type::new(
        db,
        TypeKind::Applied {
            base: string_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let mut b = Type::new(
        db,
        TypeKind::Applied {
            base: string_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    );
    for _ in 0..45 {
        a = applied_ty(db, pair_id, &[TypeArg::Invariant(a), TypeArg::Invariant(a)]);
        b = applied_ty(db, pair_id, &[TypeArg::Invariant(b), TypeArg::Invariant(b)]);
    }
    assert_ne!(a, b);

    let ((ab, ba), misses) =
        count_invariant_memo_misses(|| (chk.is_subtype(a, b), chk.is_subtype(b, a)));
    assert!(ab);
    assert!(ba);
    assert!(
        misses <= 46,
        "expected linear invariant_arg_compatible work at depth 45 after saturation (<= 46 misses), got {misses}"
    );
    assert!(
        chk.invariant_memo.len() <= 64,
        "expected cleared invariant memo to hold only linear depth-45 entries, got {}",
        chk.invariant_memo.len()
    );
    assert!(chk.subtype_memo.len() <= MAX_SUBTYPE_MEMO);
    assert!(chk.invariant_memo.len() <= MAX_SUBTYPE_MEMO);
}

// ── New focused tests for SubtypeChecker and helpers ──────────────────

/// Regression test for `outers_compatible` with `SubtypeChecker::strict` on a
/// subclass extending a raw outer (`class Outer<T> { class Inner {} }
/// class RawSub extends Outer.Inner {}`): non-strict accepts
/// `RawSub <: Outer<String>.Inner`, while strict rejects it.
#[test]
fn outers_compatible_strict_rejects_subclass_extending_raw_outer() {
    let mut db = new_db();
    db.add_java("package java.lang; public class String {} public class Integer {}");
    let (_, java_file) = db.add_java(
        "class Outer<T> { class Inner {} }\n\
         class RawSub extends Outer.Inner {}\n\
         class ParamSub extends Outer<String>.Inner {}",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let source_id = |segs: &[&str]| {
        TypeId::new(
            db,
            DeclOrigin::Source(java_file),
            FqName::from_segments("", segs),
        )
    };
    let outer_id = source_id(&["Outer"]);
    let inner_id = source_id(&["Outer", "Inner"]);
    let raw_sub = applied_ty(db, source_id(&["RawSub"]), &[]);
    let param_sub = applied_ty(db, source_id(&["ParamSub"]), &[]);

    let string = applied_ty(
        db,
        resolve_type_id_in_view(db, view, "java.lang", "String").unwrap(),
        &[],
    );
    let integer = applied_ty(
        db,
        resolve_type_id_in_view(db, view, "java.lang", "Integer").unwrap(),
        &[],
    );

    let outer_string = applied_ty(db, outer_id, &[TypeArg::Invariant(string)]);
    let outer_integer = applied_ty(db, outer_id, &[TypeArg::Invariant(integer)]);
    let outer_raw = applied_ty(db, outer_id, &[]);

    let inner_of_string = applied_with_outer(db, inner_id, &[], outer_string);
    let inner_of_integer = applied_with_outer(db, inner_id, &[], outer_integer);
    let inner_of_raw = applied_with_outer(db, inner_id, &[], outer_raw);
    let inner_no_outer = applied_ty(db, inner_id, &[]);

    let mut lenient = SubtypeChecker::new(db, view);
    let mut strict = SubtypeChecker::new(db, view).strict();

    // Non-strict accepts unchecked conversion `RawSub <: Outer<String>.Inner`,
    // whereas strict rejects it.
    assert!(
        lenient.is_subtype(raw_sub, inner_of_string),
        "lenient checker must accept RawSub <: Outer<String>.Inner"
    );
    assert!(
        !strict.is_subtype(raw_sub, inner_of_string),
        "strict checker must reject RawSub <: Outer<String>.Inner"
    );

    // Both strict and lenient accept `RawSub <: Outer.Inner` (raw or erased outer).
    assert!(lenient.is_subtype(raw_sub, inner_of_raw));
    assert!(strict.is_subtype(raw_sub, inner_of_raw));
    assert!(lenient.is_subtype(raw_sub, inner_no_outer));
    assert!(strict.is_subtype(raw_sub, inner_no_outer));

    // A subclass extending the parameterized outer matches its exact outer in
    // both modes, and rejects a mismatched outer in both modes.
    assert!(lenient.is_subtype(param_sub, inner_of_string));
    assert!(strict.is_subtype(param_sub, inner_of_string));
    assert!(!lenient.is_subtype(param_sub, inner_of_integer));
    assert!(!strict.is_subtype(param_sub, inner_of_integer));
    assert!(lenient.is_subtype(param_sub, inner_of_raw));
    assert!(strict.is_subtype(param_sub, inner_of_raw));
    assert!(lenient.is_subtype(param_sub, inner_no_outer));
    assert!(strict.is_subtype(param_sub, inner_no_outer));

    // Same-base inner class with mismatched outer nullability still matches
    // because an enclosing qualifier carries no nullness of its own.
    let inner_of_nullable_outer =
        applied_with_outer(db, inner_id, &[], nullable_ty(outer_string, db));
    assert!(strict.is_subtype(inner_of_string, inner_of_nullable_outer));
    assert!(strict.is_subtype(inner_of_nullable_outer, inner_of_string));
    assert!(!strict.is_subtype(inner_of_string, inner_of_integer));
}

/// Migrated from `restored/kotlin_view.rs`: Kotlin modeled builtins carry
/// their full hierarchy (`kotlin.Int <: kotlin.Number <: kotlin.Any`,
/// `Comparable`, `CharSequence`, unsigned classes) without a stdlib jar.
#[test]
fn kotlin_modeled_builtins_subtype_hierarchy_without_stdlib() {
    let (db, _) = TestDb::single_kotlin("fun f() = 1");
    let db = db.db();
    let view = ClassViewKey::POOL;
    let number = builtin(db, view, "Number");
    let any = builtin(db, view, "Any");
    let char_seq = builtin(db, view, "CharSequence");
    let comparable_id = kotlin_builtin_type_id(db, "Comparable").unwrap();
    let mut checker = SubtypeChecker::new(db, view);

    for primitive in PrimitiveType::ALL {
        let name = primitive.kotlin_name();
        assert!(resolve_type_id_in_view(db, view, "kotlin", name).is_none());
        let expected = kotlin_builtin_type_id(db, name).unwrap();
        assert_eq!(expected.origin(db), DeclOrigin::Error);
        let jvm = Type::new_primitive(db, primitive);
        let read = canonicalize_type_in_view(db, view, jvm);
        assert!(matches!(
            read.kind(db),
            TypeKind::Applied { base, args, .. } if *base == expected && args.is_empty()
        ));
        assert_eq!(primitive_of_kotlin_class(db, read), Some(primitive));
        assert!(checker.is_subtype(read, any), "{name} <: Any");

        let is_number = matches!(
            primitive,
            PrimitiveType::Byte
                | PrimitiveType::Short
                | PrimitiveType::Int
                | PrimitiveType::Long
                | PrimitiveType::Float
                | PrimitiveType::Double
        );
        assert_eq!(
            checker.is_subtype(read, number),
            is_number,
            "{name} <: Number"
        );
        let comp_self = applied_ty(db, comparable_id, &[TypeArg::Invariant(read)]);
        assert!(
            checker.is_subtype(read, comp_self),
            "{name} <: Comparable<{name}>"
        );
    }

    assert!(checker.is_subtype(number, any));
    assert!(!checker.is_subtype(any, number));

    // Unsigned builtins are subtypes of `Any` and `Comparable<Self>`, not `Number`.
    for unsigned_name in ["UByte", "UShort", "UInt", "ULong"] {
        let u = builtin(db, view, unsigned_name);
        let comp_u = applied_ty(db, comparable_id, &[TypeArg::Invariant(u)]);
        assert!(checker.is_subtype(u, any), "{unsigned_name} <: Any");
        assert!(!checker.is_subtype(u, number), "{unsigned_name} </: Number");
        assert!(
            checker.is_subtype(u, comp_u),
            "{unsigned_name} <: Comparable<{unsigned_name}>"
        );
    }

    // String is a CharSequence and Comparable<String>.
    let kt_string = builtin(db, view, "String");
    let comp_string = applied_ty(db, comparable_id, &[TypeArg::Invariant(kt_string)]);
    assert!(checker.is_subtype(kt_string, char_seq));
    assert!(checker.is_subtype(kt_string, comp_string));
    assert!(!checker.is_subtype(char_seq, kt_string));
}

#[test]
fn promote_by_declared_variance_covers_all_combinations() {
    let db = new_db();
    let db = db.db();
    let s = applied_ty(db, make_type_id(db, "java.lang", "String"), &[]);
    let inv = TypeArg::Invariant(s);
    let cov = TypeArg::Covariant(s);
    let contra = TypeArg::Contravariant(s);
    let star = TypeArg::Star;

    // Only bare `Invariant` arguments are promoted under Covariant / Contravariant.
    assert_eq!(promote_by_declared_variance(None, &inv), inv);
    assert_eq!(promote_by_declared_variance(None, &cov), cov);
    assert_eq!(promote_by_declared_variance(None, &contra), contra);
    assert_eq!(promote_by_declared_variance(None, &star), star);

    assert_eq!(
        promote_by_declared_variance(Some(Variance::Invariant), &inv),
        inv
    );
    assert_eq!(
        promote_by_declared_variance(Some(Variance::Invariant), &cov),
        cov
    );
    assert_eq!(
        promote_by_declared_variance(Some(Variance::Invariant), &contra),
        contra
    );
    assert_eq!(
        promote_by_declared_variance(Some(Variance::Invariant), &star),
        star
    );

    assert_eq!(
        promote_by_declared_variance(Some(Variance::Covariant), &inv),
        cov
    );
    assert_eq!(
        promote_by_declared_variance(Some(Variance::Covariant), &cov),
        cov
    );
    assert_eq!(
        promote_by_declared_variance(Some(Variance::Covariant), &contra),
        contra
    );
    assert_eq!(
        promote_by_declared_variance(Some(Variance::Covariant), &star),
        star
    );

    assert_eq!(
        promote_by_declared_variance(Some(Variance::Contravariant), &inv),
        contra
    );
    assert_eq!(
        promote_by_declared_variance(Some(Variance::Contravariant), &cov),
        cov
    );
    assert_eq!(
        promote_by_declared_variance(Some(Variance::Contravariant), &contra),
        contra
    );
    assert_eq!(
        promote_by_declared_variance(Some(Variance::Contravariant), &star),
        star
    );
}

#[test]
fn variance_owner_prefers_kotlin_mapped_side_on_jvm_and_supertype_otherwise() {
    let db = new_db();
    let db = db.db();
    let kt_list = kotlin_builtin_type_id(db, "List").unwrap();
    let kt_mutable = kotlin_builtin_type_id(db, "MutableList").unwrap();
    let java_list = make_type_id(db, "java.util", "List");
    let kt_map = kotlin_builtin_type_id(db, "Map").unwrap();
    let java_map = make_type_id(db, "java.util", "Map");

    // Same base always returns that base.
    assert_eq!(
        variance_owner(db, TargetPlatform::Jvm, kt_list, kt_list),
        kt_list
    );
    assert_eq!(
        variance_owner(db, TargetPlatform::Jvm, java_list, java_list),
        java_list
    );

    // When supertype is a Kotlin mapped class, supertype governs.
    assert_eq!(
        variance_owner(db, TargetPlatform::Jvm, java_list, kt_list),
        kt_list
    );
    assert_eq!(
        variance_owner(db, TargetPlatform::Jvm, kt_mutable, kt_list),
        kt_list
    );
    assert_eq!(
        variance_owner(db, TargetPlatform::Jvm, java_map, kt_map),
        kt_map
    );

    // When supertype is the JVM class (not a Kotlin mapped type), subtype governs
    // so Kotlin `List<out E>` retains covariance against `java.util.List<E>`.
    assert_eq!(
        variance_owner(db, TargetPlatform::Jvm, kt_list, java_list),
        kt_list
    );
    assert_eq!(
        variance_owner(db, TargetPlatform::Jvm, kt_map, java_map),
        kt_map
    );

    // On Android (uses_jvm() == true), the same JVM mapping rules apply.
    assert_eq!(
        variance_owner(db, TargetPlatform::Android, kt_list, java_list),
        kt_list
    );
    assert_eq!(
        variance_owner(db, TargetPlatform::Android, java_list, kt_list),
        kt_list
    );

    // On non-JVM platforms (Common, Js, Native), `is_kotlin_mapped_type` is false,
    // so any distinct `(sub, sup)` picks `sub`.
    for platform in [
        TargetPlatform::Common,
        TargetPlatform::Js,
        TargetPlatform::Native,
    ] {
        assert_eq!(variance_owner(db, platform, kt_list, kt_list), kt_list);
        assert_eq!(variance_owner(db, platform, kt_list, java_list), kt_list);
        assert_eq!(variance_owner(db, platform, java_list, kt_list), java_list);
    }
}
