// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::ClassViewKey;
use vlie_test_mocks::TestDb;
use vlie_type_model::{CaptureSite, InferVarFlavour, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_inference_constraints::{
    CompletionMode, Constraint, ForkPoint, InferencePolicy, InferenceSession, KotlinCompletionMode,
    Rel,
};
use vlie_inference_constraints_kotlin::KotlinPolicy;

fn applied<'db>(
    db: &'db dyn vlie_salsa::Db,
    base: vlie_salsa::TypeId<'db>,
    args: Vec<TypeArg<'db>>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into_boxed_slice(),
            outer: None,
        },
        Nullability::NotNull,
    )
}

fn captured<'db>(
    db: &'db dyn vlie_salsa::Db,
    owner: vlie_salsa::TypeId<'db>,
    index: u16,
    upper: Type<'db>,
    lower: Option<Type<'db>>,
    nullability: Nullability,
    arg_slot: u16,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Captured {
            owner,
            index,
            upper,
            lower,
            site: CaptureSite::Argument(arg_slot),
            siblings: Box::default(),
        },
        nullability,
    )
}

fn any_nullable<'db>(db: &'db dyn vlie_salsa::Db, view: ClassViewKey<'db>) -> Type<'db> {
    Type::new(
        db,
        vlie_type_views::kotlin_view::builtin(db, view, "Any")
            .kind(db)
            .clone(),
        Nullability::Nullable,
    )
}

/// Captured types approximate to their supertype in covariant positions:
/// top-level lower bound, nullable capture, covariant `Producer<T>`,
/// use-site `Box<out T>`, function return, and `TypeKind::Array` element.
#[test]
fn captured_type_approximates_in_covariant_positions() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "open class Animal
         class Dog : Animal()
         class Box<T>
         class Producer<out T>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let lookup = |name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let animal = applied(db, lookup("Animal"), vec![]);
    let animal_nullable = Type::new(db, animal.kind(db).clone(), Nullability::Nullable);
    let any_n = any_nullable(db, view);
    let box_id = lookup("Box");
    let producer_id = lookup("Producer");
    let unit = Type::new_unit(db);

    let cap_animal = captured(db, box_id, 0, animal, None, Nullability::NotNull, 0);
    let cap_animal_nullable = captured(db, box_id, 0, animal, None, Nullability::Nullable, 1);
    let cap_any = captured(db, box_id, 0, any_n, None, Nullability::NotNull, 2);

    let cases = [
        (
            cap_animal,
            animal,
            "top-level Captured(out Animal) -> Animal",
        ),
        (
            cap_animal_nullable,
            animal_nullable,
            "nullable Captured(out Animal)? -> Animal?",
        ),
        (cap_any, any_n, "top-level Captured(*) -> Any?"),
        (
            applied(db, producer_id, vec![TypeArg::Invariant(cap_animal)]),
            applied(db, producer_id, vec![TypeArg::Invariant(animal)]),
            "Producer<Captured(out Animal)> -> Producer<Animal>",
        ),
        (
            applied(db, box_id, vec![TypeArg::Covariant(cap_animal)]),
            applied(db, box_id, vec![TypeArg::Covariant(animal)]),
            "Box<out Captured(out Animal)> -> Box<out Animal>",
        ),
        (
            Type::new(db, TypeKind::Array(cap_animal), Nullability::NotNull),
            Type::new(db, TypeKind::Array(animal), Nullability::NotNull),
            "Array(Captured(out Animal)) -> Array(Animal)",
        ),
        (
            Type::new(
                db,
                TypeKind::Function {
                    receiver: None,
                    params: Box::new([unit]),
                    ret: cap_animal,
                    suspend: false,
                },
                Nullability::NotNull,
            ),
            Type::new(
                db,
                TypeKind::Function {
                    receiver: None,
                    params: Box::new([unit]),
                    ret: animal,
                    suspend: false,
                },
                Nullability::NotNull,
            ),
            "(Unit) -> Captured(out Animal) -> (Unit) -> Animal",
        ),
    ];

    for (lower_ty, expected, label) in cases {
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let t = sess.new_var(InferVarFlavour::Invocation);
        sess.set_return_type(sess.var_type(db, t));
        sess.push_bound(t, Bound::lower(lower_ty, BoundSource::Argument(0)));
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(!sess.inconsistent, "{label}");
        assert_eq!(
            sess.var(t).and_then(|v| v.instantiation),
            Some(expected),
            "{label}"
        );
    }
}

