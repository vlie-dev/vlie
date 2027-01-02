// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bytecode generic type variable, mutability, array, field, and primitive tests.

use super::*;

#[test]
fn bytecode_generic_type_variable_bare_bounds_vs_explicit_nonnull() {
    let marked_generic = build_class(
        &ClassSpec::new("api/GenericMarked")
            .sig("<T:Ljava/lang/String;>Ljava/lang/Object;")
            .anns(&[AnnSpec::vis(DESC_NULL_MARKED)])
            .methods(&[
                MethodSpec::new("bare", "(Ljava/lang/String;)Ljava/lang/String;").sig("(TT;)TT;"),
                MethodSpec::new("explicitNonNull", "(Ljava/lang/String;)Ljava/lang/String;")
                    .sig("(TT;)TT;")
                    .anns(&[AnnSpec::vis(DESC_NOT_NULL)])
                    .param_anns(&[&[AnnSpec::vis(DESC_JSPECIFY_NONNULL)]]),
                MethodSpec::new("explicitNullable", "(Ljava/lang/String;)Ljava/lang/String;")
                    .sig("(TT;)TT;")
                    .anns(&[AnnSpec::vis(DESC_JSPECIFY_NULLABLE)])
                    .param_anns(&[&[AnnSpec::vis(DESC_NULLABLE)]]),
            ]),
    );
    let jsr305_generic = build_class(
        &ClassSpec::new("api/GenericJsr305")
            .sig("<T:Ljava/lang/Object;>Ljava/lang/Object;")
            .anns(&[AnnSpec::vis(DESC_PARAMS_NONNULL)])
            .methods(&[MethodSpec::new("take", "(Ljava/lang/Object;)V").sig("(TT;)V")]),
    );

    let (mut tdb, kt_file, _) = setup_bytecode_db(&[
        ("api/GenericMarked", marked_generic),
        ("api/GenericJsr305", jsr305_generic),
    ]);

    // Strict @NullMarked: bare T stays TypeParam(NotNull), NOT T & Any; explicit @NonNull -> T & Any.
    {
        let db = tdb.db();
        let fim = fim_of(db, kt_file);
        let ctx = scope(db, kt_file, &fim);
        let owner = cp_class_id(db, "api", "GenericMarked");
        let tp_flex = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::Unknown,
        );
        let tp_nn = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::NotNull,
        );
        let tp_null = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::Nullable,
        );

        let mut params = [tp_flex];
        let mut ret = Some(tp_flex);
        enhance_java_member_signature(
            ctx,
            owner,
            member_index(db, ctx.view, owner, "bare"),
            &[],
            None,
            &mut params,
            &mut ret,
        );
        assert_eq!(params[0], tp_nn);
        assert!(!is_dnn_of(db, params[0], owner, 0));
        assert_eq!(ret, Some(tp_nn));

        let mut params = [tp_flex];
        let mut ret = Some(tp_flex);
        enhance_java_member_signature(
            ctx,
            owner,
            member_index(db, ctx.view, owner, "explicitNonNull"),
            &[],
            None,
            &mut params,
            &mut ret,
        );
        assert!(is_dnn_of(db, params[0], owner, 0));
        assert!(is_dnn_of(db, ret.expect("ret"), owner, 0));

        let mut params = [tp_flex];
        let mut ret = Some(tp_flex);
        enhance_java_member_signature(
            ctx,
            owner,
            member_index(db, ctx.view, owner, "explicitNullable"),
            &[],
            None,
            &mut params,
            &mut ret,
        );
        assert_eq!(params[0], tp_null);
        assert_eq!(ret, Some(tp_null));

        // JSR-305 default in warn mode attaches WarningEnhancement(T & Any).
        let j_owner = cp_class_id(db, "api", "GenericJsr305");
        let j_tp = Type::new(
            db,
            TypeKind::TypeParam {
                owner: j_owner,
                index: 0,
            },
            Nullability::Unknown,
        );
        let mut params = [j_tp];
        let mut ret = None;
        enhance_java_member_signature(
            ctx,
            j_owner,
            member_index(db, ctx.view, j_owner, "take"),
            &[],
            None,
            &mut params,
            &mut ret,
        );
        assert_eq!(params[0].nullability(db), Nullability::Unknown);
        let warn = params[0].warning_enhancement(db).expect("warn T & Any");
        assert_eq!(warn.origin, WarningEnhancementOrigin::JavaAnnotation);
        assert!(is_dnn_of(db, warn.ty, j_owner, 0));
    }

    // Warn @NullMarked leaves bare T flexible without warning; strict JSR-305 promotes T to T & Any.
    set_kotlinc(
        &mut tdb,
        &["-Xjspecify-annotations=warn", "-Xjsr305=strict"],
        None,
    );
    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);
    let owner = cp_class_id(db, "api", "GenericMarked");
    let tp_flex = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::Unknown,
    );
    let mut params = [tp_flex];
    let mut ret = Some(tp_flex);
    enhance_java_member_signature(
        ctx,
        owner,
        member_index(db, ctx.view, owner, "bare"),
        &[],
        None,
        &mut params,
        &mut ret,
    );
    assert_eq!(params[0], tp_flex);
    assert_eq!(params[0].warning_enhancement(db), None);
    assert_eq!(ret, Some(tp_flex));

    let j_owner = cp_class_id(db, "api", "GenericJsr305");
    let j_tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: j_owner,
            index: 0,
        },
        Nullability::Unknown,
    );
    let mut params = [j_tp];
    let mut ret = None;
    enhance_java_member_signature(
        ctx,
        j_owner,
        member_index(db, ctx.view, j_owner, "take"),
        &[],
        None,
        &mut params,
        &mut ret,
    );
    assert!(is_dnn_of(db, params[0], j_owner, 0));
}

