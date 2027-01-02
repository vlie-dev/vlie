// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::{ClassViewKey, kotlin_builtin_type_id, workspace_type_index};
use vlie_salsa::{Db, DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};
use vlie_type_relations::SubtypeChecker;
use vlie_type_relations::functional::SamRule;
use vlie_type_relations::subtype_checker::functions::{
    function_value_signature, function_value_signature_in_view,
};
use vlie_type_views::function_class::function_class;
use vlie_type_views::kotlin_view::{builtin, value_type};

fn function<'db>(
    db: &'db dyn Db,
    receiver: Option<Type<'db>>,
    params: &[Type<'db>],
    ret: Type<'db>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Function {
            receiver,
            params: params.into(),
            ret,
            suspend: false,
        },
        Nullability::NotNull,
    )
}

fn with_suspend<'db>(db: &'db dyn Db, ty: Type<'db>, flag: bool) -> Type<'db> {
    let mut kind = ty.kind(db).clone();
    if let TypeKind::Function { suspend, .. } = &mut kind {
        *suspend = flag;
    }
    Type::new(db, kind, ty.nullability(db))
}

fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: &[TypeArg<'db>]) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::from(args),
            outer: None,
        },
        Nullability::NotNull,
    )
}

fn make_id<'db>(db: &'db dyn Db, pkg: &str, segs: &[&str]) -> TypeId<'db> {
    TypeId::new(db, DeclOrigin::Bytecode, FqName::from_segments(pkg, segs))
}

/// The receiver lines up with the first parameter, in both directions,
/// with and without `suspend`, and no other parameter.
#[test]
fn a_receiver_is_the_first_parameter() {
    let db = TestDb::new();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let [int, long, char] = [PrimitiveType::Int, PrimitiveType::Long, PrimitiveType::Char]
        .map(|p| value_type(db, view, p));
    let mut checker = SubtypeChecker::new(db, view);
    for suspend in [false, true] {
        let flagged = |ty| with_suspend(db, ty, suspend);
        let extension = flagged(function(db, Some(int), &[long], char));
        let plain = flagged(function(db, None, &[int, long], char));
        let swapped = flagged(function(db, None, &[long, int], char));
        assert!(checker.is_subtype(extension, plain));
        assert!(checker.is_subtype(plain, extension));
        assert!(!checker.is_subtype(extension, swapped));
        assert!(!checker.is_subtype(swapped, extension));
    }
}

/// `A.(B) -> C`, `(A, B) -> C` and `Function2<A, B, C>` are one type.
#[test]
fn a_function_type_is_its_class() {
    let db = TestDb::new();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let [int, long, char] = [PrimitiveType::Int, PrimitiveType::Long, PrimitiveType::Char]
        .map(|p| value_type(db, view, p));
    let extension = function(db, Some(int), &[long], char);
    let plain = function(db, None, &[int, long], char);
    let class = function_class(db, view, plain).expect("Function2 is built in");
    let mut checker = SubtypeChecker::new(db, view);
    for (a, b) in [(extension, plain), (plain, class), (extension, class)] {
        assert!(checker.is_subtype(a, b));
        assert!(checker.is_subtype(b, a));
    }
    let other = function(db, None, &[int], char);
    assert!(!checker.is_subtype(other, class));
    assert!(!checker.is_assignable(other, class));
}

#[test]
fn function_value_signature_rejects_malformed_and_overflowing_arities() {
    let db = TestDb::new();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let int = value_type(db, view, PrimitiveType::Int);
    for (name, args) in [
        ("Function18446744073709551615", vec![]),
        (
            "Function18446744073709551615",
            vec![TypeArg::Invariant(int)],
        ),
        ("Function99", vec![TypeArg::Invariant(int)]),
        ("Function0", vec![]),
        (
            "Function+1",
            vec![TypeArg::Invariant(int), TypeArg::Invariant(int)],
        ),
    ] {
        let tid = make_id(db, "kotlin", &[name]);
        let ty = applied(db, tid, &args);
        assert!(
            function_value_signature(db, ty, true).is_none(),
            "malformed {name} must return None without panicking"
        );
    }
}

