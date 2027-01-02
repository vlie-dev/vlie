// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `Comparer` and signature matching tests.

use super::*;

// ── Section 8: `Comparer` & signature comparison rules (`compare.rs`) ────────

#[test]
fn comparer_conforms_and_same_type_cover_subtyping_nullability_generics_and_unknown_types() {
    let (db, file) = setup_kt(
        "open class Animal\n\
         class Dog : Animal()\n\
         class Cat : Animal()\n\
         typealias DogAlias = Dog\n\
         interface Base {\n\
             fun retAnimal(): Animal\n\
             fun retNullable(): String?\n\
             fun retNonNull(): String\n\
             fun <T : Animal> retGeneric(x: T): T\n\
             fun <T : String> retStringGen(x: T): T\n\
             fun retInferred() = 1\n\
             val valAnimal: Animal\n\
             var varAnimal: Animal\n\
             var varNullable: String?\n\
             var varDog: Dog\n\
             var <T> T.extVar: T\n\
         }\n\
         class Sub : Base {\n\
             override fun retAnimal(): Dog = Dog()\n\
             override fun retNullable(): String = \"ok\"\n\
             override fun retNonNull(): String? = null\n\
             override fun <U : Animal> retGeneric(x: U): U = x\n\
             override fun <U : String> retStringGen(x: U): U = x\n\
             override fun retInferred(): Int = 2\n\
             override val valAnimal: Dog = Dog()\n\
             override var varAnimal: Dog = Dog()\n\
             override var varNullable: String = \"\"\n\
             override var varDog: DogAlias = Dog()\n\
             override var <U> U.extVar: U\n\
                 get() = this\n\
                 set(value) {}\n\
             fun retCat(): Cat = Cat()\n\
             fun retUnknown() = retAnimal()\n\
             fun retMissing(): NoSuchType = throw RuntimeException()\n\
         }",
    );
    let db = db.db();
    let (view, sub_id, table) = table_of(db, file, "", "Sub");
    let mut comparer = Comparer::new(db, view, sub_id);

    let inherited_of = |name: &str| {
        let ov = overrides_for(&table, name);
        assert_eq!(ov.overridden.len(), 1, "expected 1 override for `{name}`");
        &table.inherited[ov.overridden[0]]
    };

    // Covariant return: Dog <: Animal conforms, but is not same_type.
    let sub_ret_animal = declared_member(&table, "retAnimal");
    let base_ret_animal = inherited_of("retAnimal");
    assert!(comparer.conforms(sub_ret_animal, base_ret_animal));
    assert!(!comparer.same_type(sub_ret_animal, base_ret_animal));

    // Non-null String <: String? conforms, but same_type is false due to nullability.
    let sub_ret_nullable = declared_member(&table, "retNullable");
    let base_ret_nullable = inherited_of("retNullable");
    assert!(comparer.conforms(sub_ret_nullable, base_ret_nullable));
    assert!(!comparer.same_type(sub_ret_nullable, base_ret_nullable));

    // Nullable String? does NOT conform to non-null String.
    let sub_ret_non_null = declared_member(&table, "retNonNull");
    let base_ret_non_null = inherited_of("retNonNull");
    assert!(!comparer.conforms(sub_ret_non_null, base_ret_non_null));
    assert!(!comparer.same_type(sub_ret_non_null, base_ret_non_null));

    // Unrelated types: Cat does not conform to Dog.
    let sub_ret_cat = declared_member(&table, "retCat");
    assert!(!comparer.conforms(sub_ret_cat, sub_ret_animal));
    assert!(!comparer.same_type(sub_ret_cat, sub_ret_animal));

    // Generic method return alpha-renaming: <U> U matches <T> T.
    let sub_ret_gen = declared_member(&table, "retGeneric");
    let base_ret_gen = inherited_of("retGeneric");
    assert!(comparer.conforms(sub_ret_gen, base_ret_gen));
    assert!(comparer.same_type(sub_ret_gen, base_ret_gen));
    // Non-matching return: Dog does not conform to <T : String> T.
    let base_ret_str_gen = inherited_of("retStringGen");
    assert!(!comparer.conforms(sub_ret_animal, base_ret_str_gen));

    // Unknown / inferred return types (`ty == None`) conservatively return true.
    let sub_ret_inf = declared_member(&table, "retInferred");
    let base_ret_inf = inherited_of("retInferred");
    assert!(base_ret_inf.ty.is_none());
    assert!(comparer.conforms(sub_ret_inf, base_ret_inf));
    assert!(comparer.same_type(sub_ret_inf, base_ret_inf));

    let sub_ret_unknown = declared_member(&table, "retUnknown");
    assert!(sub_ret_unknown.ty.is_none());
    assert!(comparer.conforms(sub_ret_unknown, base_ret_non_null));
    assert!(comparer.same_type(sub_ret_unknown, base_ret_non_null));

    let sub_ret_missing = declared_member(&table, "retMissing");
    assert!(sub_ret_missing.ty.is_none());
    assert!(comparer.conforms(sub_ret_missing, base_ret_non_null));
    assert!(comparer.same_type(sub_ret_missing, base_ret_non_null));

    // Properties: val allows covariance, var requires same_type.
    assert!(comparer.conforms(
        declared_member(&table, "valAnimal"),
        inherited_of("valAnimal")
    ));
    assert!(comparer.conforms(
        declared_member(&table, "varAnimal"),
        inherited_of("varAnimal")
    ));
    assert!(!comparer.same_type(
        declared_member(&table, "varAnimal"),
        inherited_of("varAnimal")
    ));
    assert!(!comparer.same_type(
        declared_member(&table, "varNullable"),
        inherited_of("varNullable")
    ));
    assert!(comparer.same_type(declared_member(&table, "varDog"), inherited_of("varDog")));

    // Generic extension var property alpha-renaming.
    let sub_ext_var = declared_member(&table, "extVar");
    let base_ext_var = inherited_of("extVar");
    assert!(comparer.conforms(sub_ext_var, base_ext_var));
    assert!(comparer.same_type(sub_ext_var, base_ext_var));
}

