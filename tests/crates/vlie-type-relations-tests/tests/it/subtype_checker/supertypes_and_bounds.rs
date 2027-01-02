// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

// ── Parameterized supertypes tests ────────────────────────────────────

#[test]
fn parametrized_same_package_type() {
    let mut db = new_db();
    db.add_java("package pkg; class A {}");
    db.add_java("package pkg; class B extends A {}");
    db.seal_workspace();
    let index = workspace_type_index(db.db());
    let bs = index.lookup("pkg", "B");
    assert!(!bs.is_empty(), "expected B to be indexed");
    let b_ty = applied_ty(db.db(), bs[0], &[]);
    let chain = supertypes::parameterized_supertypes(db.db(), ClassViewKey::POOL, b_ty);
    assert_eq!(chain.len(), 1, "B's only supertype should be A");
}

#[test]
fn failed_check_through_a_diamond_ladder_walks_each_ancestor_once() {
    let mut db = new_db();
    db.add_java("interface Unrelated {}");
    db.add_java("interface L0 {}");
    for n in 1..=40 {
        db.add_java(&format!("interface A{n} extends L{} {{}}", n - 1));
        db.add_java(&format!("interface B{n} extends L{} {{}}", n - 1));
        db.add_java(&format!("interface L{n} extends A{n}, B{n} {{}}"));
    }
    db.seal_workspace();
    let index = workspace_type_index(db.db());
    let top = applied_ty(db.db(), index.lookup("", "L40")[0], &[]);
    let bottom = applied_ty(db.db(), index.lookup("", "L0")[0], &[]);
    let unrelated = applied_ty(db.db(), index.lookup("", "Unrelated")[0], &[]);
    let mut checker = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(checker.is_subtype(top, bottom));
    assert!(!checker.is_subtype(top, unrelated));
}

#[test]
fn class_is_subtype_of_its_declared_superclass() {
    let mut db = new_db();
    db.add_java("class Animal {}");
    db.add_java("class Dog extends Animal {}");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let animal = index.lookup("", "Animal").first().copied().unwrap();
    let dog = index.lookup("", "Dog").first().copied().unwrap();

    let dog_ty = applied_ty(db.db(), dog, &[]);
    let animal_ty = applied_ty(db.db(), animal, &[]);

    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        chk.is_subtype(dog_ty, animal_ty),
        "Dog extends Animal must imply Dog <: Animal"
    );
    let mut chk2 = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        !chk2.is_subtype(animal_ty, dog_ty),
        "Animal must not be a subtype of Dog"
    );
}

#[test]
fn bounded_type_param_is_subtype_of_its_bound() {
    let mut db = new_db();
    db.add_java("class Animal {}");
    db.add_java("class Dog extends Animal {}");
    db.add_java("class Box<T extends Animal> {}");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let animal = index.lookup("", "Animal").first().copied().unwrap();
    let dog = index.lookup("", "Dog").first().copied().unwrap();
    let box_id = index.lookup("", "Box").first().copied().unwrap();

    let t_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let animal_ty = applied_ty(db.db(), animal, &[]);
    let dog_ty = applied_ty(db.db(), dog, &[]);

    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        chk.is_subtype(t_ty, animal_ty),
        "T : Animal implies T <: Animal"
    );
    let mut chk2 = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        !chk2.is_subtype(t_ty, dog_ty),
        "T : Animal must not imply T <: Dog"
    );
}

#[test]
fn kotlin_where_clause_bound_is_subtype() {
    let mut db = new_db();
    db.add_kotlin("class Animal\nclass Box<T> where T : Animal");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let animal = index.lookup("", "Animal").first().copied().unwrap();
    let box_id = index.lookup("", "Box").first().copied().unwrap();

    let t_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let animal_ty = applied_ty(db.db(), animal, &[]);

    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        chk.is_subtype(t_ty, animal_ty),
        "where T : Animal implies T <: Animal"
    );
}