#[test]
fn function_value_signature_in_view_unwraps_flexible_and_intersection() {
    let db = TestDb::new();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let int = value_type(db, view, PrimitiveType::Int);
    let string = builtin(db, view, "String");
    let fn_ty = function(db, None, &[int], string);
    let flex = Type::new(
        db,
        TypeKind::Flexible {
            lower: fn_ty,
            upper: Type::new(db, fn_ty.kind(db).clone(), Nullability::Nullable),
        },
        Nullability::NotNull,
    );
    let inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([string, fn_ty])),
        Nullability::NotNull,
    );
    for candidate in [fn_ty, flex, inter] {
        let sig = function_value_signature_in_view(db, view, candidate, true);
        assert_eq!(sig, Some((vec![int], string, false)), "{candidate:?}");
    }
}

#[test]
fn function_value_signature_covers_all_families_receivers_projections_and_non_functions() {
    let db = TestDb::new();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let int = value_type(db, view, PrimitiveType::Int);
    let long = value_type(db, view, PrimitiveType::Long);
    let string = builtin(db, view, "String");

    // Native `TypeKind::Function`: plain, suspend, nullable, and with receiver.
    let plain0 = function(db, None, &[], string);
    assert_eq!(
        function_value_signature(db, plain0, false),
        Some((vec![], string, false))
    );
    assert_eq!(
        function_value_signature(db, plain0, true),
        Some((vec![], string, false))
    );

    let susp2 = with_suspend(db, function(db, None, &[int, long], string), true);
    let susp2_null = Type::new(db, susp2.kind(db).clone(), Nullability::Nullable);
    assert_eq!(
        function_value_signature(db, susp2, false),
        Some((vec![int, long], string, true))
    );
    assert_eq!(
        function_value_signature(db, susp2_null, false),
        Some((vec![int, long], string, true))
    );

    let ext = function(db, Some(int), &[long], string);
    assert_eq!(function_value_signature(db, ext, false), None);
    assert_eq!(
        function_value_signature(db, ext, true),
        Some((vec![int, long], string, false))
    );

    let susp_ext = with_suspend(db, ext, true);
    assert_eq!(function_value_signature(db, susp_ext, false), None);
    assert_eq!(
        function_value_signature(db, susp_ext, true),
        Some((vec![int, long], string, true))
    );

    // All 5 recognized nominal function/reflection class families.
    for (pkg, name, expected_suspend, args, expected_params) in [
        (
            "kotlin",
            "Function0",
            false,
            vec![TypeArg::Invariant(string)],
            vec![],
        ),
        (
            "kotlin",
            "Function1",
            false,
            vec![TypeArg::Contravariant(int), TypeArg::Covariant(string)],
            vec![int],
        ),
        (
            "kotlin.jvm.functions",
            "Function2",
            false,
            vec![
                TypeArg::Invariant(int),
                TypeArg::Invariant(long),
                TypeArg::Invariant(string),
            ],
            vec![int, long],
        ),
        (
            "kotlin.coroutines",
            "SuspendFunction0",
            true,
            vec![TypeArg::Invariant(string)],
            vec![],
        ),
        (
            "kotlin.coroutines",
            "SuspendFunction1",
            true,
            vec![TypeArg::Invariant(int), TypeArg::Invariant(string)],
            vec![int],
        ),
        (
            "kotlin.reflect",
            "KFunction0",
            false,
            vec![TypeArg::Invariant(string)],
            vec![],
        ),
        (
            "kotlin.reflect",
            "KFunction2",
            false,
            vec![
                TypeArg::Invariant(int),
                TypeArg::Invariant(long),
                TypeArg::Invariant(string),
            ],
            vec![int, long],
        ),
        (
            "kotlin.reflect",
            "KSuspendFunction0",
            true,
            vec![TypeArg::Invariant(string)],
            vec![],
        ),
        (
            "kotlin.reflect",
            "KSuspendFunction1",
            true,
            vec![TypeArg::Invariant(int), TypeArg::Invariant(string)],
            vec![int],
        ),
    ] {
        let ty = applied(db, make_id(db, pkg, &[name]), &args);
        assert_eq!(
            function_value_signature(db, ty, false),
            Some((expected_params.clone(), string, expected_suspend)),
            "{pkg}.{name} include_receiver=false"
        );
        assert_eq!(
            function_value_signature(db, ty, true),
            Some((expected_params, string, expected_suspend)),
            "{pkg}.{name} include_receiver=true"
        );
    }

    // Star projection in parameter or return position yields None.
    let star_param = applied(
        db,
        make_id(db, "kotlin", &["Function1"]),
        &[TypeArg::Star, TypeArg::Invariant(string)],
    );
    let star_ret = applied(
        db,
        make_id(db, "kotlin", &["Function1"]),
        &[TypeArg::Invariant(int), TypeArg::Star],
    );
    assert_eq!(function_value_signature(db, star_param, true), None);
    assert_eq!(function_value_signature(db, star_ret, true), None);

    // Non-function reflection/property/foreign/nested classes and non-Applied kinds -> None.
    for (pkg, segs, args) in [
        (
            "kotlin.reflect",
            &["KProperty0"][..],
            vec![TypeArg::Invariant(string)],
        ),
        (
            "kotlin.reflect",
            &["KProperty1"],
            vec![TypeArg::Invariant(int), TypeArg::Invariant(string)],
        ),
        (
            "kotlin.reflect",
            &["KProperty2"],
            vec![
                TypeArg::Invariant(int),
                TypeArg::Invariant(long),
                TypeArg::Invariant(string),
            ],
        ),
        (
            "kotlin.reflect",
            &["KFunction"],
            vec![TypeArg::Invariant(string)],
        ),
        (
            "kotlin.reflect",
            &["KSuspendFunction"],
            vec![TypeArg::Invariant(string)],
        ),
        ("kotlin", &["Function"], vec![TypeArg::Invariant(string)]),
        (
            "kotlin.coroutines",
            &["SuspendFunction"],
            vec![TypeArg::Invariant(string)],
        ),
        (
            "java.util.function",
            &["Function"],
            vec![TypeArg::Invariant(int), TypeArg::Invariant(string)],
        ),
        (
            "com.example",
            &["Function1"],
            vec![TypeArg::Invariant(int), TypeArg::Invariant(string)],
        ),
        (
            "kotlin",
            &["Outer", "Function1"],
            vec![TypeArg::Invariant(int), TypeArg::Invariant(string)],
        ),
    ] {
        let ty = applied(db, make_id(db, pkg, segs), &args);
        assert_eq!(
            function_value_signature(db, ty, true),
            None,
            "{pkg}.{} must not match",
            segs.join(".")
        );
    }

    for non_fn in [
        Type::new_primitive(db, PrimitiveType::Int),
        Type::new_unit(db),
        Type::new_error(db),
        Type::new_never(db, Nullability::NotNull),
        Type::new(db, TypeKind::Array(string), Nullability::NotNull),
    ] {
        assert_eq!(function_value_signature(db, non_fn, true), None);
    }
}