#[test]
fn bytecode_mutability_annotations_and_nullability_matrix() {
    let bytes = build_class(
        &ClassSpec::new("api/MutHost").methods(&[
            MethodSpec::new("strictNullAndUnmod", "()Ljava/util/List;")
                .anns(&[AnnSpec::vis(DESC_NOT_NULL), AnnSpec::vis(DESC_UNMODIFIABLE)]),
            MethodSpec::new("warnNullAndUnmodView", "()Ljava/util/Map;").anns(&[
                AnnSpec::vis(DESC_RECENTLY_NONNULL),
                AnnSpec::invis(DESC_UNMODIFIABLE_VIEW),
            ]),
            MethodSpec::new("unmodNonCollection", "()Ljava/lang/String;")
                .anns(&[AnnSpec::vis(DESC_UNMODIFIABLE)]),
        ]),
    );

    let (mut tdb, kt_file, _) = setup_bytecode_db(&[("api/MutHost", bytes)]);

    // 1. Kotlin 2.5 (default): mutability is Strict.
    {
        let db = tdb.db();
        let fim = fim_of(db, kt_file);
        let ctx = scope(db, kt_file, &fim);
        let owner = cp_class_id(db, "api", "MutHost");
        let str_flex = kt_string(db, ctx.view, Nullability::Unknown);
        let j_list = applied(
            db,
            class_id(db, ctx.view, "java.util", "List"),
            &[TypeArg::Invariant(str_flex)],
            None,
            Nullability::Unknown,
        );
        let j_map = applied(
            db,
            class_id(db, ctx.view, "java.util", "Map"),
            &[TypeArg::Invariant(str_flex), TypeArg::Invariant(str_flex)],
            None,
            Nullability::Unknown,
        );
        let ro_list_id = kotlin_builtin_type_id_in_view(db, ctx.view, "List").expect("List");
        let ro_map_id = kotlin_builtin_type_id_in_view(db, ctx.view, "Map").expect("Map");

        let mut ret = Some(j_list);
        enhance_java_member_signature(
            ctx,
            owner,
            member_index(db, ctx.view, owner, "strictNullAndUnmod"),
            &[],
            None,
            &mut [],
            &mut ret,
        );
        assert_eq!(
            ret,
            Some(applied(
                db,
                ro_list_id,
                &[TypeArg::Invariant(str_flex)],
                None,
                Nullability::NotNull
            ))
        );

        let mut ret = Some(j_map);
        enhance_java_member_signature(
            ctx,
            owner,
            member_index(db, ctx.view, owner, "warnNullAndUnmodView"),
            &[],
            None,
            &mut [],
            &mut ret,
        );
        let ret_ty = ret.expect("ret");
        assert_eq!(
            ret_ty.without_warning_enhancement(db),
            applied(
                db,
                ro_map_id,
                &[TypeArg::Invariant(str_flex), TypeArg::Invariant(str_flex)],
                None,
                Nullability::Unknown
            )
        );
        assert_eq!(
            ret_ty.warning_enhancement(db),
            Some(WarningEnhancement {
                ty: applied(
                    db,
                    ro_map_id,
                    &[TypeArg::Invariant(str_flex), TypeArg::Invariant(str_flex)],
                    None,
                    Nullability::NotNull
                ),
                origin: WarningEnhancementOrigin::JavaAnnotation,
            })
        );

        let mut ret = Some(str_flex);
        enhance_java_member_signature(
            ctx,
            owner,
            member_index(db, ctx.view, owner, "unmodNonCollection"),
            &[],
            None,
            &mut [],
            &mut ret,
        );
        assert_eq!(ret, Some(str_flex));
    }

    // 2. Kotlin 2.4: mutability is Warn.
    set_kotlinc(
        &mut tdb,
        &["-language-version=2.4"],
        Some(KotlinCompilerVersion::new(2, 4, 0)),
    );
    {
        let db = tdb.db();
        let fim = fim_of(db, kt_file);
        let ctx = scope(db, kt_file, &fim);
        let owner = cp_class_id(db, "api", "MutHost");
        let str_flex = kt_string(db, ctx.view, Nullability::Unknown);
        let j_list_id = class_id(db, ctx.view, "java.util", "List");
        let ro_list_id = kotlin_builtin_type_id_in_view(db, ctx.view, "List").expect("List");
        let mut ret = Some(applied(
            db,
            j_list_id,
            &[TypeArg::Invariant(str_flex)],
            None,
            Nullability::Unknown,
        ));
        enhance_java_member_signature(
            ctx,
            owner,
            member_index(db, ctx.view, owner, "strictNullAndUnmod"),
            &[],
            None,
            &mut [],
            &mut ret,
        );
        let ret_ty = ret.expect("ret");
        assert_eq!(
            ret_ty.without_warning_enhancement(db),
            applied(
                db,
                j_list_id,
                &[TypeArg::Invariant(str_flex)],
                None,
                Nullability::NotNull
            )
        );
        assert_eq!(
            ret_ty.warning_enhancement(db),
            Some(WarningEnhancement {
                ty: applied(
                    db,
                    ro_list_id,
                    &[TypeArg::Invariant(str_flex)],
                    None,
                    Nullability::NotNull
                ),
                origin: WarningEnhancementOrigin::JavaAnnotation,
            })
        );
    }

    // 3. Kotlinc 2.3.0 (before JavaMutabilityAnnotations 2.3.20): mutability ignored.
    set_kotlinc(
        &mut tdb,
        &["-language-version=2.3"],
        Some(KotlinCompilerVersion::new(2, 3, 0)),
    );
    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);
    let owner = cp_class_id(db, "api", "MutHost");
    let str_flex = kt_string(db, ctx.view, Nullability::Unknown);
    let j_list_id = class_id(db, ctx.view, "java.util", "List");
    let mut ret = Some(applied(
        db,
        j_list_id,
        &[TypeArg::Invariant(str_flex)],
        None,
        Nullability::Unknown,
    ));
    enhance_java_member_signature(
        ctx,
        owner,
        member_index(db, ctx.view, owner, "strictNullAndUnmod"),
        &[],
        None,
        &mut [],
        &mut ret,
    );
    assert_eq!(
        ret,
        Some(applied(
            db,
            j_list_id,
            &[TypeArg::Invariant(str_flex)],
            None,
            Nullability::NotNull
        ))
    );
}