#[test]
fn comparer_conforms_to_mapped_java_collections_handles_raw_star_variance_nested_and_mismatch() {
    let mut db = TestDb::new();
    add_java_collection_stubs(&mut db);
    db.add_java(
        "package j;\n\
         public class Parent {}\n\
         public class Child extends Parent {}\n\
         public class Unrelated {}\n\
         public class NotMapped<E> {}\n\
         public interface JApi {\n\
             java.util.List<String> exactList();\n\
             java.util.List<String> mutableList();\n\
             java.util.List<String> customSubList();\n\
             java.util.List rawList();\n\
             java.util.List<?> starList();\n\
             java.util.List<String> starOwnList();\n\
             java.util.List<Parent> covList();\n\
             java.util.List<? super Child> contraGood();\n\
             java.util.List<? super Child> contraBad();\n\
             java.util.List<java.util.List<String>> nestedList();\n\
             java.util.Map<String, Integer> mapReturn();\n\
             java.util.Set<String> wrongElemSet();\n\
             NotMapped<String> nonMapped();\n\
         }",
    );
    let (_, kt_file) = db.add_kotlin(
        "interface MyStrList : List<String>\n\
         class Sub : j.JApi {\n\
             override fun exactList(): List<String> = throw RuntimeException()\n\
             override fun mutableList(): MutableList<String> = throw RuntimeException()\n\
             override fun customSubList(): MyStrList = throw RuntimeException()\n\
             override fun rawList(): List<String> = throw RuntimeException()\n\
             override fun starList(): List<String> = throw RuntimeException()\n\
             override fun starOwnList(): List<*> = throw RuntimeException()\n\
             override fun covList(): List<j.Child> = throw RuntimeException()\n\
             override fun contraGood(): List<j.Parent> = throw RuntimeException()\n\
             override fun contraBad(): List<j.Unrelated> = throw RuntimeException()\n\
             override fun nestedList(): List<List<String>> = throw RuntimeException()\n\
             override fun mapReturn(): Map<String, Int> = throw RuntimeException()\n\
             override fun wrongElemSet(): Set<Int> = throw RuntimeException()\n\
             override fun nonMapped(): j.Unrelated = throw RuntimeException()\n\
         }",
    );
    db.seal_workspace();
    let db = db.db();
    let (view, sub_id, table) = table_of(db, kt_file, "", "Sub");
    let mut comparer = Comparer::new(db, view, sub_id);

    let mut check = |name: &str| {
        let ov = overrides_for(&table, name);
        assert_eq!(ov.overridden.len(), 1, "expected 1 override for `{name}`");
        comparer.conforms(
            declared_member(&table, name),
            &table.inherited[ov.overridden[0]],
        )
    };

    assert!(check("exactList"));
    assert!(check("mutableList"));
    assert!(check("customSubList"));
    assert!(check("rawList"));
    assert!(check("starList"));
    assert!(
        !check("starOwnList"),
        "List<*> must NOT conform to java.util.List<String>"
    );
    assert!(check("covList"));
    assert!(check("contraGood"));
    assert!(
        !check("contraBad"),
        "List<Unrelated> must NOT conform to java.util.List<? super Child>"
    );
    assert!(check("nestedList"));
    assert!(check("mapReturn"));
    assert!(
        !check("wrongElemSet"),
        "Set<Int> must NOT conform to java.util.Set<String>"
    );
    assert!(
        !check("nonMapped"),
        "Unrelated must NOT conform to non-mapped Java class"
    );
}

