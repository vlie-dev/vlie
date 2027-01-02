// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

// ── Diamond inheritance & override-equivalent merging (JLS 9.9) ──────────────

#[test]
fn diamond_and_multi_superinterface_override_equivalent_methods_merge() {
    let mut db = TestDb::new();
    add_java_core_stubs(&mut db);
    let (_, file) = db.add_java(
        "interface Top { void run(String s); }\n\
         interface Left extends Top {}\n\
         interface Right extends Top {}\n\
         interface Diamond extends Left, Right {}\n\
         interface LeftDefault extends Top { default void run(String s) {} }\n\
         interface DiamondWithDefault extends LeftDefault, Right {}\n\
         interface LeftRedecl extends Top { void run(String s); }\n\
         interface RightRedecl extends Top { void run(String s); }\n\
         interface DiamondBothRedecl extends LeftRedecl, RightRedecl {}\n\
         interface A { void go(int x); }\n\
         interface B { void go(int x); }\n\
         interface C { void go(int x); }\n\
         interface Triple extends A, B, C {}\n\
         interface GenA<T> { void send(T x); }\n\
         interface GenB<U> { void send(U x); }\n\
         interface ParamMerge extends GenA<String>, GenB<String> {}\n\
         interface ParamDiverge extends GenA<String>, GenB<Integer> {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let top = resolve(db, view, "", "Top");
    let left_redecl = resolve(db, view, "", "LeftRedecl");
    let right_redecl = resolve(db, view, "", "RightRedecl");
    let a = resolve(db, view, "", "A");
    let b = resolve(db, view, "", "B");
    let c = resolve(db, view, "", "C");
    let gen_a = resolve(db, view, "", "GenA");
    let gen_b = resolve(db, view, "", "GenB");

    assert_eq!(
        functional_shape(db, view, resolve(db, view, "", "Diamond"), SamRule::Java),
        Some(FunctionalShape::Functional {
            method: (top, 0),
            merged: vec![],
        }),
    );
    assert_eq!(
        functional_shape(
            db,
            view,
            resolve(db, view, "", "DiamondWithDefault"),
            SamRule::Java,
        ),
        Some(FunctionalShape::NoAbstracts),
    );
    assert_eq!(
        functional_shape(
            db,
            view,
            resolve(db, view, "", "DiamondBothRedecl"),
            SamRule::Java,
        ),
        Some(FunctionalShape::Functional {
            method: (left_redecl, 0),
            merged: vec![(right_redecl, 0)],
        }),
    );
    assert_eq!(
        functional_shape(db, view, resolve(db, view, "", "Triple"), SamRule::Java),
        Some(FunctionalShape::Functional {
            method: (a, 0),
            merged: vec![(b, 0), (c, 0)],
        }),
    );
    assert_eq!(
        functional_shape(db, view, resolve(db, view, "", "ParamMerge"), SamRule::Java),
        Some(FunctionalShape::Functional {
            method: (gen_a, 0),
            merged: vec![(gen_b, 0)],
        }),
    );
    assert_eq!(
        functional_shape(
            db,
            view,
            resolve(db, view, "", "ParamDiverge"),
            SamRule::Java,
        ),
        Some(FunctionalShape::SeveralAbstracts),
    );
}

// ── REGRESSION 1: suspend vs non-suspend methods must NOT merge ──────────────

#[test]
fn suspend_and_non_suspend_methods_with_same_signature_do_not_merge_or_override() {
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin(
        "interface PlainA { fun f(x: Int) }\n\
         interface SuspendB { suspend fun f(x: Int) }\n\
         fun interface MixedInherited : PlainA, SuspendB\n\
         fun interface SuspendSubOfPlain : PlainA { suspend fun f(x: Int) }\n\
         fun interface PlainSubOfSuspend : SuspendB { fun f(x: Int) }\n\
         interface SuspendA { suspend fun f(x: Int) }\n\
         fun interface BothSuspend : SuspendA, SuspendB\n\
         fun interface DefaultSuspendOnSuspend : SuspendA {\n\
             override suspend fun f(x: Int) {}\n\
         }\n\
         fun interface DefaultSuspendOnPlain : PlainA {\n\
             suspend fun f(x: Int) {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let plain_a = resolve(db, view, "", "PlainA");
    let suspend_a = resolve(db, view, "", "SuspendA");
    let suspend_b = resolve(db, view, "", "SuspendB");

    // Regression 1: `fun f(x: Int)` and `suspend fun f(x: Int)` must NEVER merge or override.
    for name in ["MixedInherited", "SuspendSubOfPlain", "PlainSubOfSuspend"] {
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

    // Two `suspend` methods with identical signatures DO merge and report `suspend: true`.
    assert_all_rules(
        db,
        view,
        resolve(db, view, "", "BothSuspend"),
        Some(&FunctionalShape::Functional {
            method: (suspend_a, 0),
            merged: vec![(suspend_b, 0)],
        }),
        SamTarget::Known {
            arity: 1,
            suspend: true,
        },
        "BothSuspend",
    );

    // Concrete `suspend` overrides abstract `suspend`, but leaves non-`suspend` abstract alive.
    assert_eq!(
        functional_shape(
            db,
            view,
            resolve(db, view, "", "DefaultSuspendOnSuspend"),
            SamRule::Kotlin,
        ),
        Some(FunctionalShape::NoAbstracts),
    );
    assert_all_rules(
        db,
        view,
        resolve(db, view, "", "DefaultSuspendOnPlain"),
        Some(&FunctionalShape::Functional {
            method: (plain_a, 0),
            merged: vec![],
        }),
        SamTarget::Known {
            arity: 1,
            suspend: false,
        },
        "DefaultSuspendOnPlain",
    );
}

// ── REGRESSION 2: same erasure with incompatible generic signatures ──────────

#[test]
fn distinct_superinterfaces_with_same_erasure_and_incompatible_generics_do_not_merge() {
    let mut db = TestDb::new();
    add_java_core_stubs(&mut db);
    let (_, file) = db.add_java(
        "import java.util.List;\n\
         interface A { void f(List<String> x); }\n\
         interface B { void f(List<Integer> x); }\n\
         interface Incompatible extends A, B {}\n\
         interface A2 { void f(List<String> x); }\n\
         interface Compatible extends A, A2 {}\n\
         interface RawB { void f(List x); }\n\
         interface RawCompatible extends A, RawB {}\n\
         interface GenMethodA { <T> void g(List<T> x); }\n\
         interface GenMethodB { <U> void g(List<U> x); }\n\
         interface GenAlphaEquiv extends GenMethodA, GenMethodB {}\n\
         interface BoundedA { <T extends String> void h(T x); }\n\
         interface BoundedB { <U extends Integer> void h(U x); }\n\
         interface BoundedIncompatible extends BoundedA, BoundedB {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let a = resolve(db, view, "", "A");
    let a2 = resolve(db, view, "", "A2");
    let raw_b = resolve(db, view, "", "RawB");
    let gen_a = resolve(db, view, "", "GenMethodA");
    let gen_b = resolve(db, view, "", "GenMethodB");

    // Regression 2: `List<String>` and `List<Integer>` share erasure `java.util.List`
    // but are NOT override-equivalent (JLS 8.4.2, 9.8).
    assert_all_rules(
        db,
        view,
        resolve(db, view, "", "Incompatible"),
        Some(&FunctionalShape::SeveralAbstracts),
        SamTarget::NotFunctional,
        "Incompatible",
    );

    // Identical generics, raw subsignature, and alpha-equivalent method type params merge.
    assert_eq!(
        functional_shape(db, view, resolve(db, view, "", "Compatible"), SamRule::Java),
        Some(FunctionalShape::Functional {
            method: (a, 0),
            merged: vec![(a2, 0)],
        }),
    );
    assert_eq!(
        functional_shape(
            db,
            view,
            resolve(db, view, "", "RawCompatible"),
            SamRule::Java,
        ),
        Some(FunctionalShape::Functional {
            method: (a, 0),
            merged: vec![(raw_b, 0)],
        }),
    );
    assert_eq!(
        functional_shape(
            db,
            view,
            resolve(db, view, "", "GenAlphaEquiv"),
            SamRule::Java,
        ),
        Some(FunctionalShape::Functional {
            method: (gen_a, 0),
            merged: vec![(gen_b, 0)],
        }),
    );
    assert_eq!(
        functional_shape(
            db,
            view,
            resolve(db, view, "", "BoundedIncompatible"),
            SamRule::Java,
        ),
        Some(FunctionalShape::SeveralAbstracts),
    );
}

// ── Same-owner generic methods colliding in parameterized subinterface ───────

#[test]
fn same_owner_generic_methods_merge_only_when_subinterface_substitutes_identically() {
    let mut db = TestDb::new();
    add_java_core_stubs(&mut db);
    let (_, file) = db.add_java(
        "import java.util.List;\n\
         interface Pair<A, B> {\n\
             void f(A x);\n\
             void f(B x);\n\
         }\n\
         interface Same extends Pair<String, String> {}\n\
         interface Diff extends Pair<String, Integer> {}\n\
         interface PairLists<A, B> {\n\
             void f(List<A> x);\n\
             void f(List<B> x);\n\
         }\n\
         interface SameLists extends PairLists<String, String> {}\n\
         interface DiffLists extends PairLists<String, Integer> {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let pair = resolve(db, view, "", "Pair");
    let pair_lists = resolve(db, view, "", "PairLists");

    assert_eq!(
        functional_shape(db, view, pair, SamRule::Java),
        Some(FunctionalShape::SeveralAbstracts),
    );
    assert_all_rules(
        db,
        view,
        resolve(db, view, "", "Same"),
        Some(&FunctionalShape::Functional {
            method: (pair, 0),
            merged: vec![(pair, 1)],
        }),
        SamTarget::Known {
            arity: 1,
            suspend: false,
        },
        "Same extends Pair<String, String>",
    );
    assert_all_rules(
        db,
        view,
        resolve(db, view, "", "Diff"),
        Some(&FunctionalShape::SeveralAbstracts),
        SamTarget::NotFunctional,
        "Diff extends Pair<String, Integer>",
    );
    assert_eq!(
        functional_shape(db, view, resolve(db, view, "", "SameLists"), SamRule::Java),
        Some(FunctionalShape::Functional {
            method: (pair_lists, 0),
            merged: vec![(pair_lists, 1)],
        }),
    );
    assert_eq!(
        functional_shape(db, view, resolve(db, view, "", "DiffLists"), SamRule::Java),
        Some(FunctionalShape::SeveralAbstracts),
    );
}

// ── Cyclic hierarchies and unreadable signature fallbacks ────────────────────

#[test]
fn cyclic_superinterface_hierarchies_yield_none_and_sam_target_unknown() {
    let mut db = TestDb::new();
    let (_, java_file) = db.add_java(
        "interface CycleA extends CycleB { void run(); }\n\
         interface CycleB extends CycleA {}\n\
         interface SelfCycle extends SelfCycle { void run(); }\n\
         interface AcyclicRoot extends CycleA {}\n\
         interface Three1 extends Three2 { void run(); }\n\
         interface Three2 extends Three3 {}\n\
         interface Three3 extends Three1 {}\n\
         sealed interface SealedCycleA extends SealedCycleB permits SealedCycleB {\n\
             void run();\n\
         }\n\
         non-sealed interface SealedCycleB extends SealedCycleA {}\n",
    );
    let (_, kt_file) = db.add_kotlin(
        "fun interface KtCycleA : KtCycleB { fun run() }\n\
         interface KtCycleB : KtCycleA\n",
    );
    db.seal_workspace();
    let db = db.db();
    let jv = ClassViewKey::of_file(db, java_file);
    let kv = ClassViewKey::of_file(db, kt_file);

    for name in ["CycleA", "CycleB", "SelfCycle", "AcyclicRoot", "Three1"] {
        let tid = resolve(db, jv, "", name);
        assert_all_rules(db, jv, tid, None, SamTarget::Unknown, name);
    }

    // Rule gating precedes cycle walking: sealed cyclic Java interface is rejected
    // by Java / KotlinUnsealed, while legacy Kotlin admits it and detects the cycle.
    let sealed_cycle = resolve(db, jv, "", "SealedCycleA");
    for rule in [SamRule::Java, SamRule::KotlinUnsealed] {
        assert_eq!(
            functional_shape(db, jv, sealed_cycle, rule),
            Some(FunctionalShape::NotFunInterface),
            "SealedCycleA under {rule:?}",
        );
        assert_eq!(
            sam_target(db, jv, sealed_cycle, rule),
            SamTarget::NotFunctional,
            "SealedCycleA sam_target under {rule:?}",
        );
    }
    assert_eq!(
        functional_shape(db, jv, sealed_cycle, SamRule::Kotlin),
        None,
    );
    assert_eq!(
        sam_target(db, jv, sealed_cycle, SamRule::Kotlin),
        SamTarget::Unknown,
    );

    let kt_cycle = resolve(db, kv, "", "KtCycleA");
    assert_all_rules(db, kv, kt_cycle, None, SamTarget::Unknown, "KtCycleA");
}

#[test]
fn colliding_methods_with_unreadable_erasure_yield_unknown() {
    let mut db = TestDb::new();
    let (_, file) = db.add_java(
        "interface MissingA { void f(NoSuchType x); }\n\
         interface MissingB { void f(NoSuchType x); }\n\
         interface BothMissing extends MissingA, MissingB {}\n\
         interface DefaultMissing extends MissingA {\n\
             default void f(NoSuchType x) {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    for name in ["BothMissing", "DefaultMissing"] {
        let tid = resolve(db, view, "", name);
        assert_all_rules(db, view, tid, None, SamTarget::Unknown, name);
    }
}
