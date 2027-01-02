// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `adapt_explicit_java_type_args` and owner composition.

use super::*;

// ============================================================================
// Part 3: `adapt_explicit_java_type_args`
// ============================================================================

#[test]
fn adapt_explicit_java_type_args_guards_for_kotlin_callee_java_reader_and_kotlin_2_4_plus() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_COLLECTIONS_STUBS);
    let (_, kt_file) = tdb.add_kotlin("fun call() {}\n");
    let (_, java_file) = tdb.add_java("package reader; public class J {}\n");
    tdb.seal_workspace();

    // Default (Kotlin 2.5): DontMakeExplicitNullableJavaTypeArgumentsFlexible enabled -> no-op.
    {
        let db = tdb.db();
        let fim = fim_of(db, kt_file);
        let ctx = scope(db, kt_file, &fim);
        let witnesses = [
            builtin(db, ctx.view, "String").or_null(db),
            builtin(db, ctx.view, "Int"),
        ];
        assert_eq!(
            adapt_explicit_java_type_args(ctx, true, &witnesses),
            witnesses
        );
    }

    // Kotlin 2.4: feature enabled by default -> no-op.
    set_target_versions(
        &mut tdb,
        kt_file,
        TargetVersions {
            kotlin: KotlinVersion::V2_4,
            ..TargetVersions::default()
        },
    );
    {
        let db = tdb.db();
        let fim = fim_of(db, kt_file);
        let ctx = scope(db, kt_file, &fim);
        let str_null = builtin(db, ctx.view, "String").or_null(db);
        assert_eq!(
            adapt_explicit_java_type_args(ctx, true, &[str_null]),
            [str_null]
        );
    }

    // Kotlin 2.3: callee_is_java == false and Java reader are both no-ops.
    set_target_versions(
        &mut tdb,
        kt_file,
        TargetVersions {
            kotlin: KotlinVersion::V2_3,
            ..TargetVersions::default()
        },
    );
    set_target_versions(
        &mut tdb,
        java_file,
        TargetVersions {
            kotlin: KotlinVersion::V2_3,
            ..TargetVersions::default()
        },
    );
    let db = tdb.db();
    let kt_fim = fim_of(db, kt_file);
    let kt_ctx = scope(db, kt_file, &kt_fim);
    let str_null = builtin(db, kt_ctx.view, "String").or_null(db);
    assert_eq!(
        adapt_explicit_java_type_args(kt_ctx, false, &[str_null]),
        [str_null]
    );

    let java_fim = fim_of(db, java_file);
    let java_ctx = scope(db, java_file, &java_fim);
    assert_eq!(
        adapt_explicit_java_type_args(java_ctx, true, &[str_null]),
        [str_null]
    );
}

#[test]
fn adapt_explicit_java_type_args_makes_nullable_flexible_with_explicit_type_arg_warning() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_COLLECTIONS_STUBS);
    tdb.add_java(JAVA_UTIL_COLLECTIONS_STUBS);
    let (_, kt_file) = tdb.add_kotlin("class Holder<T>\n");
    tdb.seal_workspace();

    set_target_versions(
        &mut tdb,
        kt_file,
        TargetVersions {
            kotlin: KotlinVersion::V2_3,
            ..TargetVersions::default()
        },
    );

    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);
    let holder = class_id(db, ctx.view, "", "Holder");
    let str_nn = builtin(db, ctx.view, "String");
    let str_null = str_nn.or_null(db);
    let str_flex = str_nn.with_top_nullability(db, Nullability::Unknown);
    let int_null = builtin(db, ctx.view, "Int").or_null(db);
    let list_null = applied(
        db,
        kt_builtin(db, ctx.view, "List"),
        &[TypeArg::Invariant(str_null)],
        None,
        Nullability::Nullable,
    );
    let list_flex_inner_null = applied(
        db,
        kt_builtin(db, ctx.view, "List"),
        &[TypeArg::Invariant(str_null)],
        None,
        Nullability::Unknown,
    );
    let tp_null = Type::new(
        db,
        TypeKind::TypeParam {
            owner: holder,
            index: 0,
        },
        Nullability::Nullable,
    );
    let fn_null = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([str_nn]),
            ret: str_nn,
            suspend: false,
        },
        Nullability::Nullable,
    );
    let never_null = Type::null_type(db);
    let prim_int = Type::new_primitive(db, PrimitiveType::Int);
    let unit = Type::new_unit(db);
    let err = Type::new_error(db);

    assert!(adapt_explicit_java_type_args(ctx, true, &[]).is_empty());

    let witnesses = [
        str_nn,
        str_null,
        str_flex,
        int_null,
        list_null,
        list_flex_inner_null,
        tp_null,
        fn_null,
        never_null,
        prim_int,
        unit,
        err,
    ];
    let adapted = adapt_explicit_java_type_args(ctx, true, &witnesses);
    assert_eq!(adapted.len(), witnesses.len());

    for &slot in &[0usize, 2, 5, 9, 10, 11] {
        assert_eq!(adapted[slot], witnesses[slot], "unchanged slot {slot}");
    }
    for &slot in &[1usize, 3, 4, 6, 7, 8] {
        let orig = witnesses[slot];
        let got = adapted[slot];
        assert_eq!(got.nullability(db), Nullability::Unknown, "slot {slot}");
        assert_eq!(
            got.warning_enhancement(db),
            Some(WarningEnhancement {
                ty: orig,
                origin: WarningEnhancementOrigin::ExplicitTypeArgument,
            }),
            "slot {slot}"
        );
        assert_eq!(got.enhanced_for_warning(db), orig, "slot {slot}");
        assert_eq!(
            got.enhanced_for_warning_with_origin(
                db,
                WarningEnhancementOrigin::ExplicitTypeArgument
            ),
            orig,
            "slot {slot}"
        );
        assert_eq!(
            got.enhanced_for_warning_with_origin(db, WarningEnhancementOrigin::JavaAnnotation)
                .nullability(db),
            Nullability::Unknown,
            "slot {slot}"
        );
    }

    let TypeKind::Applied { args, .. } = adapted[4].kind(db) else {
        panic!("expected Applied list");
    };
    assert_eq!(args[0], TypeArg::Invariant(str_null));
}