#[test]
fn function_value_signature_in_view_walks_subclasses_intersections_bounds_and_respects_java_view() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\ninterface Function1<in P1, out R>");
    let (_, kt_file) = db.add_kotlin(
        "package p\n\
         interface Marker\n\
         class ConcreteFn : kotlin.Function1<Int, String>\n\
         class GenericFn<T> : kotlin.Function1<T, String>\n\
         fun interface PlainSam { fun invoke(x: Int): String }\n\
         class Bounded<F : kotlin.Function1<Int, String>, G : F>\n\
         class Cyclic<A : B, B : A>",
    );
    let (_, java_file) = db.add_java("class JavaProbe {}");
    db.seal_workspace();
    let db = db.db();
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let java_view = ClassViewKey::of_file(db, java_file);
    let id = |pkg: &str, name: &str| workspace_type_index(db).lookup(pkg, name)[0];

    let kt_int = value_type(db, kt_view, PrimitiveType::Int);
    let kt_long = value_type(db, kt_view, PrimitiveType::Long);
    let kt_str = builtin(db, kt_view, "String");
    let marker = applied(db, id("p", "Marker"), &[]);
    let concrete_fn = applied(db, id("p", "ConcreteFn"), &[]);
    let generic_fn_long = applied(db, id("p", "GenericFn"), &[TypeArg::Invariant(kt_long)]);
    let plain_sam = applied(db, id("p", "PlainSam"), &[]);

    // Kotlin nominal subclasses implementing Function1 expose substituted signatures.
    assert_eq!(
        function_value_signature_in_view(db, kt_view, concrete_fn, true),
        Some((vec![kt_int], kt_str, false))
    );
    assert_eq!(
        function_value_signature_in_view(db, kt_view, generic_fn_long, true),
        Some((vec![kt_long], kt_str, false))
    );

    // An unrelated `fun interface` does NOT acquire a function value signature.
    assert_eq!(
        function_value_signature_in_view(db, kt_view, plain_sam, true),
        None
    );

    // Java view returns None for nominal subclasses, while still handling direct Function.
    assert_eq!(
        function_value_signature_in_view(db, java_view, concrete_fn, true),
        None
    );
    let direct_fn = function(db, None, &[kt_int], kt_str);
    assert_eq!(
        function_value_signature_in_view(db, java_view, direct_fn, true),
        Some((vec![kt_int], kt_str, false))
    );

    // Intersection containing an inherited Function1 subclass resolves its signature.
    let inter_inherited = Type::new(
        db,
        TypeKind::Intersection(Box::new([marker, concrete_fn])),
        Nullability::NotNull,
    );
    assert_eq!(
        function_value_signature_in_view(db, kt_view, inter_inherited, true),
        Some((vec![kt_int], kt_str, false))
    );

    // Bounded and transitively bounded TypeParams (`G : F : Function1<Int, String>`).
    let bounded_id = id("p", "Bounded");
    let f_tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: bounded_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let g_tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: bounded_id,
            index: 1,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        function_value_signature_in_view(db, kt_view, f_tp, true),
        Some((vec![kt_int], kt_str, false))
    );
    assert_eq!(
        function_value_signature_in_view(db, kt_view, g_tp, true),
        Some((vec![kt_int], kt_str, false))
    );

    // Cyclic type-parameter bounds terminate cleanly with None.
    let cyclic_id = id("p", "Cyclic");
    let a_tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: cyclic_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        function_value_signature_in_view(db, kt_view, a_tp, true),
        None
    );

    // Deeply nested Flexible types exceeding the 16-step initial unwrap still
    // unwrap through the worklist in Kotlin view.
    let mut deep_flex = direct_fn;
    for _ in 0..20 {
        deep_flex = Type::new(
            db,
            TypeKind::Flexible {
                lower: deep_flex,
                upper: Type::new(db, deep_flex.kind(db).clone(), Nullability::Nullable),
            },
            Nullability::Unknown,
        );
    }
    assert_eq!(
        function_value_signature_in_view(db, kt_view, deep_flex, true),
        Some((vec![kt_int], kt_str, false))
    );
}

