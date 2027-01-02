// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferVarFlavour, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_constraints::BoundKind::{Equal, Lower, Upper};
use vlie_inference_constraints::constraints::*;
use vlie_inference_constraints::{
    BoundSource, CompletionMode, Constraint, InferencePolicy, InferenceSession, Rel,
};
use vlie_inference_constraints_java::JavaPolicy;
use vlie_inference_constraints_kotlin::KotlinPolicy;

/// Declares Kotlin classes with each declaration-site variance, and a
/// Java class whose parameter is invariant; [`class`] finds them by name.
fn variance_classes(db: &mut TestDb) {
    db.add_kotlin(
        "open class Animal
         class Cat : Animal()
         class Dog : Animal()
         class Producer<out T>(val value: T)
         class Consumer<in T> { fun take(value: T) {} }
         class Box<T>(val value: T)",
    );
    db.add_java("class Cell<T> {}");
    db.seal_workspace();
}

/// The workspace class `name` in the default package.
fn class<'db>(db: &'db dyn Db, name: &str) -> TypeId<'db> {
    vlie_declaration_index::workspace_type_index(db)
        .lookup("", name)
        .first()
        .copied()
        .expect("the class is declared in the workspace")
}

fn generic_of<'db>(db: &'db dyn Db, base: TypeId<'db>, arg: TypeArg<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([arg]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// The bounds one constraint between two parameterizations of `class`
/// reduces to, the variable's on `var_on_left`'s side and `arg` on the
/// other, under `policy`.
fn reduce_pair<'db>(
    db: &'db dyn Db,
    policy: &dyn InferencePolicy<'db>,
    class: TypeId<'db>,
    arg: Type<'db>,
    var_on_left: bool,
    rel: Rel,
) -> Vec<(vlie_inference_constraints::BoundKind, Type<'db>)> {
    reduce_against(
        db,
        policy,
        (class, class, TypeArg::Invariant(arg)),
        var_on_left,
        rel,
    )
}

/// The bounds `var_class<α>` against `arg_class<arg>` reduces to, the
/// variable's side on the left when `var_on_left`, under `policy`.
fn reduce_against<'db>(
    db: &'db dyn Db,
    policy: &dyn InferencePolicy<'db>,
    (var_class, arg_class, arg): (TypeId<'db>, TypeId<'db>, TypeArg<'db>),
    var_on_left: bool,
    rel: Rel,
) -> Vec<(vlie_inference_constraints::BoundKind, Type<'db>)> {
    let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
    let a = sess.new_var(InferVarFlavour::Invocation);
    let (var_side, arg_side) = (
        generic_of(db, var_class, TypeArg::Invariant(sess.var_type(db, a))),
        generic_of(db, arg_class, arg),
    );
    let (lhs, rhs) = if var_on_left {
        (var_side, arg_side)
    } else {
        (arg_side, var_side)
    };
    let mut out = vlie_inference_constraints::Reduced::default();
    assert!(policy.reduce(
        db,
        &sess,
        Constraint {
            lhs,
            rhs,
            rel,
            source: BoundSource::Argument(0),
        },
        &mut out,
    ));
    assert!(out.bounds.iter().all(|(id, _)| *id == a), "{out:?}");
    out.bounds
        .into_iter()
        .map(|(_, b)| (b.kind, b.ty))
        .collect()
}

#[test]
fn a_bare_argument_at_a_declared_out_position_reduces_by_subtyping() {
    // `class Producer<out T>`: `Producer<Cat> <: Producer<α>` holds for
    // every `α` above `Cat`, so it records `Cat <: α`, not `α = Cat`.
    let mut db = TestDb::new();
    variance_classes(&mut db);
    let db = db.db();
    let (producer, cat) = (class(db, "Producer"), raw(db, class(db, "Cat")));
    assert_eq!(
        reduce_pair(db, &KotlinPolicy, producer, cat, false, Rel::Subtype),
        [(Lower, cat)]
    );
    assert_eq!(
        reduce_pair(db, &KotlinPolicy, producer, cat, true, Rel::Subtype),
        [(Upper, cat)]
    );
}

#[test]
fn a_bare_argument_at_a_declared_in_position_reduces_by_supertyping() {
    // `class Consumer<in T>`: `Consumer<Animal> <: Consumer<α>` holds for
    // every `α` below `Animal`, so it records `α <: Animal`.
    let mut db = TestDb::new();
    variance_classes(&mut db);
    let db = db.db();
    let (consumer, animal) = (class(db, "Consumer"), raw(db, class(db, "Animal")));
    assert_eq!(
        reduce_pair(db, &KotlinPolicy, consumer, animal, false, Rel::Subtype),
        [(Upper, animal)]
    );
    assert_eq!(
        reduce_pair(db, &KotlinPolicy, consumer, animal, true, Rel::Subtype),
        [(Lower, animal)]
    );
}