#[test]
fn transitive_type_param_bound_is_subtype() {
    let mut db = new_db();
    db.add_java("class Animal {}");
    db.add_java("class Box<T extends Animal, U extends T> {}");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let animal = index.lookup("", "Animal").first().copied().unwrap();
    let box_id = index.lookup("", "Box").first().copied().unwrap();

    let u_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_id,
            index: 1,
        },
        Nullability::NotNull,
    );
    let animal_ty = applied_ty(db.db(), animal, &[]);

    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        chk.is_subtype(u_ty, animal_ty),
        "U extends T extends Animal implies U <: Animal"
    );
}

#[test]
fn mutually_recursive_bounds_terminate() {
    let mut db = new_db();
    db.add_java("class Other {}");
    db.add_java("class Box<T extends U, U extends T> {}");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let other = index.lookup("", "Other").first().copied().unwrap();
    let box_id = index.lookup("", "Box").first().copied().unwrap();

    let t_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let other_ty = applied_ty(db.db(), other, &[]);

    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        chk.is_subtype(t_ty, other_ty),
        "the unknown bound of a mutually-recursive variable is no mismatch"
    );
}

#[test]
fn java_intersection_bound_is_subtype_of_each_component() {
    let mut db = new_db();
    db.add_java("interface A {}");
    db.add_java("interface B {}");
    db.add_java("class Box<T extends A & B> {}");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let a = index.lookup("", "A").first().copied().unwrap();
    let b = index.lookup("", "B").first().copied().unwrap();
    let box_id = index.lookup("", "Box").first().copied().unwrap();

    let t_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_id,
            index: 0,
        },
        Nullability::NotNull,
    );

    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(chk.is_subtype(t_ty, applied_ty(db.db(), a, &[])), "T <: A");
    let mut chk2 = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(chk2.is_subtype(t_ty, applied_ty(db.db(), b, &[])), "T <: B");
}

#[test]
fn unbounded_type_param_is_not_subtype_of_arbitrary_class() {
    let mut db = new_db();
    db.add_java("class Animal {}");
    db.add_java("class Box<T> {}");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let animal = index.lookup("", "Animal").first().copied().unwrap();
    let box_id = index.lookup("", "Box").first().copied().unwrap();

    let t_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let animal_ty = applied_ty(db.db(), animal, &[]);

    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        !chk.is_subtype(t_ty, animal_ty),
        "unbounded T must not be a subtype of Animal"
    );
}

#[test]
fn primitive_is_not_subtype_of_unbounded_type_param() {
    let mut db = new_db();
    db.add_java("class Box<T> {}");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let box_id = index.lookup("", "Box").first().copied().unwrap();

    let t_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_id,
            index: 0,
        },
        Nullability::NotNull,
    );

    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        !chk.is_subtype(int_ty(db.db()), t_ty),
        "a primitive int must not be a subtype of an unbounded type param"
    );
}

#[test]
fn class_is_subtype_of_declared_interface() {
    let mut db = new_db();
    db.add_java("interface Shape {}");
    db.add_java("class Circle implements Shape {}");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let shape = index.lookup("", "Shape").first().copied().unwrap();
    let circle = index.lookup("", "Circle").first().copied().unwrap();

    let circle_ty = applied_ty(db.db(), circle, &[]);
    let shape_ty = applied_ty(db.db(), shape, &[]);

    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        chk.is_subtype(circle_ty, shape_ty),
        "Circle implements Shape must imply Circle <: Shape"
    );
}

/// `int` is a type only Java has, and Kotlin reads one as `kotlin.Int`
/// before a check meets it, so no rule relates the two.
#[test]
fn a_java_primitive_and_the_kotlin_class_are_unrelated() {
    let db = new_db();
    let db = db.db();
    for name in ["Int", "Long"] {
        let class = applied_ty(db, make_type_id(db, "kotlin", name), &[]);
        let mut chk = SubtypeChecker::new(db, ClassViewKey::POOL);
        assert!(!chk.is_subtype(int_ty(db), class), "int to {name}");
        assert!(!chk.is_subtype(class, int_ty(db)), "{name} to int");
    }
}

#[test]
fn a_kotlin_number_has_no_widening() {
    let db = new_db();
    let db = db.db();
    let int = value_type(db, ClassViewKey::POOL, PrimitiveType::Int);
    let long = value_type(db, ClassViewKey::POOL, PrimitiveType::Long);
    let mut chk = SubtypeChecker::new(db, ClassViewKey::POOL);
    assert!(chk.is_assignable(int, int));
    assert!(!chk.is_assignable(int, long));
}