#[test]
fn adapt_explicit_java_type_args_respects_feature_switches_progressive_and_compiler_version() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_COLLECTIONS_STUBS);
    let (_, kt_file) = tdb.add_kotlin("fun call() {}\n");
    tdb.seal_workspace();

    // (args, compiler_version, expected_nullability, expects_warning)
    let cases: &[(&[&str], Option<KotlinCompilerVersion>, Nullability, bool)] = &[
        // Kotlin 2.4 with feature explicitly disabled -> adapts with warning.
        (
            &[
                "-language-version=2.4",
                "-XXLanguage:-DontMakeExplicitNullableJavaTypeArgumentsFlexible",
            ],
            Some(KotlinCompilerVersion::new(2, 4, 0)),
            Nullability::Unknown,
            true,
        ),
        // Kotlin 2.2 with feature explicitly enabled -> stays Nullable, no warning.
        (
            &[
                "-language-version=2.2",
                "-XXLanguage:+DontMakeExplicitNullableJavaTypeArgumentsFlexible",
            ],
            Some(KotlinCompilerVersion::new(2, 2, 0)),
            Nullability::Nullable,
            false,
        ),
        // Kotlin 2.3 with -progressive does not enable Language-kind feature -> adapts with warning.
        (
            &["-language-version=2.3", "-progressive"],
            Some(KotlinCompilerVersion::new(2, 3, 20)),
            Nullability::Unknown,
            true,
        ),
        // Kotlinc 2.1.20 (before 2.2.0 KotlincChange) -> flexible Unknown, NO warning enhancement.
        (
            &["-language-version=2.1"],
            Some(KotlinCompilerVersion::new(2, 1, 20)),
            Nullability::Unknown,
            false,
        ),
        // Kotlinc 2.2.0 at language version 2.1 -> flexible Unknown WITH warning enhancement.
        (
            &["-language-version=2.1"],
            Some(KotlinCompilerVersion::new(2, 2, 0)),
            Nullability::Unknown,
            true,
        ),
    ];

    for &(args, compiler_version, exp_null, exp_warn) in cases {
        set_kotlinc(&mut tdb, args, compiler_version);
        let db = tdb.db();
        let fim = fim_of(db, kt_file);
        let ctx = scope(db, kt_file, &fim);
        let str_null = builtin(db, ctx.view, "String").or_null(db);
        let adapted = adapt_explicit_java_type_args(ctx, true, &[str_null]);
        assert_eq!(adapted[0].nullability(db), exp_null, "{args:?}");
        let expected_warn = exp_warn.then_some(WarningEnhancement {
            ty: str_null,
            origin: WarningEnhancementOrigin::ExplicitTypeArgument,
        });
        assert_eq!(
            adapted[0].warning_enhancement(db),
            expected_warn,
            "{args:?}"
        );
    }

    // Direct TargetVersions with KotlinFeatures::from_compiler_args disabling feature at 2.5.
    let mut tdb2 = TestDb::new();
    tdb2.add_java(JAVA_COLLECTIONS_STUBS);
    let (_, kt2) = tdb2.add_kotlin("fun call() {}\n");
    tdb2.seal_workspace();
    set_target_versions(
        &mut tdb2,
        kt2,
        TargetVersions {
            kotlin: KotlinVersion::V2_5,
            kotlin_features: KotlinFeatures::from_compiler_args(&[
                "-XXLanguage:-DontMakeExplicitNullableJavaTypeArgumentsFlexible",
            ]),
            kotlin_compiler: Some(KotlinCompilerVersion::new(2, 5, 0)),
            ..TargetVersions::default()
        },
    );
    let db = tdb2.db();
    let fim = fim_of(db, kt2);
    let ctx = scope(db, kt2, &fim);
    let str_null = builtin(db, ctx.view, "String").or_null(db);
    let adapted = adapt_explicit_java_type_args(ctx, true, &[str_null]);
    assert_eq!(adapted[0].nullability(db), Nullability::Unknown);
    assert_eq!(
        adapted[0].warning_enhancement(db),
        Some(WarningEnhancement {
            ty: str_null,
            origin: WarningEnhancementOrigin::ExplicitTypeArgument,
        })
    );
}