#[test]
fn comparer_treats_incomplete_return_type_hierarchies_as_uncertain() {
    let (db, file) = setup_kt(
        "class Target\n\
         class IncompleteSub : MissingSuper()\n\
         class Box<T>\n\
         interface Base {\n\
             fun direct(): Target\n\
             fun wrapped(): Box<Target>\n\
             var mutableProp: Target\n\
         }\n\
         class Sub : Base {\n\
             override fun direct(): IncompleteSub = IncompleteSub()\n\
             override fun wrapped(): Box<IncompleteSub> = Box()\n\
             override var mutableProp: IncompleteSub = IncompleteSub()\n\
         }",
    );
    let db = db.db();
    let (view, sub_id, table) = table_of(db, file, "", "Sub");
    let mut comparer = Comparer::new(db, view, sub_id);

    let inherited_of = |name: &str| &table.inherited[overrides_for(&table, name).overridden[0]];

    assert!(
        comparer.conforms(declared_member(&table, "direct"), inherited_of("direct")),
        "incomplete hierarchy on return type must make conforms uncertain (true)"
    );
    assert!(
        comparer.conforms(declared_member(&table, "wrapped"), inherited_of("wrapped")),
        "incomplete hierarchy inside type argument must make conforms uncertain (true)"
    );
    assert!(
        comparer.same_type(
            declared_member(&table, "mutableProp"),
            inherited_of("mutableProp")
        ),
        "incomplete hierarchy on var property type must make same_type uncertain (true)"
    );
}