/// Captured types approximate to their subtype in contravariant positions:
/// contravariant-only `Consumer<T>`, nullable bottom without lower bound
/// (`Nothing?`), `Consumer<Captured(in Dog)>`, function receiver and parameter
/// positions, use-site `in Nothing` widening to `*`, and `Array` in `ToSubtype`.
#[test]
fn captured_type_approximates_in_contravariant_positions() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "open class Animal
         class Dog : Animal()
         class Box<T>
         class Consumer<in T>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let lookup = |name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let animal = applied(db, lookup("Animal"), vec![]);
    let dog = applied(db, lookup("Dog"), vec![]);
    let any_n = any_nullable(db, view);
    let nothing = Type::new_never(db, Nullability::NotNull);
    let nothing_nullable = Type::new_never(db, Nullability::Nullable);
    let box_id = lookup("Box");
    let consumer_id = lookup("Consumer");
    let unit = Type::new_unit(db);

    let cap_in_dog = captured(db, box_id, 0, any_n, Some(dog), Nullability::NotNull, 0);
    let cap_out_animal = captured(db, box_id, 0, animal, None, Nullability::NotNull, 1);
    let cap_out_animal_nullable = captured(db, box_id, 0, animal, None, Nullability::Nullable, 2);

    // Contravariant-only return variable (`Consumer<T>`): upper bounds solve
    // with `ToSubtype`.
    for (upper_ty, expected, label) in [
        (cap_in_dog, dog, "Consumer<T> upper Captured(in Dog) -> Dog"),
        (
            cap_out_animal,
            nothing,
            "Consumer<T> upper Captured(out Animal) -> Nothing",
        ),
        (
            cap_out_animal_nullable,
            nothing_nullable,
            "Consumer<T> upper Captured(out Animal)? -> Nothing?",
        ),
        (
            Type::new(db, TypeKind::Array(cap_in_dog), Nullability::NotNull),
            Type::new(db, TypeKind::Array(dog), Nullability::NotNull),
            "Consumer<T> upper Array(Captured(in Dog)) -> Array(Dog)",
        ),
    ] {
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let t = sess.new_var(InferVarFlavour::Invocation);
        sess.set_return_type(applied(
            db,
            consumer_id,
            vec![TypeArg::Invariant(sess.var_type(db, t))],
        ));
        sess.push_bound(t, Bound::upper(upper_ty, BoundSource::Argument(0)));
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(!sess.inconsistent, "{label}");
        assert_eq!(
            sess.var(t).and_then(|v| v.instantiation),
            Some(expected),
            "{label}"
        );
    }

    // Supertype approximation flips polarity inside declared `in`, use-site
    // `in` (widening `in Nothing` to `*`), function receiver, and function
    // parameters.
    let flip_cases = [
        (
            applied(db, consumer_id, vec![TypeArg::Invariant(cap_in_dog)]),
            applied(db, consumer_id, vec![TypeArg::Invariant(dog)]),
            "Consumer<Captured(in Dog)> -> Consumer<Dog>",
        ),
        (
            applied(db, box_id, vec![TypeArg::Contravariant(cap_out_animal)]),
            applied(db, box_id, vec![TypeArg::Star]),
            "Box<in Captured(out Animal)> widens in Nothing to Box<*>",
        ),
        (
            Type::new(
                db,
                TypeKind::Function {
                    receiver: Some(cap_in_dog),
                    params: Box::new([]),
                    ret: unit,
                    suspend: false,
                },
                Nullability::NotNull,
            ),
            Type::new(
                db,
                TypeKind::Function {
                    receiver: Some(dog),
                    params: Box::new([]),
                    ret: unit,
                    suspend: false,
                },
                Nullability::NotNull,
            ),
            "Captured(in Dog).() -> Unit -> Dog.() -> Unit",
        ),
        (
            Type::new(
                db,
                TypeKind::Function {
                    receiver: None,
                    params: Box::new([cap_in_dog]),
                    ret: unit,
                    suspend: false,
                },
                Nullability::NotNull,
            ),
            Type::new(
                db,
                TypeKind::Function {
                    receiver: None,
                    params: Box::new([dog]),
                    ret: unit,
                    suspend: false,
                },
                Nullability::NotNull,
            ),
            "(Captured(in Dog)) -> Unit -> (Dog) -> Unit",
        ),
        (
            Type::new(
                db,
                TypeKind::Function {
                    receiver: None,
                    params: Box::new([cap_out_animal]),
                    ret: unit,
                    suspend: false,
                },
                Nullability::NotNull,
            ),
            Type::new(
                db,
                TypeKind::Function {
                    receiver: None,
                    params: Box::new([nothing]),
                    ret: unit,
                    suspend: false,
                },
                Nullability::NotNull,
            ),
            "(Captured(out Animal)) -> Unit -> (Nothing) -> Unit",
        ),
    ];

    for (lower_ty, expected, label) in flip_cases {
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let t = sess.new_var(InferVarFlavour::Invocation);
        sess.set_return_type(sess.var_type(db, t));
        sess.push_bound(t, Bound::lower(lower_ty, BoundSource::Argument(0)));
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(!sess.inconsistent, "{label}");
        assert_eq!(
            sess.var(t).and_then(|v| v.instantiation),
            Some(expected),
            "{label}"
        );
    }

    // Upper-bound-only `Consumer<Captured(out Animal)>`: subtype approximation
    // flips direction to supertype inside declared `in`, yielding `Consumer<Animal>`.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(
        t,
        Bound::upper(
            applied(db, consumer_id, vec![TypeArg::Invariant(cap_out_animal)]),
            BoundSource::Argument(0),
        ),
    );
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(
        sess.var(t).and_then(|v| v.instantiation),
        Some(applied(db, consumer_id, vec![TypeArg::Invariant(animal)]))
    );
}