#[test]
fn a_bare_argument_stays_an_equality_under_equality_or_an_invariant_parameter() {
    // Declared variance relaxes only subtyping: `Producer<Cat> =
    // Producer<α>` still pins `α = Cat`, and an invariant Kotlin `Box<T>`
    // or Java `Cell<T>` keeps JLS 18.2.3's `α = Cat` under subtyping.
    let mut db = TestDb::new();
    variance_classes(&mut db);
    let db = db.db();
    let cat = raw(db, class(db, "Cat"));
    for name in ["Producer", "Consumer"] {
        assert_eq!(
            reduce_pair(db, &KotlinPolicy, class(db, name), cat, false, Rel::Equal),
            [(Equal, cat)],
            "{name}"
        );
    }
    assert_eq!(
        reduce_pair(
            db,
            &KotlinPolicy,
            class(db, "Box"),
            cat,
            false,
            Rel::Subtype
        ),
        [(Equal, cat)]
    );
    assert_eq!(
        reduce_pair(db, &JavaPolicy, class(db, "Cell"), cat, false, Rel::Subtype),
        [(Equal, cat)]
    );
}

#[test]
fn java_reduces_a_kotlin_declared_variance_argument_to_an_equality() {
    // Java has no declaration-site variance: javac reads `Producer<out T>`
    // and `Consumer<in T>` as invariant, so a Java call over them keeps
    // JLS 18.2.3's `α = Cat` under subtyping.
    let mut db = TestDb::new();
    variance_classes(&mut db);
    let db = db.db();
    let cat = raw(db, class(db, "Cat"));
    for name in ["Producer", "Consumer"] {
        for var_on_left in [false, true] {
            assert_eq!(
                reduce_pair(
                    db,
                    &JavaPolicy,
                    class(db, name),
                    cat,
                    var_on_left,
                    Rel::Subtype
                ),
                [(Equal, cat)],
                "{name}, variable on the left: {var_on_left}"
            );
        }
    }
}

#[test]
fn a_use_site_or_star_projection_meets_a_promoted_parameter_as_written() {
    // `Producer<out Cat>` is the same type as `Producer<Cat>` under
    // `out T`, so it also gives `Cat <: α`. Under Kotlin's star-projection
    // rule for a covariant parameter `Producer<out T>`, `Producer<*>` projects
    // to `Producer<out Any?>` (giving `Any? <: α`), whereas an invariant
    // `Box<*>` against `Box<α>` needs capture and records nothing.
    let mut db = TestDb::new();
    variance_classes(&mut db);
    let db = db.db();
    let (producer, box_ty, cat) = (
        class(db, "Producer"),
        class(db, "Box"),
        raw(db, class(db, "Cat")),
    );
    let any_nullable = vlie_type_views::kotlin_view::kotlin_class(
        db,
        vlie_declaration_index::ClassViewKey::POOL,
        "Any",
        Box::new([]),
    )
    .expect("kotlin.Any")
    .or_null(db);
    assert_eq!(
        reduce_against(
            db,
            &KotlinPolicy,
            (producer, producer, TypeArg::Covariant(cat)),
            false,
            Rel::Subtype
        ),
        [(Lower, cat)]
    );
    assert_eq!(
        reduce_against(
            db,
            &KotlinPolicy,
            (producer, producer, TypeArg::Star),
            false,
            Rel::Subtype
        ),
        [(Lower, any_nullable)]
    );
    assert_eq!(
        reduce_against(
            db,
            &KotlinPolicy,
            (box_ty, box_ty, TypeArg::Star),
            false,
            Rel::Subtype
        ),
        []
    );
}