/// `kotlin.Unit` and `kotlin.Int` are classes, so each has a nullable form
/// and is an `Any`.
#[test]
fn kotlin_value_types_are_nullable_subtypes_of_any() {
    let db = new_db();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let any = top_class(db, view);
    for ty in [
        value_type(db, view, PrimitiveType::Int),
        unit_type(db, view),
    ] {
        let nullable = ty.or_null(db);
        assert_eq!(nullable.nullability(db), Nullability::Nullable);
        let mut chk = SubtypeChecker::new(db, view);
        assert!(chk.is_subtype(ty, any));
        assert!(chk.is_subtype(ty, nullable));
        assert!(!chk.is_subtype(nullable, any));
        assert!(!chk.is_subtype(nullable, ty));
    }
}

#[test]
fn raw_type_is_compatible_with_its_own_parameterization_both_ways() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let list_id = make_type_id(db.db(), "java.util", "List");
    let raw = applied_ty(db.db(), list_id, &[]);
    let parameterized = applied_ty(db.db(), list_id, &[TypeArg::Invariant(int_ty(db.db()))]);
    assert!(
        chk.is_subtype(parameterized, raw),
        "List<Int> must be assignable to raw List"
    );
    assert!(
        chk.is_subtype(raw, parameterized),
        "raw List must be assignable to List<Int>"
    );
}

#[test]
fn declared_covariance_promotes_invariant_arg() {
    let db = new_db();
    let db = db.db();
    let promoted =
        promote_by_declared_variance(Some(Variance::Covariant), &TypeArg::Invariant(int_ty(db)));
    assert!(matches!(promoted, TypeArg::Covariant(_)));
}

#[test]
fn declared_contravariance_promotes_invariant_arg() {
    let db = new_db();
    let db = db.db();
    let promoted = promote_by_declared_variance(
        Some(Variance::Contravariant),
        &TypeArg::Invariant(int_ty(db)),
    );
    assert!(matches!(promoted, TypeArg::Contravariant(_)));
}

#[test]
fn declared_invariance_leaves_arg_unchanged() {
    let db = new_db();
    let db = db.db();
    let arg = TypeArg::Invariant(int_ty(db));
    let promoted = promote_by_declared_variance(Some(Variance::Invariant), &arg);
    assert!(matches!(promoted, TypeArg::Invariant(_)));
    let promoted_none = promote_by_declared_variance(None, &arg);
    assert!(matches!(promoted_none, TypeArg::Invariant(_)));
}

#[test]
fn a_wildcard_argument_is_contained_only_by_a_wildcard_or_an_upper_bound() {
    let db = new_db();
    let db = db.db();
    let mut chk = SubtypeChecker::new(db, ClassViewKey::POOL);
    let class = make_type_id(db, "java.lang", "Class");
    let star = applied_ty(db, class, &[TypeArg::Star]);
    let invariant = applied_ty(db, class, &[TypeArg::Invariant(star)]);
    let lower = applied_ty(db, class, &[TypeArg::Contravariant(object_ty(db))]);
    let upper = applied_ty(db, class, &[TypeArg::Covariant(object_ty(db))]);
    assert!(!chk.is_subtype(star, invariant));
    assert!(!chk.is_subtype(star, lower));
    assert!(chk.is_subtype(star, upper));
    assert!(chk.is_subtype(invariant, star));
    assert!(chk.is_subtype(star, star));
}

#[test]
fn declared_variance_does_not_override_use_site_projection() {
    let db = new_db();
    let db = db.db();
    let star = TypeArg::Star;
    assert!(matches!(
        promote_by_declared_variance(Some(Variance::Covariant), &star),
        TypeArg::Star
    ));
    let contra = TypeArg::Contravariant(int_ty(db));
    assert!(matches!(
        promote_by_declared_variance(Some(Variance::Covariant), &contra),
        TypeArg::Contravariant(_)
    ));
}