#[test]
fn function_subtyping_variance_receivers_nominal_classes_and_sam_rules() {
    let mut db = TestDb::new();
    let (_, kt_file) = db.add_kotlin(
        "open class Animal\n\
         class Dog : Animal()\n\
         class Cat : Animal()\n\
         interface KotlinPlain { fun run(a: Animal): Dog }\n\
         fun interface KotlinFun { fun run(a: Animal): Dog }\n\
         fun interface KotlinSuspendFun { suspend fun run(a: Animal): Dog }",
    );
    let (_, java_file) = db.add_java(
        "interface JavaSam { void call(int x); }\n\
         sealed interface SealedSam permits OpenSam { void call(int x); }\n\
         non-sealed interface OpenSam extends SealedSam {}",
    );
    db.seal_workspace();
    let db = db.db();
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let java_view = ClassViewKey::of_file(db, java_file);
    let id = |name: &str| workspace_type_index(db).lookup("", name)[0];

    let animal = applied(db, id("Animal"), &[]);
    let dog = applied(db, id("Dog"), &[]);
    let cat = applied(db, id("Cat"), &[]);
    let any = builtin(db, kt_view, "Any");

    // Contravariant params + covariant return across receiver & regular params.
    let general_param_narrow_ret = function(db, Some(animal), &[animal], dog);
    let narrow_param_general_ret = function(db, Some(dog), &[dog], animal);
    let plain_narrow_general = function(db, None, &[dog, dog], animal);
    let mismatched_param = function(db, Some(cat), &[dog], animal);

    let mut kchk = SubtypeChecker::new(db, kt_view);
    assert!(kchk.is_subtype(general_param_narrow_ret, narrow_param_general_ret));
    assert!(!kchk.is_subtype(narrow_param_general_ret, general_param_narrow_ret));
    assert!(kchk.is_subtype(general_param_narrow_ret, plain_narrow_general));
    assert!(kchk.is_subtype(general_param_narrow_ret, mismatched_param));

    // `suspend` vs non-`suspend` are strictly incompatible.
    let susp_fn = with_suspend(db, general_param_narrow_ret, true);
    assert!(!kchk.is_subtype(susp_fn, general_param_narrow_ret));
    assert!(!kchk.is_subtype(general_param_narrow_ret, susp_fn));

    // Nullable function subtyping.
    let fn_null = Type::new(
        db,
        narrow_param_general_ret.kind(db).clone(),
        Nullability::Nullable,
    );
    assert!(kchk.is_subtype(general_param_narrow_ret, fn_null));
    assert!(!kchk.is_subtype(fn_null, narrow_param_general_ret));

    // Function type <: `kotlin.Function<R>` (covariant in R) and `kotlin.Any`.
    let kt_fn_base = kotlin_builtin_type_id(db, "Function").unwrap();
    let fn_of_animal = applied(db, kt_fn_base, &[TypeArg::Invariant(animal)]);
    let fn_of_dog = applied(db, kt_fn_base, &[TypeArg::Invariant(dog)]);
    let fn_of_cat = applied(db, kt_fn_base, &[TypeArg::Invariant(cat)]);
    assert!(kchk.is_subtype(general_param_narrow_ret, fn_of_dog));
    assert!(kchk.is_subtype(general_param_narrow_ret, fn_of_animal));
    assert!(!kchk.is_subtype(general_param_narrow_ret, fn_of_cat));
    assert!(kchk.is_subtype(general_param_narrow_ret, any));

    // Nominal `Function1` class <-> `TypeKind::Function` in Kotlin view,
    // and nullable class <-> nullable function.
    let fn1_cls = function_class(db, kt_view, function(db, None, &[dog], animal)).unwrap();
    let fn1_cls_null = Type::new(db, fn1_cls.kind(db).clone(), Nullability::Nullable);
    let fn1_written = function(db, None, &[dog], animal);
    let fn1_written_null = Type::new(db, fn1_written.kind(db).clone(), Nullability::Nullable);
    assert!(kchk.is_subtype(fn1_written, fn1_cls));
    assert!(kchk.is_subtype(fn1_cls, fn1_written));
    assert!(kchk.is_subtype(fn1_written_null, fn1_cls_null));
    assert!(!kchk.is_subtype(fn1_written_null, fn1_cls));

    // SAM conversion across `SamRule::{Java, Kotlin, KotlinUnsealed}` for 1-arg functions.
    let one_arg = function(db, None, &[animal], dog);
    let one_arg_susp = with_suspend(db, one_arg, true);
    let kt_plain = applied(db, id("KotlinPlain"), &[]);
    let kt_fun = applied(db, id("KotlinFun"), &[]);
    let kt_susp_fun = applied(db, id("KotlinSuspendFun"), &[]);
    let java_sam = applied(db, id("JavaSam"), &[]);
    let sealed_sam = applied(db, id("SealedSam"), &[]);
    let open_sam = applied(db, id("OpenSam"), &[]);

    for (rule, target, src, expected) in [
        (SamRule::Java, kt_plain, one_arg, true),
        (SamRule::Kotlin, kt_plain, one_arg, false),
        (SamRule::KotlinUnsealed, kt_plain, one_arg, false),
        (SamRule::Kotlin, kt_fun, one_arg, true),
        (SamRule::KotlinUnsealed, kt_fun, one_arg, true),
        (SamRule::Kotlin, kt_fun, one_arg_susp, false),
        (SamRule::Kotlin, kt_susp_fun, one_arg_susp, true),
        (SamRule::Kotlin, kt_susp_fun, one_arg, true),
        (SamRule::Java, java_sam, one_arg, true),
        (SamRule::Kotlin, java_sam, one_arg, true),
        (SamRule::Java, sealed_sam, one_arg, false),
        (SamRule::Kotlin, sealed_sam, one_arg, true),
        (SamRule::KotlinUnsealed, sealed_sam, one_arg, false),
        (SamRule::KotlinUnsealed, open_sam, one_arg, true),
    ] {
        let view = if rule == SamRule::Java {
            java_view
        } else {
            kt_view
        };
        let mut chk = SubtypeChecker::new(db, view).with_sam_rule(rule);
        assert_eq!(
            chk.is_assignable(src, target),
            expected,
            "SAM {rule:?} target={target:?}"
        );
    }
}