#[test]
fn signature_matching_distinguishes_kind_extension_receiver_param_and_type_param_counts() {
    let (db, file) = setup_kt(
        "class Ctx\n\
         interface Base {\n\
             fun member(x: Int)\n\
             val propOrFun: Int\n\
             fun String.extVsNormal()\n\
             context(c: Ctx) fun ctxVsPlain()\n\
             fun arity(a: Int)\n\
             fun <T> genericCount(x: Int)\n\
         }\n\
         class Sub : Base {\n\
             val member: Int = 0\n\
             fun propOrFun(): Int = 0\n\
             fun extVsNormal(s: String) {}\n\
             fun ctxVsPlain() {}\n\
             fun arity(a: Int, b: Int) {}\n\
             fun <T, U> genericCount(x: Int) {}\n\
         }",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, file, "", "Sub");
    assert!(table.complete);

    for name in [
        "member",
        "propOrFun",
        "extVsNormal",
        "ctxVsPlain",
        "arity",
        "genericCount",
    ] {
        let ov = overrides_for(&table, name);
        assert!(
            ov.overridden.is_empty(),
            "`Sub.{name}` has a different signature shape and must NOT override `Base.{name}`"
        );
        assert!(
            !ov.uncertain,
            "`Sub.{name}` signature mismatch must be definite (not uncertain)"
        );
    }
}

#[test]
fn generic_method_type_parameter_bounds_match_reordered_default_recursive_and_reject_mismatches() {
    let (db, kt_file) = setup_java_and_kt(
        &["package j;\n\
           public interface JGen {\n\
               <T> void javaUnbounded(T x);\n\
           }"],
        "interface A\n\
         interface B\n\
         interface C\n\
         interface KGen {\n\
             fun <T> reordered(x: T) where T : A, T : B\n\
             fun <T : Any?> explicitNullableBound(x: T)\n\
             fun <T> implicitUnbounded(x: T)\n\
             fun <T, U : T> crossRef(t: T, u: U)\n\
             fun <T : A> wrongBound(x: T)\n\
             fun <T> extraBound(x: T) where T : A, T : B\n\
             fun <T : MissingBound> unresolvedBound(x: T)\n\
         }\n\
         class Sub : KGen, j.JGen {\n\
             override fun <U> reordered(x: U) where U : B, U : A {}\n\
             override fun <U> explicitNullableBound(x: U) {}\n\
             override fun <U : Any> implicitUnbounded(x: U) {}\n\
             override fun <U : Any> javaUnbounded(x: U) {}\n\
             override fun <X, Y : X> crossRef(t: X, u: Y) {}\n\
             override fun <U : C> wrongBound(x: U) {}\n\
             override fun <U : A> extraBound(x: U) {}\n\
             override fun <U : A> unresolvedBound(x: U) {}\n\
         }",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, kt_file, "", "Sub");

    assert_eq!(
        overrides_for(&table, "reordered").overridden.len(),
        1,
        "reordered multiple bounds where U : B, U : A must match where T : A, T : B"
    );
    assert_eq!(
        overrides_for(&table, "explicitNullableBound")
            .overridden
            .len(),
        1,
        "explicit `T : Any?` bound must match implicit unbounded `<U>`"
    );
    assert!(
        overrides_for(&table, "implicitUnbounded")
            .overridden
            .is_empty(),
        "Kotlin `<U : Any>` must NOT match Kotlin unbounded `<T>` (Any?)"
    );
    assert!(
        !overrides_for(&table, "implicitUnbounded").uncertain,
        "Kotlin `<U : Any>` vs `<T>` mismatch must be definite"
    );
    assert_eq!(
        overrides_for(&table, "javaUnbounded").overridden.len(),
        1,
        "Kotlin `<U : Any>` MUST match Java unbounded `<T>` (platform Any!)"
    );
    assert_eq!(
        overrides_for(&table, "crossRef").overridden.len(),
        1,
        "cross-referencing bounds `<X, Y : X>` must alpha-rename to match `<T, U : T>`"
    );
    assert!(overrides_for(&table, "wrongBound").overridden.is_empty());
    assert!(!overrides_for(&table, "wrongBound").uncertain);
    assert!(overrides_for(&table, "extraBound").overridden.is_empty());
    assert!(!overrides_for(&table, "extraBound").uncertain);
    assert!(
        overrides_for(&table, "unresolvedBound").uncertain,
        "unresolved type-parameter bound must mark override comparison uncertain"
    );
}