/// A Java collection stands for both of the Kotlin interfaces it maps to,
/// which are two types.
#[test]
fn a_read_only_collection_is_no_mutable_one() {
    let db = new_db();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let string = builtin(db, view, "String");
    let builtin_id = |name| kotlin_builtin_type_id(db, name).expect("a builtin");
    let mut chk = SubtypeChecker::new(db, view);
    for (package, java, read_only, mutable, arity) in [
        ("java.lang", "Iterable", "Iterable", "MutableIterable", 1),
        (
            "java.util",
            "Collection",
            "Collection",
            "MutableCollection",
            1,
        ),
        ("java.util", "List", "List", "MutableList", 1),
        ("java.util", "Set", "Set", "MutableSet", 1),
        ("java.util", "Map", "Map", "MutableMap", 2),
        ("java.util", "Iterator", "Iterator", "MutableIterator", 1),
        (
            "java.util",
            "ListIterator",
            "ListIterator",
            "MutableListIterator",
            1,
        ),
    ] {
        let of = |base| applied_ty(db, base, &vec![TypeArg::Invariant(string); arity]);
        let (read, write) = (of(builtin_id(read_only)), of(builtin_id(mutable)));
        let java = of(make_type_id(db, package, java));
        assert!(chk.is_subtype(write, read), "{mutable} <: {read_only}");
        assert!(!chk.is_subtype(read, write), "{read_only} </: {mutable}");
        for kotlin in [read, write] {
            assert!(chk.is_subtype(java, kotlin), "{read_only} from Java");
            assert!(chk.is_subtype(kotlin, java), "{read_only} to Java");
        }
        // The same holds for an invariant type argument, `MutableList<List<..>>`.
        let list = builtin_id("MutableList");
        let nested = |ty| applied_ty(db, list, &[TypeArg::Invariant(ty)]);
        let (n_read, n_write, n_java) = (nested(read), nested(write), nested(java));
        for kotlin in [n_read, n_write] {
            assert!(chk.is_subtype(n_java, kotlin), "nested {read_only}");
            assert!(chk.is_subtype(kotlin, n_java), "nested {read_only}");
        }
        assert!(!chk.is_subtype(n_write, n_read), "nested {mutable}");
        assert!(!chk.is_subtype(n_read, n_write), "nested {read_only}");
    }
}

/// `suspend (A) -> B` is a `SuspendFunction1<A, B>`, `(A) -> B` a
/// `Function1<A, B>`, and neither is the other.
#[test]
fn a_suspend_function_type_is_its_suspend_function_class() {
    let db = new_db();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let string = builtin(db, view, "String");
    let any = builtin(db, view, "Any");
    let builtin_id = |name| kotlin_builtin_type_id(db, name).expect("a builtin");
    let class = |name, param, ret| {
        applied_ty(
            db,
            builtin_id(name),
            &[TypeArg::Invariant(param), TypeArg::Invariant(ret)],
        )
    };
    let function = |suspend, param, ret| {
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([param]),
                ret,
                suspend,
            },
            Nullability::NotNull,
        )
    };
    let mut chk = SubtypeChecker::new(db, view);
    for (suspend, own, other) in [
        (false, "Function1", "SuspendFunction1"),
        (true, "SuspendFunction1", "Function1"),
    ] {
        let written = function(suspend, any, string);
        assert!(chk.is_subtype(written, class(own, any, string)));
        assert!(chk.is_subtype(class(own, any, string), written));
        // Contravariant in the parameter, covariant in the result.
        assert!(chk.is_subtype(written, class(own, string, any)));
        assert!(!chk.is_subtype(function(suspend, string, any), class(own, any, string)));
        assert!(!chk.is_subtype(written, class(other, any, string)));
        assert!(!chk.is_subtype(class(other, any, string), written));
    }
}