/// Captured types in invariant type-argument positions project to use-site
/// `out`/`in` projections or `*` when approximating to supertype, collapse to
/// `Nothing` when approximating to subtype, and widen nested contravariant
/// `Key<in Box<Captured(out Dog)>>` to `Key<*>`.
#[test]
fn captured_type_approximates_in_invariant_positions() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "open class Animal
         class Dog : Animal()
         class Box<T>
         class Key<K>
         class Consumer<in T>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let lookup = |name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let animal = applied(db, lookup("Animal"), vec![]);
    let dog = applied(db, lookup("Dog"), vec![]);
    let any_n = any_nullable(db, view);
    let nothing = Type::new_never(db, Nullability::NotNull);
    let box_id = lookup("Box");
    let key_id = lookup("Key");
    let consumer_id = lookup("Consumer");

    let cap_out_dog = captured(db, box_id, 0, dog, None, Nullability::NotNull, 0);
    let cap_star = captured(db, box_id, 0, any_n, None, Nullability::NotNull, 1);
    let cap_in_animal = captured(db, box_id, 0, any_n, Some(animal), Nullability::NotNull, 2);

    let supertype_cases = [
        (
            applied(db, box_id, vec![TypeArg::Invariant(cap_out_dog)]),
            applied(db, box_id, vec![TypeArg::Covariant(dog)]),
            "Box<Captured(out Dog)> -> Box<out Dog>",
        ),
        (
            applied(db, box_id, vec![TypeArg::Invariant(cap_star)]),
            applied(db, box_id, vec![TypeArg::Star]),
            "Box<Captured(*)> -> Box<*>",
        ),
        (
            applied(db, box_id, vec![TypeArg::Invariant(cap_in_animal)]),
            applied(db, box_id, vec![TypeArg::Contravariant(animal)]),
            "Box<Captured(in Animal)> -> Box<in Animal>",
        ),
        (
            applied(
                db,
                box_id,
                vec![TypeArg::Invariant(applied(
                    db,
                    box_id,
                    vec![TypeArg::Invariant(cap_out_dog)],
                ))],
            ),
            applied(
                db,
                box_id,
                vec![TypeArg::Covariant(applied(
                    db,
                    box_id,
                    vec![TypeArg::Covariant(dog)],
                ))],
            ),
            "Box<Box<Captured(out Dog)>> -> Box<out Box<out Dog>>",
        ),
        (
            applied(
                db,
                box_id,
                vec![TypeArg::Invariant(applied(
                    db,
                    box_id,
                    vec![TypeArg::Invariant(cap_in_animal)],
                ))],
            ),
            applied(
                db,
                box_id,
                vec![TypeArg::Covariant(applied(
                    db,
                    box_id,
                    vec![TypeArg::Contravariant(animal)],
                ))],
            ),
            "Box<Box<Captured(in Animal)>> -> Box<out Box<in Animal>>",
        ),
        (
            applied(
                db,
                key_id,
                vec![TypeArg::Contravariant(applied(
                    db,
                    box_id,
                    vec![TypeArg::Invariant(cap_out_dog)],
                ))],
            ),
            applied(db, key_id, vec![TypeArg::Star]),
            "Key<in Box<Captured(out Dog)>> -> Key<*>",
        ),
    ];

    for (lower_ty, expected, label) in supertype_cases {
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let t = sess.new_var(InferVarFlavour::Invocation);
        sess.set_return_type(sess.var_type(db, t));
        sess.push_bound(t, Bound::lower(lower_ty, BoundSource::Argument(0)));
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(!sess.inconsistent, "{label}");
        assert_eq!(
            sess.var(t).and_then(|v| v.instantiation),
            Some(expected),
            "{label}"
        );
    }

    // Subtype approximation of `Box<Captured(out Dog)>` collapses to `Nothing`.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.set_return_type(applied(
        db,
        consumer_id,
        vec![TypeArg::Invariant(sess.var_type(db, t))],
    ));
    sess.push_bound(
        t,
        Bound::upper(
            applied(db, box_id, vec![TypeArg::Invariant(cap_out_dog)]),
            BoundSource::Argument(0),
        ),
    );
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(sess.var(t).and_then(|v| v.instantiation), Some(nothing));
}

