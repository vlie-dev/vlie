// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

// ── Zero, one, and multiple abstract methods ─────────────────────────────────

#[test]
fn zero_abstract_method_interfaces_report_no_abstracts() {
    let mut db = TestDb::new();
    add_java_core_stubs(&mut db);
    let (_, file) = db.add_java(
        "interface Empty {}\n\
         interface OnlyNonAbstract {\n\
             int CONST = 42;\n\
             default void helper() {}\n\
             static void util() {}\n\
             private void secret() {}\n\
             private static void staticSecret() {}\n\
             interface Nested { void nestedAbstract(); }\n\
         }\n\
         interface OnlyObjectMethods {\n\
             boolean equals(Object other);\n\
             int hashCode();\n\
             String toString();\n\
         }\n",
    );
    let (_, kt_file) = db.add_kotlin(
        "fun interface EmptyKtFun {}\n\
         fun interface ConcreteOnlyKtFun {\n\
             fun body(): Int = 1\n\
             private fun helper() {}\n\
             companion object { fun make() {} }\n\
         }\n\
         fun interface AnyMethodsOnlyKtFun {\n\
             override fun equals(other: Any?): Boolean\n\
             override fun hashCode(): Int\n\
             override fun toString(): String\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let java_view = ClassViewKey::of_file(db, file);
    let kt_view = ClassViewKey::of_file(db, kt_file);

    for name in ["Empty", "OnlyNonAbstract", "OnlyObjectMethods"] {
        let tid = resolve(db, java_view, "", name);
        assert_all_rules(
            db,
            java_view,
            tid,
            Some(&FunctionalShape::NoAbstracts),
            SamTarget::NotFunctional,
            name,
        );
    }

    // Nested interface inside OnlyNonAbstract IS functional on its own.
    let only_non_abstract = resolve(db, java_view, "", "OnlyNonAbstract");
    let nested = declared_nested_type_id_in(db, java_view, only_non_abstract, "Nested")
        .expect("OnlyNonAbstract.Nested");
    assert_all_rules(
        db,
        java_view,
        nested,
        Some(&FunctionalShape::Functional {
            method: (nested, 0),
            merged: vec![],
        }),
        SamTarget::Known {
            arity: 0,
            suspend: false,
        },
        "OnlyNonAbstract.Nested",
    );

    for name in ["EmptyKtFun", "ConcreteOnlyKtFun", "AnyMethodsOnlyKtFun"] {
        let tid = resolve(db, kt_view, "", name);
        assert_all_rules(
            db,
            kt_view,
            tid,
            Some(&FunctionalShape::NoAbstracts),
            SamTarget::NotFunctional,
            name,
        );
    }
}

#[test]
fn single_and_multiple_abstract_method_interfaces_classify_accurately() {
    let mut db = TestDb::new();
    add_java_core_stubs(&mut db);
    let (_, file) = db.add_java(
        "interface RunnableLike { void run(); }\n\
         interface ComparatorLike<T> {\n\
             int compare(T a, T b);\n\
             boolean equals(Object obj);\n\
             int hashCode();\n\
             String toString();\n\
             default void ignored() {}\n\
             static void alsoIgnored() {}\n\
         }\n\
         interface TwoDistinct {\n\
             void first();\n\
             void second();\n\
         }\n\
         interface SameNameDifferentArity {\n\
             void f();\n\
             void f(int x);\n\
         }\n\
         interface SameNameSameArityDifferentTypes {\n\
             void f(int x);\n\
             void f(long x);\n\
         }\n\
         interface SingleUnresolvedParam {\n\
             void handle(MissingType x);\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let runnable = resolve(db, view, "", "RunnableLike");
    assert_all_rules(
        db,
        view,
        runnable,
        Some(&FunctionalShape::Functional {
            method: (runnable, 0),
            merged: vec![],
        }),
        SamTarget::Known {
            arity: 0,
            suspend: false,
        },
        "RunnableLike",
    );

    let comp = resolve(db, view, "", "ComparatorLike");
    let compare_idx = member_index_named(db, view, comp, "compare", 2);
    assert_all_rules(
        db,
        view,
        comp,
        Some(&FunctionalShape::Functional {
            method: (comp, compare_idx),
            merged: vec![],
        }),
        SamTarget::Known {
            arity: 2,
            suspend: false,
        },
        "ComparatorLike",
    );

    // Without a collision, a single abstract method with an unresolved parameter type
    // still has known arity and classifies as Functional.
    let unresolved_single = resolve(db, view, "", "SingleUnresolvedParam");
    assert_all_rules(
        db,
        view,
        unresolved_single,
        Some(&FunctionalShape::Functional {
            method: (unresolved_single, 0),
            merged: vec![],
        }),
        SamTarget::Known {
            arity: 1,
            suspend: false,
        },
        "SingleUnresolvedParam",
    );

    for name in [
        "TwoDistinct",
        "SameNameDifferentArity",
        "SameNameSameArityDifferentTypes",
    ] {
        let tid = resolve(db, view, "", name);
        assert_all_rules(
            db,
            view,
            tid,
            Some(&FunctionalShape::SeveralAbstracts),
            SamTarget::NotFunctional,
            name,
        );
    }
}

// ── Object method redeclarations (JLS 9.8) ───────────────────────────────────

#[test]
fn redeclares_object_method_distinguishes_object_signatures_from_non_object_overloads() {
    let mut db = TestDb::new();
    add_java_core_stubs(&mut db);
    let (_, java_file) = db.add_java(
        "interface JavaObjChecks {\n\
             int hashCode();\n\
             int hashCode(int seed);\n\
             String toString();\n\
             String toString(int radix);\n\
             boolean equals(Object o);\n\
             boolean equals(String s);\n\
             boolean equals();\n\
             boolean equals(Object a, Object b);\n\
             boolean equals(UnresolvedParam x);\n\
             int compare(Object a);\n\
             int FIELD = 0;\n\
         }\n\
         interface StringEqualsOnly { boolean equals(String s); }\n\
         interface HashCodeWithArgOnly { int hashCode(int seed); }\n\
         interface ToStringWithArgOnly { String toString(int radix); }\n\
         interface EqualsTwoArgsOnly { boolean equals(Object a, Object b); }\n",
    );
    let (_, kt_file) = db.add_kotlin(
        "interface KotlinObjChecks {\n\
             fun hashCode(): Int\n\
             fun hashCode(seed: Int): Int\n\
             fun toString(): String\n\
             fun equals(other: Any?): Boolean\n\
             fun equals(other: Any): Boolean\n\
             fun equals(other: String): Boolean\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let jv = ClassViewKey::of_file(db, java_file);
    let kv = ClassViewKey::of_file(db, kt_file);

    let j_owner = resolve(db, jv, "", "JavaObjChecks");
    for &(idx, name, expected, label) in &[
        (0u32, "hashCode", true, "hashCode()"),
        (1, "hashCode", false, "hashCode(int)"),
        (2, "toString", true, "toString()"),
        (3, "toString", false, "toString(int)"),
        (4, "equals", true, "equals(Object)"),
        (5, "equals", false, "equals(String)"),
        (6, "equals", false, "equals()"),
        (7, "equals", false, "equals(Object, Object)"),
        (
            8,
            "equals",
            true,
            "equals(UnresolvedParam) defaults to true",
        ),
        (9, "compare", false, "compare(Object)"),
        (10, "FIELD", false, "field member"),
        (99, "equals", false, "out-of-bounds member index"),
    ] {
        assert_eq!(
            redeclares_object_method(db, jv, j_owner, name, idx),
            expected,
            "Java redeclares_object_method: {label}",
        );
    }

    let k_owner = resolve(db, kv, "", "KotlinObjChecks");
    for &(idx, name, expected, label) in &[
        (0u32, "hashCode", true, "Kotlin hashCode()"),
        (1, "hashCode", false, "Kotlin hashCode(Int)"),
        (2, "toString", true, "Kotlin toString()"),
        (3, "equals", true, "Kotlin equals(Any?)"),
        (4, "equals", true, "Kotlin equals(Any)"),
        (5, "equals", false, "Kotlin equals(String)"),
    ] {
        assert_eq!(
            redeclares_object_method(db, kv, k_owner, name, idx),
            expected,
            "Kotlin redeclares_object_method: {label}",
        );
    }

    // End-to-end: non-Object overloads ARE counted as abstract methods.
    for (name, arity) in [
        ("StringEqualsOnly", 1),
        ("HashCodeWithArgOnly", 1),
        ("ToStringWithArgOnly", 1),
        ("EqualsTwoArgsOnly", 2),
    ] {
        let tid = resolve(db, jv, "", name);
        assert_all_rules(
            db,
            jv,
            tid,
            Some(&FunctionalShape::Functional {
                method: (tid, 0),
                merged: vec![],
            }),
            SamTarget::Known {
                arity,
                suspend: false,
            },
            name,
        );
    }
}

// ── Subinterface overrides (default, abstract, static/private, generic) ──────

#[test]
fn subinterface_default_and_abstract_overrides_eliminate_superinterface_methods() {
    let mut db = TestDb::new();
    add_java_core_stubs(&mut db);
    let (_, file) = db.add_java(
        "interface Base {\n\
             void first(String s);\n\
             void second(int n);\n\
         }\n\
         interface DefaultKillsFirst extends Base { default void first(String s) {} }\n\
         interface DefaultKillsBoth extends Base {\n\
             default void first(String s) {}\n\
             default void second(int n) {}\n\
         }\n\
         interface ReAbstracted extends DefaultKillsBoth { void second(int n); }\n\
         interface SingleBase { void act(int x); }\n\
         interface AbstractRedeclare extends SingleBase { void act(int x); }\n\
         interface StaticAndPrivateDoNotOverride extends SingleBase {\n\
             static void act(int x) {}\n\
             private void act() {}\n\
         }\n\
         interface WrongParamDefault extends SingleBase { default void act(long x) {} }\n\
         interface GenericBase<T> { void accept(T value); }\n\
         interface StringBase extends GenericBase<String> {}\n\
         interface DefaultSpecialized extends StringBase { default void accept(String value) {} }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let base = resolve(db, view, "", "Base");
    let single_base = resolve(db, view, "", "SingleBase");
    let second_idx = member_index_named(db, view, base, "second", 1);

    let kills_first = resolve(db, view, "", "DefaultKillsFirst");
    assert_eq!(
        functional_shape(db, view, kills_first, SamRule::Java),
        Some(FunctionalShape::Functional {
            method: (base, second_idx),
            merged: vec![],
        }),
    );

    let kills_both = resolve(db, view, "", "DefaultKillsBoth");
    assert_eq!(
        functional_shape(db, view, kills_both, SamRule::Java),
        Some(FunctionalShape::NoAbstracts),
    );

    let re_abstracted = resolve(db, view, "", "ReAbstracted");
    assert_eq!(
        functional_shape(db, view, re_abstracted, SamRule::Java),
        Some(FunctionalShape::Functional {
            method: (re_abstracted, 0),
            merged: vec![],
        }),
    );

    let abstract_redeclare = resolve(db, view, "", "AbstractRedeclare");
    assert_eq!(
        functional_shape(db, view, abstract_redeclare, SamRule::Java),
        Some(FunctionalShape::Functional {
            method: (abstract_redeclare, 0),
            merged: vec![],
        }),
    );

    for name in ["StaticAndPrivateDoNotOverride", "WrongParamDefault"] {
        let tid = resolve(db, view, "", name);
        assert_eq!(
            functional_shape(db, view, tid, SamRule::Java),
            Some(FunctionalShape::Functional {
                method: (single_base, 0),
                merged: vec![],
            }),
            "{name} must leave SingleBase.act unoverridden",
        );
    }

    let default_specialized = resolve(db, view, "", "DefaultSpecialized");
    assert_eq!(
        functional_shape(db, view, default_specialized, SamRule::Java),
        Some(FunctionalShape::NoAbstracts),
    );
}

#[test]
fn kotlin_subinterface_concrete_override_eliminates_abstract_method() {
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin(
        "interface Base {\n\
             fun first(x: Int): Int\n\
             fun second(s: String)\n\
         }\n\
         fun interface ConcreteFirst : Base {\n\
             override fun first(x: Int): Int = x + 1\n\
         }\n\
         fun interface ConcreteBoth : Base {\n\
             override fun first(x: Int): Int = x\n\
             override fun second(s: String) {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let base = resolve(db, view, "", "Base");
    let second_idx = member_index_named(db, view, base, "second", 1);
    assert_all_rules(
        db,
        view,
        resolve(db, view, "", "ConcreteFirst"),
        Some(&FunctionalShape::Functional {
            method: (base, second_idx),
            merged: vec![],
        }),
        SamTarget::Known {
            arity: 1,
            suspend: false,
        },
        "ConcreteFirst",
    );
    assert_all_rules(
        db,
        view,
        resolve(db, view, "", "ConcreteBoth"),
        Some(&FunctionalShape::NoAbstracts),
        SamTarget::NotFunctional,
        "ConcreteBoth",
    );
}

// ── Cross-language JVM primitive / wrapper override rules ────────────────────

#[test]
fn kotlin_primitive_overrides_java_wrapper_only_on_actual_jvm_override() {
    let mut db = TestDb::new();
    add_java_core_stubs(&mut db);
    let (_, java_file) = db.add_java(
        "interface JavaBoxedInt { void accept(Integer x); }\n\
         interface JavaMixed { void handle(String label, Integer n, Boolean flag); }\n\
         interface JavaSubOfKt extends KotlinPrimInt { void accept(Integer x); }\n",
    );
    let (_, kt_file) = db.add_kotlin(
        "interface KotlinPrimInt { fun accept(x: Int) }\n\
         fun interface KotlinOverridesJava : JavaBoxedInt {\n\
             override fun accept(x: Int)\n\
         }\n\
         fun interface KotlinOverridesJavaMixed : JavaMixed {\n\
             override fun handle(label: String, n: Int, flag: Boolean)\n\
         }\n\
         fun interface KotlinWrongPrim : JavaBoxedInt {\n\
             fun accept(x: Long)\n\
         }\n\
         fun interface UnrelatedBoth : JavaBoxedInt, KotlinPrimInt\n",
    );
    db.seal_workspace();
    let db = db.db();
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let java_view = ClassViewKey::of_file(db, java_file);

    let kt_overrides = resolve(db, kt_view, "", "KotlinOverridesJava");
    let kt_overrides_mixed = resolve(db, kt_view, "", "KotlinOverridesJavaMixed");
    assert_all_rules(
        db,
        kt_view,
        kt_overrides,
        Some(&FunctionalShape::Functional {
            method: (kt_overrides, 0),
            merged: vec![],
        }),
        SamTarget::Known {
            arity: 1,
            suspend: false,
        },
        "KotlinOverridesJava",
    );
    assert_all_rules(
        db,
        kt_view,
        kt_overrides_mixed,
        Some(&FunctionalShape::Functional {
            method: (kt_overrides_mixed, 0),
            merged: vec![],
        }),
        SamTarget::Known {
            arity: 3,
            suspend: false,
        },
        "KotlinOverridesJavaMixed",
    );

    // Two unrelated inherited interfaces (`JavaBoxedInt`, `KotlinPrimInt`) do NOT merge:
    // JVM signatures differ (`Integer` vs `int`) and neither overrides the other.
    assert_all_rules(
        db,
        kt_view,
        resolve(db, kt_view, "", "UnrelatedBoth"),
        Some(&FunctionalShape::SeveralAbstracts),
        SamTarget::NotFunctional,
        "UnrelatedBoth",
    );

    // Wrong primitive (`Long` vs `Integer`) and reverse direction (Java overriding Kotlin) do NOT match.
    assert_eq!(
        functional_shape(
            db,
            kt_view,
            resolve(db, kt_view, "", "KotlinWrongPrim"),
            SamRule::Kotlin,
        ),
        Some(FunctionalShape::SeveralAbstracts),
    );
    assert_eq!(
        functional_shape(
            db,
            java_view,
            resolve(db, java_view, "", "JavaSubOfKt"),
            SamRule::Java,
        ),
        Some(FunctionalShape::SeveralAbstracts),
    );
}

#[test]
fn non_jvm_target_platform_does_not_apply_kotlin_primitive_wrapper_override() {
    let mut db = TestDb::new();
    let (_, int_file) = db.add_java("package java.lang; public final class Integer {}");
    let (_, java_file) = db.add_java("interface JavaBoxed { void accept(Integer x); }");
    let (_, kt_file) = db.add_kotlin(
        "fun interface KtSub : JavaBoxed {\n\
             override fun accept(x: Int)\n\
         }\n",
    );
    db.seal_workspace();

    let js_comp = CompilationId {
        module: "app".into(),
        name: "jsMain".into(),
    };
    let table = FileCompilations::builder(
        BTreeMap::from([
            (int_file, js_comp.clone()),
            (java_file, js_comp.clone()),
            (kt_file, js_comp.clone()),
        ]),
        BTreeMap::from([(
            js_comp,
            Compilation {
                target_platform: TargetPlatform::Js,
                ..Default::default()
            },
        )]),
    )
    .new(db.db());
    db.db_mut().set_file_compilations(table);

    let db = db.db();
    let js_view = ClassViewKey::of_file(db, kt_file);
    assert!(!js_view.target_platform(db).uses_jvm());
    let kt_sub = resolve(db, js_view, "", "KtSub");
    assert_eq!(
        functional_shape(db, js_view, kt_sub, SamRule::Kotlin),
        Some(FunctionalShape::SeveralAbstracts),
    );
}