/// Kotlin's common supertype keeps a `List` of the elements' common
/// supertype, whose parameter is declared `out`, while a `MutableList`'s
/// argument becomes a projection.
#[test]
fn common_supertype_reads_declared_variance() {
    let mut db = new_db();
    let (sf, _) = db.add_kotlin("class C");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let string = builtin(db, view, "String");
    let any = builtin(db, view, "Any");
    let list = |name, element| {
        let base = kotlin_builtin_type_id(db, name).expect("a builtin");
        applied_ty(db, base, &[TypeArg::Invariant(element)])
    };
    let mut chk = SubtypeChecker::new(db, view);
    fn args<'db>(db: &'db dyn Db, ty: Type<'db>) -> Vec<TypeArg<'db>> {
        match ty.kind(db) {
            TypeKind::Applied { args, .. } => args.to_vec(),
            other => panic!("a class type, not {other:?}"),
        }
    }
    let read = chk.common_supertype(list("List", string), list("List", any));
    assert!(matches!(args(db, read)[..], [TypeArg::Invariant(t)] if t == any));
    let write = chk.common_supertype(list("MutableList", string), list("MutableList", any));
    assert!(matches!(args(db, write)[..], [TypeArg::Covariant(t)] if t == any));
}

#[test]
fn nominal_subtyping_follows_declared_variance() {
    let mut db = new_db();
    db.add_kotlin(
        "open class Animal
         class Cat : Animal()
         class Producer<out T>(val value: T)
         class Consumer<in T> { fun take(value: T) {} }
         class Box<T>(val value: T)",
    );
    db.add_java("class Cell<T> {}");
    db.seal_workspace();
    let db = db.db();
    let index = workspace_type_index(db);
    let class = |name| {
        index
            .lookup("", name)
            .first()
            .copied()
            .expect("the class is declared in the workspace")
    };
    let of = |generic, arg| {
        applied_ty(
            db,
            class(generic),
            &[TypeArg::Invariant(applied_ty(db, class(arg), &[]))],
        )
    };
    let mut chk = SubtypeChecker::new(db, ClassViewKey::POOL);
    assert!(chk.is_subtype(of("Producer", "Cat"), of("Producer", "Animal")));
    assert!(!chk.is_subtype(of("Producer", "Animal"), of("Producer", "Cat")));
    assert!(chk.is_subtype(of("Consumer", "Animal"), of("Consumer", "Cat")));
    assert!(!chk.is_subtype(of("Consumer", "Cat"), of("Consumer", "Animal")));
    for invariant in ["Box", "Cell"] {
        assert!(
            !chk.is_subtype(of(invariant, "Cat"), of(invariant, "Animal")),
            "{invariant}"
        );
        assert!(
            !chk.is_subtype(of(invariant, "Animal"), of(invariant, "Cat")),
            "{invariant}"
        );
        assert!(chk.is_subtype(of(invariant, "Cat"), of(invariant, "Cat")));
    }
}

#[test]
fn a_mapped_pair_compares_arguments_at_the_kotlin_class_variance() {
    // `kotlin.collections.List<out E>` makes a `MutableList<Cat>` and a Java
    // `java.util.List<Cat>` each a `List<Animal>`, and a Kotlin `List<Cat>` an
    // argument for a Java `java.util.List<Animal>`. The invariant
    // `MutableList<E>` relates its parameterizations only when their arguments
    // are equal.
    let mut db = new_db();
    db.add_kotlin("open class Animal\nclass Cat : Animal()");
    db.seal_workspace();
    let db = db.db();
    let index = workspace_type_index(db);
    let class = |name| {
        index
            .lookup("", name)
            .first()
            .copied()
            .expect("the class is declared in the workspace")
    };
    let list = kotlin_builtin_type_id(db, "List").expect("List builtin");
    let mutable = kotlin_builtin_type_id(db, "MutableList").expect("MutableList builtin");
    let java_list = make_type_id(db, "java.util", "List");
    let of = |generic, arg| {
        applied_ty(
            db,
            generic,
            &[TypeArg::Invariant(applied_ty(db, class(arg), &[]))],
        )
    };
    let mut chk = SubtypeChecker::new(db, ClassViewKey::POOL);
    assert!(chk.is_subtype(of(mutable, "Cat"), of(list, "Animal")));
    assert!(chk.is_subtype(of(java_list, "Cat"), of(list, "Animal")));
    assert!(chk.is_subtype(of(list, "Cat"), of(java_list, "Animal")));
    assert!(!chk.is_subtype(of(mutable, "Animal"), of(list, "Cat")));
    assert!(!chk.is_subtype(of(mutable, "Cat"), of(mutable, "Animal")));
    assert!(!chk.is_subtype(of(list, "Cat"), of(mutable, "Animal")));
}