/// Approximation keeps the captured type whenever approximating it would
/// contradict a direct bound, a cross-variable constraint (open or fixed),
/// or every branch of a pending fork point.
#[test]
fn captured_type_is_kept_when_approximation_contradicts_a_bound() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "open class Animal
         class Cat : Animal()
         class Box<T>
         interface Self<S : Self<S>>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let lookup = |name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let animal = applied(db, lookup("Animal"), vec![]);
    let cat = applied(db, lookup("Cat"), vec![]);
    let box_id = lookup("Box");
    let self_id = lookup("Self");
    let cap_animal = captured(db, box_id, 0, animal, None, Nullability::NotNull, 0);
    let box_cap = applied(db, box_id, vec![TypeArg::Invariant(cap_animal)]);

    // 1. Equality bound `α = CAP` through a full solve keeps `CAP` because
    //    `Animal = CAP` contradicts the equality.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(t, Bound::upper(animal, BoundSource::DeclaredBound));
    sess.push_bound(t, Bound::equal(cap_animal, BoundSource::Argument(0)));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(sess.var(t).and_then(|v| v.instantiation), Some(cap_animal));

    // 2. Direct upper/lower bound contradiction: `CAP <: T <: CAP` keeps `CAP`
    //    because `Animal <: CAP` fails.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(t, Bound::lower(cap_animal, BoundSource::Argument(0)));
    sess.push_bound(t, Bound::upper(cap_animal, BoundSource::Argument(1)));
    sess.incorporate(db, &KotlinPolicy);
    let var = sess.var(t).expect("var exists");
    assert_eq!(
        KotlinPolicy.approximate(db, &sess, var, cap_animal),
        cap_animal
    );

    // 3. F-bounded recursive capture `CAP <: Self<CAP>` with declared bound
    //    `α <: Self<α>`: approximating `CAP` to `Self<*>` would violate
    //    `Self<*> <: Self<Self<*>>`, so `CAP` is kept and the solve stays clean.
    let self_placeholder = Type::capture_self_placeholder(db, self_id, 0);
    let cap_self = captured(
        db,
        self_id,
        0,
        applied(db, self_id, vec![TypeArg::Invariant(self_placeholder)]),
        None,
        Nullability::NotNull,
        0,
    );
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    let self_t = applied(db, self_id, vec![TypeArg::Invariant(sess.var_type(db, t))]);
    sess.push_bound(t, Bound::upper(self_t, BoundSource::DeclaredBound));
    sess.push_bound(t, Bound::lower(cap_self, BoundSource::Argument(0)));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(
        !sess.inconsistent,
        "keeping recursive capture must satisfy F-bound without contradiction"
    );
    assert_eq!(sess.var(t).and_then(|v| v.instantiation), Some(cap_self));

    // 4. Cross-variable contradiction: `U` is already fixed to `Box<CAP>` with
    //    `U = Box<T>` (referencing `T`); approximating `T` from `CAP` to `Animal`
    //    would break `Box<CAP> = Box<Animal>`, so `CAP` is kept.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let u = sess.new_var(InferVarFlavour::Invocation);
    let t = sess.new_var(InferVarFlavour::Invocation);
    let box_t = applied(db, box_id, vec![TypeArg::Invariant(sess.var_type(db, t))]);
    sess.push_bound(u, Bound::equal(box_t, BoundSource::Argument(0)));
    sess.fix(db, &KotlinPolicy, u, box_cap);
    sess.push_bound(t, Bound::lower(cap_animal, BoundSource::Argument(1)));
    sess.incorporate(db, &KotlinPolicy);
    let var = sess.var(t).expect("var exists");
    assert_eq!(
        KotlinPolicy.approximate(db, &sess, var, cap_animal),
        cap_animal,
        "cross-variable constraint through fixed variable U must keep CAP"
    );

    // 3. Fork-point contradiction: pending fork has two branches
    //    (`T = Box<CAP>` or `T = Cat`). Approximating `T` from `Box<CAP>` to
    //    `Box<out Animal>` breaks BOTH branches, whereas `Box<CAP>` satisfies
    //    branch 1. `check_fork_satisfiability` inside the trial must detect
    //    this and keep `Box<CAP>`.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    let t_ty = sess.var_type(db, t);
    sess.push_bound(t, Bound::lower(box_cap, BoundSource::Argument(0)));
    sess.incorporate(db, &KotlinPolicy);
    sess.push_fork_for_test(ForkPoint {
        origin: Constraint {
            lhs: t_ty,
            rhs: box_cap,
            rel: Rel::Subtype,
            source: BoundSource::Argument(1),
        },
        branches: vec![
            Constraint {
                lhs: t_ty,
                rhs: box_cap,
                rel: Rel::Equal,
                source: BoundSource::Argument(1),
            },
            Constraint {
                lhs: t_ty,
                rhs: cat,
                rel: Rel::Equal,
                source: BoundSource::Argument(1),
            },
        ],
    });
    let var = sess.var(t).expect("var exists");
    assert_eq!(
        KotlinPolicy.approximate(db, &sess, var, box_cap),
        box_cap,
        "fork-point contradiction in trial must keep original Box<CAP>"
    );
}