#[test]
fn star_projection_on_multi_bound_and_sibling_dependent_covariant_params() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "interface A\n\
         interface B\n\
         class Wrap<out X>\n\
         class Multi<out T> where T : A, T : B\n\
         class Dep<out K, out V : Wrap<K>>\n\
         class Key",
    );
    db.seal_workspace();
    let db = db.db();
    let view = vlie_declaration_index::ClassViewKey::POOL;
    let a = raw(db, class(db, "A"));
    let b = raw(db, class(db, "B"));
    let key = raw(db, class(db, "Key"));
    let wrap = class(db, "Wrap");
    let multi = class(db, "Multi");
    let dep = class(db, "Dep");

    let multi_bounds = reduce_against(
        db,
        &KotlinPolicy,
        (multi, multi, TypeArg::Star),
        false,
        Rel::Subtype,
    );
    assert_eq!(multi_bounds.len(), 1);
    assert_eq!(multi_bounds[0].0, Lower);
    match multi_bounds[0].1.kind(db) {
        TypeKind::Intersection(parts) => {
            assert!(parts.contains(&a) && parts.contains(&b), "got {parts:?}");
        }
        other => panic!("expected intersection A & B, got {other:?}"),
    }

    let mut session = InferenceSession::new(view);
    let ak = session.new_var(InferVarFlavour::Invocation);
    let av = session.new_var(InferVarFlavour::Invocation);
    let lhs = Type::new(
        db,
        TypeKind::Applied {
            base: dep,
            args: Box::new([TypeArg::Invariant(key), TypeArg::Star]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let rhs = Type::new(
        db,
        TypeKind::Applied {
            base: dep,
            args: Box::new([
                TypeArg::Invariant(session.var_type(db, ak)),
                TypeArg::Invariant(session.var_type(db, av)),
            ]),
            outer: None,
        },
        Nullability::NotNull,
    );
    assert!(session.add_constraint(
        db,
        &KotlinPolicy,
        Constraint {
            lhs,
            rhs,
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        },
    ));
    let expected_wrap = Type::new(
        db,
        TypeKind::Applied {
            base: wrap,
            args: Box::new([TypeArg::Invariant(key)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let av_bounds: Vec<_> = session
        .queue_for_test()
        .iter()
        .filter(|(id, _)| *id == av)
        .map(|(_, bound)| (bound.kind, bound.ty))
        .collect();
    assert_eq!(av_bounds, [(Lower, expected_wrap)]);
}

#[test]
fn star_projection_preserves_sibling_projections_and_self_bounds() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "class Box<T>\n\
         class Contra<in T>\n\
         class Dep<K, out V : Box<K>>\n\
         class DepContra<K, out V : Box<in K>>\n\
         class SelfBox<out T : Box<T>>\n\
         class SelfContra<out T : Contra<T>>\n\
         open class Num\n\
         class Sub : Num()",
    );
    db.seal_workspace();
    let db = db.db();
    let view = vlie_declaration_index::ClassViewKey::POOL;
    let box_id = class(db, "Box");
    let contra_id = class(db, "Contra");
    let dep = class(db, "Dep");
    let dep_contra = class(db, "DepContra");
    let self_box = class(db, "SelfBox");
    let self_contra = class(db, "SelfContra");
    let num = raw(db, class(db, "Num"));
    let sub = raw(db, class(db, "Sub"));
    let any_nullable = vlie_type_views::kotlin_view::kotlin_class(db, view, "Any", Box::new([]))
        .expect("kotlin.Any")
        .or_null(db);

    let reduce_dep = |owner, first| {
        let mut session = InferenceSession::new(view);
        let av = session.new_var(InferVarFlavour::Invocation);
        let lhs = Type::new(
            db,
            TypeKind::Applied {
                base: owner,
                args: Box::new([first, TypeArg::Star]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let rhs = Type::new(
            db,
            TypeKind::Applied {
                base: owner,
                args: Box::new([TypeArg::Star, TypeArg::Invariant(session.var_type(db, av))]),
                outer: None,
            },
            Nullability::NotNull,
        );
        assert!(session.add_constraint(
            db,
            &KotlinPolicy,
            Constraint {
                lhs,
                rhs,
                rel: Rel::Subtype,
                source: BoundSource::Argument(0),
            },
        ));
        session
            .queue_for_test()
            .iter()
            .filter(|(id, _)| *id == av)
            .map(|(_, b)| (b.kind, b.ty))
            .collect::<Vec<_>>()
    };

    let box_of = |arg| {
        Type::new(
            db,
            TypeKind::Applied {
                base: box_id,
                args: Box::new([arg]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };

    // Dep<*, *> -> Box<out Any?> (NOT invariant Box<Any?>)
    assert_eq!(
        reduce_dep(dep, TypeArg::Star),
        [(Lower, box_of(TypeArg::Covariant(any_nullable)))]
    );
    // Dep<out Num, *> -> Box<out Num>
    assert_eq!(
        reduce_dep(dep, TypeArg::Covariant(num)),
        [(Lower, box_of(TypeArg::Covariant(num)))]
    );
    // Dep<in Sub, *> -> Box<in Sub>
    assert_eq!(
        reduce_dep(dep, TypeArg::Contravariant(sub)),
        [(Lower, box_of(TypeArg::Contravariant(sub)))]
    );
    // DepContra<*, *> -> Box<*>, DepContra<in Sub, *> -> Box<in Sub>, DepContra<out Num, *> -> Box<*>
    assert_eq!(
        reduce_dep(dep_contra, TypeArg::Star),
        [(Lower, box_of(TypeArg::Star))]
    );
    assert_eq!(
        reduce_dep(dep_contra, TypeArg::Contravariant(sub)),
        [(Lower, box_of(TypeArg::Contravariant(sub)))]
    );
    assert_eq!(
        reduce_dep(dep_contra, TypeArg::Covariant(num)),
        [(Lower, box_of(TypeArg::Star))]
    );

    // SelfBox<*> -> Box<out Any?>; SelfContra<*> -> Contra<*>
    assert_eq!(
        reduce_against(
            db,
            &KotlinPolicy,
            (self_box, self_box, TypeArg::Star),
            false,
            Rel::Subtype
        ),
        [(Lower, box_of(TypeArg::Covariant(any_nullable)))]
    );
    let contra_star = Type::new(
        db,
        TypeKind::Applied {
            base: contra_id,
            args: Box::new([TypeArg::Star]),
            outer: None,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        reduce_against(
            db,
            &KotlinPolicy,
            (self_contra, self_contra, TypeArg::Star),
            false,
            Rel::Subtype
        ),
        [(Lower, contra_star)]
    );
}

#[test]
fn a_mapped_pair_reduces_at_the_kotlin_class_variance() {
    // `kotlin.collections.List<out E>`, read from the standard library's
    // metadata, governs `MutableList<Dog> <: List<α>` and a Java
    // `java.util.List<Dog> <: List<α>`: both give `Dog <: α`. A Kotlin
    // `List<α>` against a Java `java.util.List<Cat>` keeps the read-only
    // list's `out E`, and a Java list against an invariant
    // `MutableList<α>` is an equality.
    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_test_support::lacks("the Kotlin standard library jar", false);
        return;
    };
    let mut db = TestDb::new();
    db.add_kotlin("class Dog");
    let jars: std::sync::Arc<[vlie_salsa::JarEntry]> =
        std::sync::Arc::from([vlie_salsa::JarEntry::new(stdlib, [0; 16])].as_slice());
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let db = db.db();
    let collection = |name| {
        vlie_declaration_index::classpath_type_id(db, "kotlin.collections", name)
            .expect("the standard library declares the collection")
    };
    let (list, mutable) = (collection("List"), collection("MutableList"));
    let java_list = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("java.util", &["List"]),
    );
    let dog = raw(db, class(db, "Dog"));
    let bare = TypeArg::Invariant(dog);
    let reduce = |var_class, arg_class, var_on_left| {
        reduce_against(
            db,
            &KotlinPolicy,
            (var_class, arg_class, bare.clone()),
            var_on_left,
            Rel::Subtype,
        )
    };
    assert_eq!(reduce(list, mutable, false), [(Lower, dog)]);
    assert_eq!(reduce(list, java_list, false), [(Lower, dog)]);
    assert_eq!(reduce(list, java_list, true), [(Upper, dog)]);
    assert_eq!(reduce(mutable, java_list, false), [(Equal, dog)]);
}

#[test]
fn declared_variance_solves_two_parameterizations_to_their_common_bound() {
    // `Producer<Cat>` and `Producer<Dog>` for one `Producer<α>` solve to
    // `α = Animal`, and `Consumer<Animal>` and `Consumer<Cat>` for one
    // `Consumer<α>` to `α = Cat`, where equality contradicted on
    // `Cat = Dog` and `Animal = Cat`.
    let mut db = TestDb::new();
    variance_classes(&mut db);
    let db = db.db();
    let ty = |name| raw(db, class(db, name));
    let cases = [
        ("Producer", ["Cat", "Dog"], "Animal"),
        ("Consumer", ["Animal", "Cat"], "Cat"),
    ];
    for (generic, args, solved) in cases {
        let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
        let a = sess.new_var(InferVarFlavour::Invocation);
        let target = generic_of(
            db,
            class(db, generic),
            TypeArg::Invariant(sess.var_type(db, a)),
        );
        for (arg, i) in args.into_iter().zip(0u16..) {
            assert!(sess.add_constraint(
                db,
                &KotlinPolicy,
                Constraint {
                    lhs: generic_of(db, class(db, generic), TypeArg::Invariant(ty(arg))),
                    rhs: target,
                    rel: Rel::Subtype,
                    source: BoundSource::Argument(i),
                },
            ));
        }
        sess.solve(db, &KotlinPolicy, CompletionMode::Full);
        assert_eq!(
            sess.var(a).and_then(|v| v.instantiation),
            Some(ty(solved)),
            "{generic}<{args:?}>"
        );
    }
}