#[test]
fn bytecode_reference_array_top_nullability_bounds() {
    let bytes = build_class(
        &ClassSpec::new("api/ArrayHost")
            .anns(&[AnnSpec::vis(DESC_NULL_MARKED)])
            .methods(&[
                MethodSpec::new("nonNullArr", "()[Ljava/lang/String;")
                    .anns(&[AnnSpec::vis(DESC_NOT_NULL)]),
                MethodSpec::new("nullableArr", "()[Ljava/lang/String;")
                    .anns(&[AnnSpec::vis(DESC_NULLABLE)]),
                MethodSpec::new("unspecifiedArr", "()[Ljava/lang/String;")
                    .anns(&[AnnSpec::vis(DESC_NULLNESS_UNSPECIFIED)]),
            ]),
    );

    let (tdb, kt_file, _) = setup_bytecode_db(&[("api/ArrayHost", bytes)]);
    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);
    let owner = cp_class_id(db, "api", "ArrayHost");
    let arr_flex = flex_java_array(db, ctx.view, kt_string(db, ctx.view, Nullability::Unknown));

    for (name, exp_outer, exp_lower, exp_upper) in [
        (
            "nonNullArr",
            Nullability::NotNull,
            Nullability::NotNull,
            Nullability::NotNull,
        ),
        (
            "nullableArr",
            Nullability::Nullable,
            Nullability::Nullable,
            Nullability::Nullable,
        ),
        (
            "unspecifiedArr",
            Nullability::Unknown,
            Nullability::NotNull,
            Nullability::Nullable,
        ),
    ] {
        let mut ret = Some(arr_flex);
        enhance_java_member_signature(
            ctx,
            owner,
            member_index(db, ctx.view, owner, name),
            &[],
            None,
            &mut [],
            &mut ret,
        );
        let ty = ret.expect(name);
        assert_eq!(ty.nullability(db), exp_outer, "{name}");
        let TypeKind::Flexible { lower, upper } = ty.kind(db) else {
            panic!("expected Flexible array for {name}");
        };
        assert_eq!(lower.nullability(db), exp_lower, "{name} lower");
        assert_eq!(upper.nullability(db), exp_upper, "{name} upper");
    }
}