#[test]
fn adapt_explicit_java_type_args_replaces_existing_warning_on_nullable_witness() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_COLLECTIONS_STUBS);
    tdb.add_java(JAVA_UTIL_COLLECTIONS_STUBS);
    let (_, kt_file) = tdb.add_kotlin("fun call() {}\n");
    tdb.seal_workspace();

    set_target_versions(
        &mut tdb,
        kt_file,
        TargetVersions {
            kotlin: KotlinVersion::V2_3,
            kotlin_compiler: Some(KotlinCompilerVersion::new(2, 3, 0)),
            ..TargetVersions::default()
        },
    );

    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);
    let str_nn = builtin(db, ctx.view, "String");
    let j_list = applied(
        db,
        class_id(db, ctx.view, "java.util", "List"),
        &[TypeArg::Invariant(str_nn)],
        None,
        Nullability::Nullable,
    );
    let ro_list = applied(
        db,
        kt_builtin(db, ctx.view, "List"),
        &[TypeArg::Invariant(str_nn)],
        None,
        Nullability::Nullable,
    );
    let annotated_witness =
        j_list.with_warning_enhancement(db, ro_list, WarningEnhancementOrigin::JavaAnnotation);

    let adapted = adapt_explicit_java_type_args(ctx, true, &[annotated_witness]);
    let got = adapted[0];
    assert_eq!(got.nullability(db), Nullability::Unknown);
    assert_eq!(
        got.without_warning_enhancement(db),
        j_list.with_top_nullability(db, Nullability::Unknown)
    );
    assert_eq!(
        got.warning_enhancement(db),
        Some(WarningEnhancement {
            ty: annotated_witness,
            origin: WarningEnhancementOrigin::ExplicitTypeArgument,
        })
    );
}

#[test]
fn explicit_type_args_compose_with_source_and_bytecode_null_marked_owners() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_COLLECTIONS_STUBS);
    tdb.add_java(JAVA_UTIL_COLLECTIONS_STUBS);
    tdb.add_java(JSPECIFY_STUBS);
    tdb.add_java(
        "\
package p;
import org.jspecify.annotations.NullMarked;
@NullMarked
public class SourceGeneric<T> {
    public T identity(T value) { return value; }
}
",
    );
    let (_, kt_file) = tdb.add_kotlin("fun call() {}\n");
    tdb.seal_workspace();

    let bin_bytes = ClassFileBuilder::build(
        &ClassSpec::new("p/BytecodeGeneric")
            .major(52)
            .anns(&[AnnSpec::vis("Lorg/jspecify/annotations/NullMarked;")])
            .methods(&[MethodSpec::new(
                "identity",
                "(Ljava/lang/Object;)Ljava/lang/Object;",
            )]),
    );
    mount_classes(&mut tdb, &[("p/BytecodeGeneric", bin_bytes)]);
    set_kotlinc(
        &mut tdb,
        &["-language-version=2.3"],
        Some(KotlinCompilerVersion::new(2, 3, 20)),
    );

    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);

    let src_owner = class_id(db, ctx.view, "p", "SourceGeneric");
    let bin_owner = classpath_type_id(db, "p", "BytecodeGeneric").expect("BytecodeGeneric");
    assert!(java_null_marked(db, ctx.view, src_owner));
    assert!(java_null_marked(db, ctx.view, bin_owner));
    assert_eq!(fqn_dotted(db, src_owner), "p.SourceGeneric");
    assert_eq!(fqn_dotted(db, bin_owner), "p.BytecodeGeneric");

    let str_null = builtin(db, ctx.view, "String").or_null(db);
    let adapted = adapt_explicit_java_type_args(ctx, true, &[str_null]);
    assert_eq!(adapted[0].nullability(db), Nullability::Unknown);
    assert_eq!(
        adapted[0].warning_enhancement(db),
        Some(WarningEnhancement {
            ty: str_null,
            origin: WarningEnhancementOrigin::ExplicitTypeArgument,
        })
    );

    for owner in [src_owner, bin_owner] {
        let idx = type_decl_in(db, ctx.view, owner)
            .members(db)
            .iter()
            .find(|m| m.name.as_str() == "identity")
            .expect("identity")
            .member_index;
        let tp_flex = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::Unknown,
        );
        let mut params = [tp_flex];
        let mut ret = Some(tp_flex);
        enhance_java_member_signature(ctx, owner, idx, &[], None, &mut params, &mut ret);
        assert_eq!(params[0].nullability(db), Nullability::NotNull);
        assert_eq!(ret.expect("ret").nullability(db), Nullability::NotNull);
    }
}
