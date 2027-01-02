// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

// ── SamRule selection and predicates ─────────────────────────────────────────

#[test]
fn sam_rule_of_selects_java_kotlin_and_kotlin_unsealed_across_versions() {
    assert_eq!(SamRule::default(), SamRule::Java);
    assert!(!SamRule::Java.is_kotlin());
    assert!(SamRule::Kotlin.is_kotlin());
    assert!(SamRule::KotlinUnsealed.is_kotlin());

    let unpinned = |kotlin| TargetVersions {
        kotlin,
        kotlin_compiler: None,
        ..Default::default()
    };
    let pinned = |kotlin, compiler| TargetVersions {
        kotlin,
        kotlin_compiler: Some(compiler),
        ..Default::default()
    };
    let rc_2_5 = KotlinCompilerVersion::of_release("2.5.0-RC").expect("valid pre-release");

    let cases: &[(Language, TargetVersions, SamRule, &str)] = &[
        (
            Language::Java,
            TargetVersions::default(),
            SamRule::Java,
            "java default",
        ),
        (
            Language::Java,
            unpinned(KotlinVersion::V2_0),
            SamRule::Java,
            "java with kt 2.0",
        ),
        (
            Language::Java,
            pinned(KotlinVersion::V2_5, KotlinCompilerVersion::new(2, 5, 0)),
            SamRule::Java,
            "java with kotlinc 2.5.0",
        ),
        (
            Language::Kotlin,
            unpinned(KotlinVersion::V2_0),
            SamRule::Kotlin,
            "kotlin 2.0 unpinned predates NoSamConversionToSealedJava",
        ),
        (
            Language::Kotlin,
            unpinned(KotlinVersion::V2_1),
            SamRule::Kotlin,
            "kotlin 2.1 unpinned predates NoSamConversionToSealedJava",
        ),
        (
            Language::Kotlin,
            unpinned(KotlinVersion::V2_2),
            SamRule::KotlinUnsealed,
            "kotlin 2.2 unpinned enables NoSamConversionToSealedJava",
        ),
        (
            Language::Kotlin,
            TargetVersions::default(),
            SamRule::KotlinUnsealed,
            "kotlin default (latest) enables NoSamConversionToSealedJava",
        ),
        (
            Language::Kotlin,
            pinned(KotlinVersion::V2_4, KotlinCompilerVersion::new(2, 4, 20)),
            SamRule::Kotlin,
            "kotlinc 2.4.20 predates NoSamConversionToSealedJava",
        ),
        (
            Language::Kotlin,
            pinned(KotlinVersion::V2_5, rc_2_5),
            SamRule::Kotlin,
            "kotlinc 2.5.0-RC pre-release orders before 2.5.0",
        ),
        (
            Language::Kotlin,
            pinned(KotlinVersion::V2_5, KotlinCompilerVersion::new(2, 5, 0)),
            SamRule::KotlinUnsealed,
            "kotlinc 2.5.0 enables NoSamConversionToSealedJava",
        ),
        (
            Language::Kotlin,
            pinned(KotlinVersion::V2_0, KotlinCompilerVersion::new(2, 5, 10)),
            SamRule::KotlinUnsealed,
            "kotlinc 2.5.10 enables change even at language version 2.0",
        ),
        (
            Language::KotlinScript,
            unpinned(KotlinVersion::V2_1),
            SamRule::Kotlin,
            "kts 2.1 unpinned",
        ),
        (
            Language::KotlinScript,
            pinned(KotlinVersion::V2_4, KotlinCompilerVersion::new(2, 4, 20)),
            SamRule::Kotlin,
            "kts pinned 2.4.20",
        ),
        (
            Language::KotlinScript,
            pinned(KotlinVersion::V2_5, KotlinCompilerVersion::new(2, 5, 0)),
            SamRule::KotlinUnsealed,
            "kts pinned 2.5.0",
        ),
    ];

    for &(lang, ref versions, expected, label) in cases {
        let actual = SamRule::of(lang, versions);
        assert_eq!(actual, expected, "case: {label}");
        assert_eq!(
            actual.is_kotlin(),
            matches!(lang, Language::Kotlin | Language::KotlinScript),
            "is_kotlin: {label}",
        );
    }
}

// ── Non-interface declaration kinds ──────────────────────────────────────────