#[test]
fn bytecode_field_enhancement_all_paths() {
    let when_maybe = [("when", AnnValue::Enum(DESC_JSR305_WHEN, "MAYBE"))];
    let when_unknown = [("when", AnnValue::Enum(DESC_JSR305_WHEN, "UNKNOWN"))];

    let plain_bytes = build_class(
        &ClassSpec::new("api/FieldPlain").fields(&[
            FieldSpec::new("plain", "Ljava/lang/String;"),
            FieldSpec::new("nullable", "Ljava/lang/String;").anns(&[AnnSpec::vis(DESC_NULLABLE)]),
            FieldSpec::new("notNull", "Ljava/lang/String;").anns(&[AnnSpec::vis(DESC_NOT_NULL)]),
            FieldSpec::new("maybe", "Ljava/lang/String;")
                .anns(&[AnnSpec::vis_values(DESC_JSR305_NONNULL, &when_maybe)]),
            FieldSpec::new("unmodList", "Ljava/util/List;")
                .anns(&[AnnSpec::vis(DESC_NOT_NULL), AnnSpec::vis(DESC_UNMODIFIABLE)]),
            FieldSpec::new("primInt", "I").anns(&[AnnSpec::vis(DESC_NULLABLE)]),
        ]),
    );
    let marked_bytes = build_class(
        &ClassSpec::new("api/FieldMarked")
            .anns(&[AnnSpec::vis(DESC_NULL_MARKED)])
            .fields(&[
                FieldSpec::new("inheritedNonNull", "Ljava/lang/String;"),
                FieldSpec::new("explicitNullable", "Ljava/lang/String;")
                    .anns(&[AnnSpec::vis(DESC_JSPECIFY_NULLABLE)]),
                FieldSpec::new("unspecified", "Ljava/lang/String;")
                    .anns(&[AnnSpec::vis(DESC_NULLNESS_UNSPECIFIED)]),
                FieldSpec::new("jsr305Unknown", "Ljava/lang/String;")
                    .anns(&[AnnSpec::vis_values(DESC_JSR305_NONNULL, &when_unknown)]),
                FieldSpec::new("primBool", "Z"),
            ]),
    );
    let enum_bytes = build_class(
        &ClassSpec::new("api/Color")
            .access(ACC_PUBLIC | ACC_SUPER | ACC_ENUM)
            .super_class("java/lang/Enum")
            .anns(&[AnnSpec::vis(DESC_NULL_MARKED)])
            .fields(&[
                FieldSpec::new("RED", "Lapi/Color;").access(ACC_PUBLIC | ACC_STATIC | ACC_ENUM)
            ]),
    );

    let (tdb, kt_file, java_file) = setup_bytecode_db(&[
        ("api/FieldPlain", plain_bytes),
        ("api/FieldMarked", marked_bytes),
        ("api/Color", enum_bytes),
    ]);
    let db = tdb.db();
    let kt_fim = fim_of(db, kt_file);
    let kt_ctx = scope(db, kt_file, &kt_fim);
    let java_fim = fim_of(db, java_file);
    let java_ctx = scope(db, java_file, &java_fim);

    let plain = cp_class_id(db, "api", "FieldPlain");
    let marked = cp_class_id(db, "api", "FieldMarked");
    let color = cp_class_id(db, "api", "Color");
    let str_flex = kt_string(db, kt_ctx.view, Nullability::Unknown);
    let int_nn = kt_int(db, kt_ctx.view, Nullability::NotNull);
    let bool_nn = builtin(db, kt_ctx.view, "Boolean");
    let j_list = applied(
        db,
        class_id(db, kt_ctx.view, "java.util", "List"),
        &[TypeArg::Invariant(str_flex)],
        None,
        Nullability::Unknown,
    );
    let ro_list_id = kotlin_builtin_type_id_in_view(db, kt_ctx.view, "List").expect("List");

    for (owner, field, expected) in [
        (plain, "plain", Nullability::Unknown),
        (plain, "nullable", Nullability::Nullable),
        (plain, "notNull", Nullability::NotNull),
        (plain, "maybe", Nullability::Nullable),
        (marked, "inheritedNonNull", Nullability::NotNull),
        (marked, "explicitNullable", Nullability::Nullable),
        (marked, "unspecified", Nullability::Unknown),
        (marked, "jsr305Unknown", Nullability::Unknown),
    ] {
        let idx = member_index(db, kt_ctx.view, owner, field);
        assert_eq!(
            enhance_java_field_type(kt_ctx, owner, idx, str_flex).nullability(db),
            expected,
            "{field}"
        );
    }

    assert_eq!(
        enhance_java_field_type(
            kt_ctx,
            plain,
            member_index(db, kt_ctx.view, plain, "unmodList"),
            j_list
        ),
        applied(
            db,
            ro_list_id,
            &[TypeArg::Invariant(str_flex)],
            None,
            Nullability::NotNull
        )
    );
    assert_eq!(
        enhance_java_field_type(
            kt_ctx,
            plain,
            member_index(db, kt_ctx.view, plain, "primInt"),
            int_nn
        ),
        int_nn
    );
    assert_eq!(
        enhance_java_field_type(
            kt_ctx,
            marked,
            member_index(db, kt_ctx.view, marked, "primBool"),
            bool_nn
        ),
        bool_nn
    );
    let color_flex = flex_ref(db, color);
    assert_eq!(
        enhance_java_field_type(
            kt_ctx,
            color,
            member_index(db, kt_ctx.view, color, "RED"),
            color_flex
        ),
        color_flex
    );
    assert_eq!(
        enhance_java_field_type(kt_ctx, marked, 999, str_flex),
        str_flex
    );
    assert_eq!(
        enhance_java_field_type(
            java_ctx,
            plain,
            member_index(db, java_ctx.view, plain, "notNull"),
            str_flex
        ),
        str_flex
    );
}