#[test]
fn rigid_type_variables_keep_distinct_class_enclosing_and_method_params_separate() {
    let (db, file) = setup_kt(
        "class Box<X>\n\
         class Wrap<X>\n\
         open class TwoParams<A, B> {\n\
             open fun pick(x: A) {}\n\
             open fun boxed(x: Box<A>) {}\n\
         }\n\
         class SameTwo<A, B> : TwoParams<A, B>() {\n\
             fun pick(x: B) {}\n\
             fun boxed(x: Box<Wrap<A>>) {}\n\
         }\n\
         open class OuterRigid<S> {\n\
             open inner class InnerBase {\n\
                 open fun take(x: Box<S>) {}\n\
             }\n\
             inner class InnerSub : InnerBase() {\n\
                 fun take(x: Box<Wrap<S>>) {}\n\
             }\n\
         }",
    );
    let db = db.db();

    let (_, _, same_two) = table_of(db, file, "", "SameTwo");
    assert!(
        overrides_for(&same_two, "pick").overridden.is_empty(),
        "distinct rigid class type parameters A and B must not match"
    );
    assert!(!overrides_for(&same_two, "pick").uncertain);
    assert!(
        overrides_for(&same_two, "boxed").overridden.is_empty(),
        "Box<Wrap<A>> must not match Box<A>"
    );
    assert!(!overrides_for(&same_two, "boxed").uncertain);

    let view = ClassViewKey::of_file(db, file);
    let outer_id = resolve(db, view, "", "OuterRigid");
    let inner_sub_id =
        declared_nested_type_id_in(db, view, outer_id, "InnerSub").expect("InnerSub");
    let inner_table = override_table(db, view, inner_sub_id);
    assert!(
        overrides_for(&inner_table, "take").overridden.is_empty(),
        "enclosing instance type parameter S must be rigid in InnerSub"
    );
    assert!(!overrides_for(&inner_table, "take").uncertain);
}

#[test]
fn kotlin_strict_nullability_rejects_mismatch_while_java_platform_accepts_both() {
    let (db, kt_file) = setup_java_and_kt(
        &["package j;\n\
           public interface JNull {\n\
               void accept(String s);\n\
               void acceptNullable(String s);\n\
           }"],
        "interface KNull {\n\
             fun kNonNull(s: String)\n\
             fun kNullable(s: String?)\n\
         }\n\
         class Sub : KNull, j.JNull {\n\
             override fun accept(s: String) {}\n\
             override fun acceptNullable(s: String?) {}\n\
             fun kNonNull(s: String?) {}\n\
             fun kNullable(s: String) {}\n\
         }",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, kt_file, "", "Sub");

    assert_eq!(overrides_for(&table, "accept").overridden.len(), 1);
    assert_eq!(overrides_for(&table, "acceptNullable").overridden.len(), 1);
    assert!(
        overrides_for(&table, "kNonNull").overridden.is_empty(),
        "Kotlin String? must NOT override Kotlin String"
    );
    assert!(!overrides_for(&table, "kNonNull").uncertain);
    assert!(
        overrides_for(&table, "kNullable").overridden.is_empty(),
        "Kotlin String must NOT override Kotlin String?"
    );
    assert!(!overrides_for(&table, "kNullable").uncertain);
}

#[test]
fn kotlin_vararg_matches_matching_fixed_array_and_rejects_mismatched_array() {
    let (db, file) = setup_kt(
        "interface Base {\n\
             fun strs(vararg xs: String)\n\
             fun ints(vararg xs: Int)\n\
             fun fixedInts(xs: IntArray)\n\
             fun mismatch(vararg xs: Int)\n\
         }\n\
         class Sub : Base {\n\
             override fun strs(xs: Array<out String>) {}\n\
             override fun ints(xs: IntArray) {}\n\
             override fun fixedInts(vararg xs: Int) {}\n\
             fun mismatch(xs: Array<out Int>) {}\n\
         }",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, file, "", "Sub");

    assert_eq!(overrides_for(&table, "strs").overridden.len(), 1);
    assert_eq!(overrides_for(&table, "ints").overridden.len(), 1);
    assert_eq!(overrides_for(&table, "fixedInts").overridden.len(), 1);
    assert!(
        overrides_for(&table, "mismatch").overridden.is_empty(),
        "Array<out Int> must NOT override vararg Int (IntArray)"
    );
    assert!(!overrides_for(&table, "mismatch").uncertain);
}