#[test]
fn java_non_interface_declarations_classify_as_not_interface() {
    let mut db = TestDb::new();
    add_java_core_stubs(&mut db);
    let (_, file) = db.add_java(
        "class PlainClass { void run() {} }\n\
         abstract class AbstractSingle { abstract void run(); }\n\
         enum SingleAbstractEnum {\n\
             A { void run() {} };\n\
             abstract void run();\n\
         }\n\
         record Point(int x, int y) {}\n\
         @interface Marker { int value(); }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    for name in [
        "PlainClass",
        "AbstractSingle",
        "SingleAbstractEnum",
        "Point",
        "Marker",
    ] {
        let tid = resolve(db, view, "", name);
        assert_all_rules(
            db,
            view,
            tid,
            Some(&FunctionalShape::NotInterface),
            SamTarget::NotFunctional,
            name,
        );
    }
}

#[test]
fn kotlin_non_interface_declarations_classify_as_not_interface() {
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin(
        "class KClass { fun run() {} }\n\
         abstract class KAbstract { abstract fun run() }\n\
         enum class KEnum { A { override fun run() {} }; abstract fun run() }\n\
         annotation class KAnno(val value: Int)\n\
         object KObj { fun run() {} }\n\
         class WithCompanion {\n\
             companion object { fun run() {} }\n\
         }\n\
         @JvmInline value class KValue(val raw: Int)\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let with_companion = resolve(db, view, "", "WithCompanion");
    let companion =
        companion_type_id_in(db, view, with_companion).expect("companion object of WithCompanion");

    for (label, tid) in [
        ("KClass", resolve(db, view, "", "KClass")),
        ("KAbstract", resolve(db, view, "", "KAbstract")),
        ("KEnum", resolve(db, view, "", "KEnum")),
        ("KAnno", resolve(db, view, "", "KAnno")),
        ("KObj", resolve(db, view, "", "KObj")),
        ("WithCompanion.Companion", companion),
        ("KValue", resolve(db, view, "", "KValue")),
    ] {
        assert_all_rules(
            db,
            view,
            tid,
            Some(&FunctionalShape::NotInterface),
            SamTarget::NotFunctional,
            label,
        );
    }
}

// ── Error / unresolved declaration kind (regression guard) ───────────────────

#[test]
fn error_decl_kind_returns_none_shape_and_not_functional_sam_target() {
    let mut db = TestDb::new();
    let (_, file) = db.add_java("interface Existing { void run(); }");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let synthetic_error = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("missing.pkg", &["Ghost"]),
    );
    let missing_source = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments("", &["NotDeclaredInFile"]),
    );
    let missing_bytecode = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("absent.lib", &["Missing"]),
    );

    // An error / unresolved TypeId yields `None` from `functional_shape` and
    // `is_functional_interface`, and `SamTarget::NotFunctional` from
    // `sam_target` so SAM conversion does not fire on unresolvable types.
    for (label, tid) in [
        ("DeclOrigin::Error", synthetic_error),
        ("missing DeclOrigin::Source", missing_source),
        ("missing DeclOrigin::Bytecode", missing_bytecode),
    ] {
        assert_all_rules(db, view, tid, None, SamTarget::NotFunctional, label);
    }
}

// ── Java sealed interfaces and Kotlin fun interfaces ─────────────────────────