#[test]
fn bytecode_primitive_params_return_and_reader_guards() {
    let bytes = build_class(
        &ClassSpec::new("api/PrimGuard")
            .anns(&[AnnSpec::vis(DESC_NULL_MARKED)])
            .methods(&[
                MethodSpec::new("compute", "(ILjava/lang/String;)I")
                    .anns(&[AnnSpec::vis(DESC_NULLABLE)])
                    .param_anns(&[&[AnnSpec::vis(DESC_NULLABLE)], &[]]),
                MethodSpec::new("sink", "(ZLjava/lang/String;)V")
                    .anns(&[AnnSpec::vis(DESC_NULLABLE)]),
            ]),
    );

    let (tdb, kt_file, java_file) = setup_bytecode_db(&[("api/PrimGuard", bytes)]);
    let db = tdb.db();
    let kt_fim = fim_of(db, kt_file);
    let kt_ctx = scope(db, kt_file, &kt_fim);
    let java_fim = fim_of(db, java_file);
    let java_ctx = scope(db, java_file, &java_fim);
    let owner = cp_class_id(db, "api", "PrimGuard");

    let int_nn = kt_int(db, kt_ctx.view, Nullability::NotNull);
    let bool_nn = builtin(db, kt_ctx.view, "Boolean");
    let str_flex = kt_string(db, kt_ctx.view, Nullability::Unknown);
    let unit = builtin(db, kt_ctx.view, "Unit");

    let idx = member_index(db, kt_ctx.view, owner, "compute");
    let mut params = [int_nn, str_flex];
    let mut ret = Some(int_nn);
    enhance_java_member_signature(kt_ctx, owner, idx, &[], None, &mut params, &mut ret);
    assert_eq!(params[0], int_nn);
    assert_eq!(params[1].nullability(db), Nullability::NotNull);
    assert_eq!(ret, Some(int_nn));

    let sink_idx = member_index(db, kt_ctx.view, owner, "sink");
    let mut params = [bool_nn, str_flex];
    let mut ret = Some(unit);
    enhance_java_member_signature(kt_ctx, owner, sink_idx, &[], None, &mut params, &mut ret);
    assert_eq!(params[0], bool_nn);
    assert_eq!(params[1].nullability(db), Nullability::NotNull);
    assert_eq!(ret, Some(unit));

    // Java reader skips enhancement; Primitive/Error/Never special types stay unchanged.
    let mut params = [int_nn, str_flex];
    let mut ret = Some(str_flex);
    enhance_java_member_signature(java_ctx, owner, idx, &[], None, &mut params, &mut ret);
    assert_eq!(params[1], str_flex);
    assert_eq!(ret, Some(str_flex));

    let mut params = [
        Type::new_primitive(db, PrimitiveType::Double),
        Type::new_error(db),
    ];
    let mut ret = Some(Type::new_never(db, Nullability::NotNull));
    enhance_java_member_signature(kt_ctx, owner, idx, &[], None, &mut params, &mut ret);
    assert_eq!(params[0], Type::new_primitive(db, PrimitiveType::Double));
    assert_eq!(params[1], Type::new_error(db));
    assert_eq!(ret, Some(Type::new_never(db, Nullability::NotNull)));
}