#[test]
fn distinct_type_kinds_separate_overloads_without_marking_slots_uncertain() {
    let (db, file) = setup_kt(
        "class Tag\n\
         interface Overloaded<T> {\n\
             fun f(x: () -> Unit)\n\
             fun f(x: suspend () -> Unit)\n\
             fun f(x: Tag.() -> Unit)\n\
             fun f(x: (Int) -> Unit)\n\
             fun f(x: (String) -> Unit)\n\
             fun f(x: () -> Int)\n\
             fun f(x: IntArray)\n\
             fun f(x: LongArray)\n\
             fun f(x: Array<String>)\n\
             fun f(x: Array<Int>)\n\
             fun f(x: Unit)\n\
             fun f(x: Nothing)\n\
             fun f(x: Int)\n\
             fun f(x: String)\n\
             fun f(x: T)\n\
         }\n\
         class Impl<T> : Overloaded<T> {\n\
             override fun f(x: String) {}\n\
         }",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, file, "", "Impl");
    assert!(table.complete);

    let f_slots = slots_for(&table, "f");
    assert_eq!(
        f_slots.len(),
        15,
        "all 15 distinct overload shapes must land in 15 separate slots"
    );
    assert!(
        f_slots.iter().all(|s| !s.uncertain),
        "every pairwise comparison among distinct Function/Array/Unit/Nothing/Primitive/Class/TypeParam shapes must be definitely Different, not Unknown: {f_slots:?}"
    );
    assert_eq!(overrides_for(&table, "f").overridden.len(), 1);
    assert!(!overrides_for(&table, "f").uncertain);
}

#[test]
fn function_type_and_kotlin_function_interface_and_java_arrays_compare_cleanly() {
    let (db, kt_file) = setup_java_and_kt(
        &["package j;\n\
           public interface JArr {\n\
               void take(String[] xs);\n\
               void take(int[] xs);\n\
               void take(long[] xs);\n\
           }"],
        "interface KFn {\n\
             fun call(fn: Function1<String, Int>)\n\
             fun call(fn: String)\n\
             fun call(fn: (Int) -> Int)\n\
         }\n\
         class Sub : KFn, j.JArr {\n\
             override fun call(fn: (String) -> Int) {}\n\
             override fun take(xs: IntArray) {}\n\
         }",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, kt_file, "", "Sub");
    assert!(table.complete);

    // `(String) -> Int` vs `Function1<String, Int>`, `String`, `(Int) -> Int`:
    // Function vs String and Function1<String, Int> vs (Int) -> Int are definitely distinct.
    let call_slots = slots_for(&table, "call");
    assert_eq!(call_slots.len(), 3);
    assert!(
        call_slots.iter().all(|s| !s.uncertain),
        "Function1<String, Int>, String, and (Int) -> Int must be cleanly separated: {call_slots:?}"
    );
    assert_eq!(overrides_for(&table, "call").overridden.len(), 1);
    assert!(!overrides_for(&table, "call").uncertain);

    let take_ov = overrides_for(&table, "take");
    assert_eq!(take_ov.overridden.len(), 1);
    assert!(!take_ov.uncertain);
    let take_slots = slots_for(&table, "take");
    assert_eq!(take_slots.len(), 3);
    assert!(take_slots.iter().all(|s| !s.uncertain));
}