#[test]
fn java_sealed_interface_admitted_only_under_legacy_kotlin_rule() {
    let mut db = TestDb::new();
    let (_, file) = db.add_java(
        "sealed interface SealedSam permits NonSealedSub, Leaf {\n\
             int compute(int x);\n\
         }\n\
         non-sealed interface NonSealedSub extends SealedSam {}\n\
         final class Leaf implements SealedSam {\n\
             public int compute(int x) { return x; }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let sealed_sam = resolve(db, view, "", "SealedSam");
    let non_sealed_sub = resolve(db, view, "", "NonSealedSub");
    let compute_idx = member_index_named(db, view, sealed_sam, "compute", 1);

    // Java and KotlinUnsealed reject sealed Java interfaces.
    assert_eq!(is_functional_interface(db, view, sealed_sam), Some(false));
    for rule in [SamRule::Java, SamRule::KotlinUnsealed] {
        assert_eq!(
            functional_shape(db, view, sealed_sam, rule),
            Some(FunctionalShape::NotFunInterface),
            "SealedSam under {rule:?}",
        );
        assert_eq!(
            sam_target(db, view, sealed_sam, rule),
            SamTarget::NotFunctional,
            "SealedSam sam_target under {rule:?}",
        );
    }

    // Legacy Kotlin rule admits sealed Java interfaces.
    assert_eq!(
        functional_shape(db, view, sealed_sam, SamRule::Kotlin),
        Some(FunctionalShape::Functional {
            method: (sealed_sam, compute_idx),
            merged: vec![],
        }),
    );
    assert_eq!(
        sam_target(db, view, sealed_sam, SamRule::Kotlin),
        SamTarget::Known {
            arity: 1,
            suspend: false,
        },
    );

    // A `non-sealed` subinterface of a sealed interface is functional under every rule.
    assert_all_rules(
        db,
        view,
        non_sealed_sub,
        Some(&FunctionalShape::Functional {
            method: (sealed_sam, compute_idx),
            merged: vec![],
        }),
        SamTarget::Known {
            arity: 1,
            suspend: false,
        },
        "NonSealedSub",
    );
}

#[test]
fn kotlin_plain_interface_fun_interface_and_script_follow_language_rules() {
    let mut db = TestDb::new();
    let (_, java_file) = db.add_java("interface JavaSingle { int apply(int a, int b); }");
    let (_, kt_file) = db.add_kotlin(
        "interface PlainKt { fun invoke(x: Int): Int }\n\
         fun interface FunKt { fun invoke(x: Int): Int }\n\
         fun interface SuspendFunKt { suspend fun run(a: Int, b: String, c: Boolean): Unit }\n\
         interface PlainSubOfJava : JavaSingle\n\
         fun interface FunSubOfJava : JavaSingle\n\
         sealed interface SealedKt { fun run() }\n",
    );
    let (_, kts_file) = db.add_file_lang(
        "interface ScriptPlain { fun run() }\n\
         fun interface ScriptFun { fun run(x: Int) }\n",
        Language::KotlinScript,
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let java_view = ClassViewKey::of_file(db, java_file);
    let kts_view = ClassViewKey::of_file(db, kts_file);

    let java_single = resolve(db, view, "", "JavaSingle");
    let plain_kt = resolve(db, view, "", "PlainKt");
    let fun_kt = resolve(db, view, "", "FunKt");
    let suspend_fun_kt = resolve(db, view, "", "SuspendFunKt");
    let plain_sub = resolve(db, view, "", "PlainSubOfJava");
    let fun_sub = resolve(db, view, "", "FunSubOfJava");
    let sealed_kt = resolve(db, view, "", "SealedKt");
    let script_plain = resolve(db, kts_view, "", "ScriptPlain");
    let script_fun = resolve(db, kts_view, "", "ScriptFun");

    // Plain Kotlin interface: admitted under Java, rejected under Kotlin rules.
    assert_eq!(is_functional_interface(db, view, plain_kt), Some(true));
    assert_eq!(
        sam_target(db, view, plain_kt, SamRule::Java),
        SamTarget::Known {
            arity: 1,
            suspend: false,
        },
    );
    for rule in KOTLIN_RULES {
        assert_eq!(
            functional_shape(db, view, plain_kt, rule),
            Some(FunctionalShape::NotFunInterface),
            "PlainKt under {rule:?}",
        );
        assert_eq!(
            sam_target(db, view, plain_kt, rule),
            SamTarget::NotFunctional,
            "PlainKt sam_target under {rule:?}",
        );
    }

    // Kotlin `fun interface` and `suspend fun interface`: functional under all rules.
    assert_all_rules(
        db,
        view,
        fun_kt,
        Some(&FunctionalShape::Functional {
            method: (fun_kt, member_index_named(db, view, fun_kt, "invoke", 1)),
            merged: vec![],
        }),
        SamTarget::Known {
            arity: 1,
            suspend: false,
        },
        "FunKt",
    );
    assert_all_rules(
        db,
        view,
        suspend_fun_kt,
        Some(&FunctionalShape::Functional {
            method: (
                suspend_fun_kt,
                member_index_named(db, view, suspend_fun_kt, "run", 3),
            ),
            merged: vec![],
        }),
        SamTarget::Known {
            arity: 3,
            suspend: true,
        },
        "SuspendFunKt",
    );

    // Inheriting a Java SAM into Kotlin still requires `fun` on the Kotlin subinterface.
    let apply_idx = member_index_named(db, java_view, java_single, "apply", 2);
    assert_eq!(
        functional_shape(db, view, plain_sub, SamRule::Java),
        Some(FunctionalShape::Functional {
            method: (java_single, apply_idx),
            merged: vec![],
        }),
    );
    for rule in KOTLIN_RULES {
        assert_eq!(
            functional_shape(db, view, plain_sub, rule),
            Some(FunctionalShape::NotFunInterface),
            "PlainSubOfJava under {rule:?}",
        );
    }
    assert_all_rules(
        db,
        view,
        fun_sub,
        Some(&FunctionalShape::Functional {
            method: (java_single, apply_idx),
            merged: vec![],
        }),
        SamTarget::Known {
            arity: 2,
            suspend: false,
        },
        "FunSubOfJava",
    );

    // Kotlin `sealed interface` without `fun`: rejected under Kotlin rules;
    // `is_sealed_in_java` checks declaring language == Java.
    for rule in KOTLIN_RULES {
        assert_eq!(
            functional_shape(db, view, sealed_kt, rule),
            Some(FunctionalShape::NotFunInterface),
            "SealedKt under {rule:?}",
        );
    }
    assert_eq!(
        sam_target(db, view, sealed_kt, SamRule::Java),
        SamTarget::Known {
            arity: 0,
            suspend: false,
        },
    );

    // KotlinScript (.kts) declarations follow the same Kotlin SAM rules.
    assert_eq!(
        functional_shape(db, kts_view, script_plain, SamRule::Kotlin),
        Some(FunctionalShape::NotFunInterface),
    );
    assert_eq!(
        sam_target(db, kts_view, script_plain, SamRule::Java),
        SamTarget::Known {
            arity: 0,
            suspend: false,
        },
    );
    assert_all_rules(
        db,
        kts_view,
        script_fun,
        Some(&FunctionalShape::Functional {
            method: (
                script_fun,
                member_index_named(db, kts_view, script_fun, "run", 1),
            ),
            merged: vec![],
        }),
        SamTarget::Known {
            arity: 1,
            suspend: false,
        },
        "ScriptFun",
    );
}

#[test]
fn kotlin_function_classes_are_admitted_without_fun_modifier() {
    let mut db = TestDb::new();
    let (_, kt_fn) = db.add_kotlin(
        "package kotlin\n\
         interface Function1<in P1, out R> { operator fun invoke(p1: P1): R }\n\
         interface Function<out R> { fun marker() }\n",
    );
    let (_, kt_jvm_fn) = db.add_kotlin(
        "package kotlin.jvm.functions\n\
         interface Function0<out R> { operator fun invoke(): R }\n",
    );
    let (_, kt_suspend_fn) = db.add_kotlin(
        "package kotlin.coroutines\n\
         interface SuspendFunction2<in P1, in P2, out R> {\n\
             suspend operator fun invoke(p1: P1, p2: P2): R\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, kt_fn);

    let fn1 = resolve(db, view, "kotlin", "Function1");
    let fn_marker = resolve(db, view, "kotlin", "Function");
    let jvm_fn0 = resolve(
        db,
        ClassViewKey::of_file(db, kt_jvm_fn),
        "kotlin.jvm.functions",
        "Function0",
    );
    let suspend_fn2 = resolve(
        db,
        ClassViewKey::of_file(db, kt_suspend_fn),
        "kotlin.coroutines",
        "SuspendFunction2",
    );

    // `kotlin.FunctionN`, `kotlin.jvm.functions.FunctionN`, and
    // `kotlin.coroutines.SuspendFunctionN` are admitted under Kotlin rules without `fun`.
    assert_all_rules(
        db,
        view,
        fn1,
        Some(&FunctionalShape::Functional {
            method: (fn1, 0),
            merged: vec![],
        }),
        SamTarget::Known {
            arity: 1,
            suspend: false,
        },
        "kotlin.Function1",
    );
    assert_all_rules(
        db,
        view,
        jvm_fn0,
        Some(&FunctionalShape::Functional {
            method: (jvm_fn0, 0),
            merged: vec![],
        }),
        SamTarget::Known {
            arity: 0,
            suspend: false,
        },
        "kotlin.jvm.functions.Function0",
    );
    assert_all_rules(
        db,
        view,
        suspend_fn2,
        Some(&FunctionalShape::Functional {
            method: (suspend_fn2, 0),
            merged: vec![],
        }),
        SamTarget::Known {
            arity: 2,
            suspend: true,
        },
        "kotlin.coroutines.SuspendFunction2",
    );

    // `kotlin.Function` (no arity digits) is not a FunctionN class.
    for rule in KOTLIN_RULES {
        assert_eq!(
            functional_shape(db, view, fn_marker, rule),
            Some(FunctionalShape::NotFunInterface),
            "kotlin.Function without arity under {rule:?}",
        );
    }

    // Modeled stdlib-less builtin `kotlin.Function2` has DeclKind::Interface and no members:
    // admitted by `is_kotlin_function_class`, so it reports NoAbstracts rather than NotFunInterface.
    let builtin_fn2 = kotlin_builtin_type_id(db, "Function2").expect("builtin Function2");
    assert_all_rules(
        db,
        ClassViewKey::POOL,
        builtin_fn2,
        Some(&FunctionalShape::NoAbstracts),
        SamTarget::NotFunctional,
        "modeled builtin Function2",
    );
}