#[test]
fn class_implementing_function_interface_is_subtype_of_function_in_kotlin_only() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\ninterface Function1<in P1, out R>");
    let (_, kt_file) = db.add_kotlin(
        "package p\n\
         open class Animal\n\
         class Dog : Animal()\n\
         class Cat : Animal()\n\
         class AnimalToDog : kotlin.Function1<Animal, Dog>",
    );
    let (_, java_file) = db.add_java("class Probe {}");
    db.seal_workspace();
    let db = db.db();
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let java_view = ClassViewKey::of_file(db, java_file);
    let id = |name: &str| workspace_type_index(db).lookup("p", name)[0];

    let animal = applied(db, id("Animal"), &[]);
    let dog = applied(db, id("Dog"), &[]);
    let cat = applied(db, id("Cat"), &[]);
    let impl_ty = applied(db, id("AnimalToDog"), &[]);

    let fn_animal_to_dog = function(db, None, &[animal], dog);
    let fn_dog_to_animal = function(db, None, &[dog], animal);
    let fn_dog_to_cat = function(db, None, &[dog], cat);
    let fn_susp = with_suspend(db, fn_animal_to_dog, true);

    let mut kchk = SubtypeChecker::new(db, kt_view);
    assert!(kchk.is_subtype(impl_ty, fn_animal_to_dog));
    assert!(kchk.is_subtype(impl_ty, fn_dog_to_animal));
    assert!(!kchk.is_subtype(impl_ty, fn_dog_to_cat));
    assert!(!kchk.is_subtype(impl_ty, fn_susp));

    let mut jchk = SubtypeChecker::new(db, java_view);
    assert!(!jchk.is_subtype(impl_ty, fn_animal_to_dog));
}