#[test]
fn captured_type_gold_fixture_verdicts_match_source() {
    let fixtures = [
        (
            "tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_star-projected-receiver-satisfies-bound.kt",
            true,
        ),
        (
            "tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_captured-type-violates-bound.kt",
            false,
        ),
        (
            "tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_joined-captured-arguments-distinct.kt",
            false,
        ),
    ];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let pins = vlie_fixtures::ReferencePins::load(&root).expect("pins");
    let mut stale = Vec::new();
    for (rel, expected_accepts) in fixtures {
        let bytes = std::fs::read(root.join(rel)).expect("fixture exists");
        let text = std::str::from_utf8(&bytes).expect("utf-8 fixture");
        let header = |key: &str| {
            text.lines()
                .filter_map(vlie_fixtures::fixture_header_line)
                .find_map(|(k, value)| (k == key).then_some(value))
        };
        let level = header("language-version").map(|v| v.parse().expect("valid version"));
        let line = header("verdict").expect("verdict header line");
        let verdict = vlie_fixtures::Verdict::parse(line).expect("valid verdict");
        assert_eq!(verdict.accepts, expected_accepts, "{rel}");
        let compiler = vlie_fixtures::FixtureCompiler::Kotlinc(level);
        if let Some(reason) = pins.stale_verdict(compiler, &verdict, &bytes) {
            stale.push(format!("{rel}: {reason}"));
        }
    }
    assert!(stale.is_empty(), "{}", stale.join("\n"));
}
