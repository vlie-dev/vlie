// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bytecode method, constructor, type-use, scope, and record accessor nullability tests.

use super::*;

// ============================================================================
// Part 1: Bytecode enhancement
// ============================================================================

#[test]
fn bytecode_method_visible_and_invisible_annotations_on_return_and_params() {
    let when_maybe = [("when", AnnValue::Enum(DESC_JSR305_WHEN, "MAYBE"))];
    let when_unknown = [("when", AnnValue::Enum(DESC_JSR305_WHEN, "UNKNOWN"))];
    let when_never = [("when", AnnValue::Enum(DESC_JSR305_WHEN, "NEVER"))];

    let bytes = build_class(
        &ClassSpec::new("api/VisInvis").methods(&[
            MethodSpec::new(
                "visibleNullable",
                "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            )
            .anns(&[AnnSpec::vis(DESC_NULLABLE)])
            .param_anns(&[
                &[AnnSpec::vis(DESC_NOT_NULL)],
                &[AnnSpec::vis(DESC_CHECK_FOR_NULL)],
            ]),
            MethodSpec::new(
                "invisibleAnnotations",
                "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            )
            .anns(&[AnnSpec::invis(DESC_NOT_NULL)])
            .param_anns(&[
                &[AnnSpec::invis(DESC_NULLABLE)],
                &[AnnSpec::invis(DESC_NOT_NULL)],
            ]),
            MethodSpec::new(
                "jsr305When",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            )
            .anns(&[AnnSpec::vis(DESC_JSR305_NONNULL)])
            .param_anns(&[
                &[AnnSpec::vis_values(DESC_JSR305_NONNULL, &when_maybe)],
                &[AnnSpec::vis_values(DESC_JSR305_NONNULL, &when_unknown)],
                &[AnnSpec::vis_values(DESC_JSR305_NONNULL, &when_never)],
            ]),
            MethodSpec::new("unannotated", "(Ljava/lang/String;)Ljava/lang/String;"),
            MethodSpec::new("conflicts", "(Ljava/lang/String;)Ljava/lang/String;")
                .anns(&[AnnSpec::vis(DESC_NOT_NULL), AnnSpec::vis(DESC_NULLABLE)])
                .param_anns(&[&[
                    AnnSpec::vis(DESC_NOT_NULL),
                    AnnSpec::vis(DESC_RECENTLY_NULLABLE),
                ]]),
        ]),
    );

    let (tdb, kt_file, _) = setup_bytecode_db(&[("api/VisInvis", bytes)]);
    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);
    let owner = cp_class_id(db, "api", "VisInvis");
    let str_flex = kt_string(db, ctx.view, Nullability::Unknown);

    let idx = member_index(db, ctx.view, owner, "visibleNullable");
    let mut params = [str_flex, str_flex];
    let mut ret = Some(str_flex);
    enhance_java_member_signature(ctx, owner, idx, &[], None, &mut params, &mut ret);
    assert_eq!(params[0].nullability(db), Nullability::NotNull);
    assert_eq!(params[1].nullability(db), Nullability::Nullable);
    assert_eq!(ret.expect("ret").nullability(db), Nullability::Nullable);

    let idx = member_index(db, ctx.view, owner, "invisibleAnnotations");
    let mut params = [str_flex, str_flex];
    let mut ret = Some(str_flex);
    enhance_java_member_signature(ctx, owner, idx, &[], None, &mut params, &mut ret);
    assert_eq!(params[0].nullability(db), Nullability::Nullable);
    assert_eq!(params[1].nullability(db), Nullability::NotNull);
    assert_eq!(ret.expect("ret").nullability(db), Nullability::NotNull);

    let idx = member_index(db, ctx.view, owner, "jsr305When");
    let mut params = [str_flex, str_flex, str_flex];
    let mut ret = Some(str_flex);
    enhance_java_member_signature(ctx, owner, idx, &[], None, &mut params, &mut ret);
    assert_eq!(params[0].nullability(db), Nullability::Nullable);
    assert_eq!(params[1].nullability(db), Nullability::Unknown);
    assert_eq!(params[2].nullability(db), Nullability::Nullable);
    assert_eq!(ret.expect("ret").nullability(db), Nullability::NotNull);

    let idx = member_index(db, ctx.view, owner, "unannotated");
    let mut params = [str_flex];
    let mut ret = Some(str_flex);
    enhance_java_member_signature(ctx, owner, idx, &[], None, &mut params, &mut ret);
    assert_eq!(params[0], str_flex);
    assert_eq!(ret, Some(str_flex));

    // Same-strength contradiction cancels out; strict beats warn.
    let idx = member_index(db, ctx.view, owner, "conflicts");
    let mut params = [str_flex];
    let mut ret = Some(str_flex);
    enhance_java_member_signature(ctx, owner, idx, &[], None, &mut params, &mut ret);
    assert_eq!(params[0].nullability(db), Nullability::NotNull);
    assert_eq!(params[0].warning_enhancement(db), None);
    assert_eq!(ret.expect("ret").nullability(db), Nullability::Unknown);
}

#[test]
fn bytecode_constructor_parameter_annotations_and_scope_defaults() {
    let ctor_ann = build_class(&ClassSpec::new("api/CtorAnn").methods(&[
        MethodSpec::new("<init>", "(Ljava/lang/String;Ljava/lang/String;I)V").param_anns(&[
            &[AnnSpec::vis(DESC_NOT_NULL)],
            &[AnnSpec::invis(DESC_NULLABLE)],
            &[AnnSpec::vis(DESC_NULLABLE)],
        ]),
    ]));
    let ctor_jsr305 = build_class(
        &ClassSpec::new("api/CtorParamsDefault")
            .anns(&[AnnSpec::vis(DESC_PARAMS_NONNULL)])
            .methods(&[MethodSpec::new("<init>", "(Ljava/lang/String;I)V")]),
    );

    let (mut tdb, kt_file, _) = setup_bytecode_db(&[
        ("api/CtorAnn", ctor_ann),
        ("api/CtorParamsDefault", ctor_jsr305),
    ]);

    {
        let db = tdb.db();
        let fim = fim_of(db, kt_file);
        let ctx = scope(db, kt_file, &fim);
        let owner = cp_class_id(db, "api", "CtorAnn");
        let idx = ctor_index(db, ctx.view, owner);
        let str_flex = kt_string(db, ctx.view, Nullability::Unknown);
        let int_nn = kt_int(db, ctx.view, Nullability::NotNull);
        let mut params = [str_flex, str_flex, int_nn];
        let mut ret = None;
        enhance_java_member_signature(ctx, owner, idx, &[], None, &mut params, &mut ret);
        assert_eq!(params[0].nullability(db), Nullability::NotNull);
        assert_eq!(params[1].nullability(db), Nullability::Nullable);
        assert_eq!(params[2], int_nn);
        assert_eq!(ret, None);

        // Class-level @ParametersAreNonnullByDefault defaults to Warn mode.
        let j_owner = cp_class_id(db, "api", "CtorParamsDefault");
        let j_idx = ctor_index(db, ctx.view, j_owner);
        let str_nn = kt_string(db, ctx.view, Nullability::NotNull);
        let mut params = [str_flex, int_nn];
        enhance_java_member_signature(ctx, j_owner, j_idx, &[], None, &mut params, &mut ret);
        assert_eq!(params[0].nullability(db), Nullability::Unknown);
        assert_eq!(
            params[0].warning_enhancement(db),
            Some(WarningEnhancement {
                ty: str_nn,
                origin: WarningEnhancementOrigin::JavaAnnotation,
            })
        );
        assert_eq!(params[1], int_nn);
    }

    // With -Xjsr305=strict, constructor parameter becomes strictly NotNull.
    set_kotlinc(&mut tdb, &["-Xjsr305=strict"], None);
    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);
    let j_owner = cp_class_id(db, "api", "CtorParamsDefault");
    let j_idx = ctor_index(db, ctx.view, j_owner);
    let str_flex = kt_string(db, ctx.view, Nullability::Unknown);
    let int_nn = kt_int(db, ctx.view, Nullability::NotNull);
    let mut params = [str_flex, int_nn];
    let mut ret = None;
    enhance_java_member_signature(ctx, j_owner, j_idx, &[], None, &mut params, &mut ret);
    assert_eq!(params[0].nullability(db), Nullability::NotNull);
    assert_eq!(params[0].warning_enhancement(db), None);
    assert_eq!(params[1], int_nn);
}

#[test]
fn bytecode_type_annotations_return_param_field_and_nested_paths() {
    let bytes = build_class(
        &ClassSpec::new("api/TypeAnnHost")
            .fields(&[
                FieldSpec::new("visField", "Ljava/lang/String;").type_anns(&[TypeAnnSpec::field(
                    &[],
                    AnnSpec::vis(DESC_JSPECIFY_NULLABLE),
                )]),
                FieldSpec::new("invisField", "Ljava/lang/String;")
                    .type_anns(&[TypeAnnSpec::field(&[], AnnSpec::invis(DESC_NOT_NULL))]),
                // Declaration + DeeperArray: annotation targets element, not outer array.
                FieldSpec::new("arrayElemField", "[Ljava/lang/String;")
                    .anns(&[AnnSpec::vis(DESC_NULLABLE)])
                    .type_anns(&[TypeAnnSpec::field(
                        &[(PATH_DEEPER_ARRAY, 0)],
                        AnnSpec::vis(DESC_NULLABLE),
                    )]),
            ])
            .methods(&[
                MethodSpec::new(
                    "topTypeAnns",
                    "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                )
                .type_anns(&[
                    TypeAnnSpec::ret(&[], AnnSpec::vis(DESC_JSPECIFY_NULLABLE)),
                    TypeAnnSpec::param(0, &[], AnnSpec::vis(DESC_JSPECIFY_NONNULL)),
                    TypeAnnSpec::param(1, &[], AnnSpec::invis(DESC_NULLABLE)),
                ]),
                MethodSpec::new(
                    "nestedTypeArgDoesNotLeak",
                    "(Ljava/util/List;)Ljava/util/List;",
                )
                .sig("(Ljava/util/List<Ljava/lang/String;>;)Ljava/util/List<Ljava/lang/String;>;")
                .type_anns(&[
                    TypeAnnSpec::ret(&[(PATH_TYPE_ARG, 0)], AnnSpec::vis(DESC_JSPECIFY_NULLABLE)),
                    TypeAnnSpec::param(
                        0,
                        &[(PATH_TYPE_ARG, 0)],
                        AnnSpec::vis(DESC_JSPECIFY_NULLABLE),
                    ),
                ]),
                MethodSpec::new(
                    "arrayElementSuppressedOnOuter",
                    "([Ljava/lang/String;[[Ljava/lang/String;)[Ljava/lang/String;",
                )
                .anns(&[AnnSpec::vis(DESC_NULLABLE)])
                .param_anns(&[
                    &[AnnSpec::vis(DESC_NULLABLE)],
                    &[AnnSpec::vis(DESC_NOT_NULL)],
                ])
                .type_anns(&[
                    TypeAnnSpec::ret(&[(PATH_DEEPER_ARRAY, 0)], AnnSpec::vis(DESC_NULLABLE)),
                    TypeAnnSpec::param(
                        0,
                        &[(PATH_DEEPER_ARRAY, 0), (PATH_DEEPER_NESTED, 0)],
                        AnnSpec::vis(DESC_NULLABLE),
                    ),
                    TypeAnnSpec::param(
                        1,
                        &[(PATH_DEEPER_ARRAY, 0), (PATH_DEEPER_ARRAY, 0)],
                        AnnSpec::vis(DESC_NOT_NULL),
                    ),
                ]),
            ]),
    );

    let (tdb, kt_file, _) = setup_bytecode_db(&[("api/TypeAnnHost", bytes)]);
    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);
    let owner = cp_class_id(db, "api", "TypeAnnHost");
    let str_flex = kt_string(db, ctx.view, Nullability::Unknown);
    let list_id = class_id(db, ctx.view, "java.util", "List");
    let list_of_str = applied(
        db,
        list_id,
        &[TypeArg::Invariant(str_flex)],
        None,
        Nullability::Unknown,
    );
    let str_arr = flex_java_array(db, ctx.view, str_flex);
    let str_arr_2d = flex_java_array(db, ctx.view, str_arr);

    assert_eq!(
        enhance_java_field_type(
            ctx,
            owner,
            member_index(db, ctx.view, owner, "visField"),
            str_flex
        )
        .nullability(db),
        Nullability::Nullable
    );
    assert_eq!(
        enhance_java_field_type(
            ctx,
            owner,
            member_index(db, ctx.view, owner, "invisField"),
            str_flex
        )
        .nullability(db),
        Nullability::NotNull
    );
    assert_eq!(
        enhance_java_field_type(
            ctx,
            owner,
            member_index(db, ctx.view, owner, "arrayElemField"),
            str_arr
        )
        .nullability(db),
        Nullability::Unknown
    );

    let idx = member_index(db, ctx.view, owner, "topTypeAnns");
    let mut params = [str_flex, str_flex];
    let mut ret = Some(str_flex);
    enhance_java_member_signature(ctx, owner, idx, &[], None, &mut params, &mut ret);
    assert_eq!(params[0].nullability(db), Nullability::NotNull);
    assert_eq!(params[1].nullability(db), Nullability::Nullable);
    assert_eq!(ret.expect("ret").nullability(db), Nullability::Nullable);

    // TypeArgument target path does not leak onto outer parameterized type.
    let idx = member_index(db, ctx.view, owner, "nestedTypeArgDoesNotLeak");
    let mut params = [list_of_str];
    let mut ret = Some(list_of_str);
    enhance_java_member_signature(ctx, owner, idx, &[], None, &mut params, &mut ret);
    assert_eq!(params[0].nullability(db), Nullability::Unknown);
    assert_eq!(ret.expect("ret").nullability(db), Nullability::Unknown);

    // DeeperArray / DeeperNested suppresses declaration annotation on outer array.
    let idx = member_index(db, ctx.view, owner, "arrayElementSuppressedOnOuter");
    let mut params = [str_arr, str_arr_2d];
    let mut ret = Some(str_arr);
    enhance_java_member_signature(ctx, owner, idx, &[], None, &mut params, &mut ret);
    assert_eq!(params[0].nullability(db), Nullability::Unknown);
    assert_eq!(params[1].nullability(db), Nullability::Unknown);
    assert_eq!(ret.expect("ret").nullability(db), Nullability::Unknown);
}

#[test]
fn bytecode_scope_defaults_module_package_enclosing_and_jsr305() {
    let mod_info =
        build_class(&ClassSpec::new("module-info").anns(&[AnnSpec::vis(DESC_NULL_MARKED)]));
    let mod_marked = build_class(
        &ClassSpec::new("modpkg/ModuleMarked")
            .fields(&[FieldSpec::new("f", "Ljava/lang/String;")])
            .methods(&[MethodSpec::new(
                "echo",
                "(Ljava/lang/String;)Ljava/lang/String;",
            )]),
    );
    let unmarked_pkg_info = build_class(
        &ClassSpec::new("unmarkedpkg/package-info")
            .access(ACC_INTERFACE | ACC_ABSTRACT)
            .anns(&[AnnSpec::vis(DESC_NULL_UNMARKED)]),
    );
    let pkg_unmarked =
        build_class(
            &ClassSpec::new("unmarkedpkg/PkgUnmarked").methods(&[MethodSpec::new(
                "echo",
                "(Ljava/lang/String;)Ljava/lang/String;",
            )]),
        );
    let ic_marked = InnerClassSpec {
        inner: "unmarkedpkg/Outer$InnerMarked",
        outer: "unmarkedpkg/Outer",
        simple: "InnerMarked",
        access: ACC_PUBLIC | ACC_STATIC,
    };
    let ic_unmarked = InnerClassSpec {
        inner: "unmarkedpkg/Outer$InnerUnmarked",
        outer: "unmarkedpkg/Outer",
        simple: "InnerUnmarked",
        access: ACC_PUBLIC | ACC_STATIC,
    };
    let outer_marked = build_class(
        &ClassSpec::new("unmarkedpkg/Outer")
            .anns(&[AnnSpec::vis(DESC_NULL_MARKED)])
            .inner_classes(&[ic_marked, ic_unmarked]),
    );
    let inner_marked = build_class(
        &ClassSpec::new("unmarkedpkg/Outer$InnerMarked")
            .inner_classes(&[ic_marked])
            .methods(&[MethodSpec::new("get", "()Ljava/lang/String;")]),
    );
    let inner_unmarked = build_class(
        &ClassSpec::new("unmarkedpkg/Outer$InnerUnmarked")
            .anns(&[AnnSpec::vis(DESC_NULL_UNMARKED)])
            .inner_classes(&[ic_unmarked])
            .methods(&[MethodSpec::new("get", "()Ljava/lang/String;")]),
    );

    // Separate archive (no module-info @NullMarked) for isolated JSR-305 & Spring scope defaults.
    let jsr305_nullable_params = build_class(
        &ClassSpec::new("jsr305pkg/NullableParams")
            .anns(&[AnnSpec::vis(DESC_PARAMS_NULLABLE)])
            .methods(&[MethodSpec::new(
                "accept",
                "(Ljava/lang/String;)Ljava/lang/String;",
            )]),
    );
    let spring_defaults = build_class(
        &ClassSpec::new("jsr305pkg/SpringHost")
            .anns(&[
                AnnSpec::vis(DESC_SPRING_NONNULL_API),
                AnnSpec::vis(DESC_SPRING_NONNULL_FIELDS),
            ])
            .fields(&[FieldSpec::new("label", "Ljava/lang/String;")])
            .methods(&[MethodSpec::new(
                "format",
                "(Ljava/lang/String;)Ljava/lang/String;",
            )]),
    );

    let reader = Arc::new(MemoryClasspathReader::new());
    let jspecify_archive = Path::new("/vlie-memory-classpath/jspecify_archive");
    let jsr305_archive = Path::new("/vlie-memory-classpath/jsr305_archive");
    for (name, bytes) in [
        ("module-info", mod_info),
        ("modpkg/ModuleMarked", mod_marked),
        ("unmarkedpkg/package-info", unmarked_pkg_info),
        ("unmarkedpkg/PkgUnmarked", pkg_unmarked),
        ("unmarkedpkg/Outer", outer_marked),
        ("unmarkedpkg/Outer$InnerMarked", inner_marked),
        ("unmarkedpkg/Outer$InnerUnmarked", inner_unmarked),
    ] {
        reader.add_class(jspecify_archive, name, bytes);
    }
    for (name, bytes) in [
        ("jsr305pkg/NullableParams", jsr305_nullable_params),
        ("jsr305pkg/SpringHost", spring_defaults),
    ] {
        reader.add_class(jsr305_archive, name, bytes);
    }
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_CORE_STUBS);
    let (_, kt_file) = tdb.add_kotlin("fun caller() {}\n");
    tdb.seal_workspace();
    reader.install_on(tdb.db_mut(), &[jspecify_archive, jsr305_archive]);
    set_kotlinc(&mut tdb, &["-Xjsr305=strict"], None);

    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);
    let str_flex = kt_string(db, ctx.view, Nullability::Unknown);

    // Module-level @NullMarked reaches modpkg/ModuleMarked.
    let mod_cls = cp_class_id(db, "modpkg", "ModuleMarked");
    assert!(java_null_marked(db, ctx.view, mod_cls));
    let mut params = [str_flex];
    let mut ret = Some(str_flex);
    enhance_java_member_signature(
        ctx,
        mod_cls,
        member_index(db, ctx.view, mod_cls, "echo"),
        &[],
        None,
        &mut params,
        &mut ret,
    );
    assert_eq!(params[0].nullability(db), Nullability::NotNull);
    assert_eq!(ret.expect("ret").nullability(db), Nullability::NotNull);
    assert_eq!(
        enhance_java_field_type(
            ctx,
            mod_cls,
            member_index(db, ctx.view, mod_cls, "f"),
            str_flex
        )
        .nullability(db),
        Nullability::NotNull
    );

    // Package-level @NullUnmarked cancels module-level @NullMarked.
    let pkg_cls = cp_class_id(db, "unmarkedpkg", "PkgUnmarked");
    assert!(!java_null_marked(db, ctx.view, pkg_cls));
    let mut params = [str_flex];
    let mut ret = Some(str_flex);
    enhance_java_member_signature(
        ctx,
        pkg_cls,
        member_index(db, ctx.view, pkg_cls, "echo"),
        &[],
        None,
        &mut params,
        &mut ret,
    );
    assert_eq!(params[0].nullability(db), Nullability::Unknown);
    assert_eq!(ret.expect("ret").nullability(db), Nullability::Unknown);

    // Enclosing @NullMarked propagates into InnerMarked and is canceled by InnerUnmarked.
    let outer_cls = cp_class_id(db, "unmarkedpkg", "Outer");
    let inner_m =
        declared_nested_type_id_in(db, ctx.view, outer_cls, "InnerMarked").expect("inner");
    let inner_u =
        declared_nested_type_id_in(db, ctx.view, outer_cls, "InnerUnmarked").expect("inner");
    assert!(java_null_marked(db, ctx.view, outer_cls));
    assert!(java_null_marked(db, ctx.view, inner_m));
    assert!(!java_null_marked(db, ctx.view, inner_u));

    let mut ret = Some(str_flex);
    enhance_java_member_signature(
        ctx,
        inner_m,
        member_index(db, ctx.view, inner_m, "get"),
        &[],
        None,
        &mut [],
        &mut ret,
    );
    assert_eq!(ret.expect("ret").nullability(db), Nullability::NotNull);

    let mut ret = Some(str_flex);
    enhance_java_member_signature(
        ctx,
        inner_u,
        member_index(db, ctx.view, inner_u, "get"),
        &[],
        None,
        &mut [],
        &mut ret,
    );
    assert_eq!(ret.expect("ret").nullability(db), Nullability::Unknown);

    // @ParametersAreNullableByDefault affects parameters only; return stays flexible.
    let np_cls = cp_class_id(db, "jsr305pkg", "NullableParams");
    let mut params = [str_flex];
    let mut ret = Some(str_flex);
    enhance_java_member_signature(
        ctx,
        np_cls,
        member_index(db, ctx.view, np_cls, "accept"),
        &[],
        None,
        &mut params,
        &mut ret,
    );
    assert_eq!(params[0].nullability(db), Nullability::Nullable);
    assert_eq!(ret.expect("ret").nullability(db), Nullability::Unknown);

    // Spring @NonNullApi + @NonNullFields under -Xjsr305=strict.
    let sp_cls = cp_class_id(db, "jsr305pkg", "SpringHost");
    let mut params = [str_flex];
    let mut ret = Some(str_flex);
    enhance_java_member_signature(
        ctx,
        sp_cls,
        member_index(db, ctx.view, sp_cls, "format"),
        &[],
        None,
        &mut params,
        &mut ret,
    );
    assert_eq!(params[0].nullability(db), Nullability::NotNull);
    assert_eq!(ret.expect("ret").nullability(db), Nullability::NotNull);
    assert_eq!(
        enhance_java_field_type(
            ctx,
            sp_cls,
            member_index(db, ctx.view, sp_cls, "label"),
            str_flex
        )
        .nullability(db),
        Nullability::NotNull
    );
}

#[test]
fn bytecode_null_marked_nested_children_strict_warn_and_ignore_modes() {
    let bytes = build_class(
        &ClassSpec::new("api/NestedMarked")
            .sig("<T:Ljava/lang/Object;>Ljava/lang/Object;")
            .anns(&[AnnSpec::vis(DESC_NULL_MARKED)])
            .methods(&[MethodSpec::new(
                "complex",
                "(Ljava/util/List;Ljava/util/Map;[Ljava/lang/String;[[Ljava/lang/String;)Ljava/util/List;",
            )]),
    );

    let (mut tdb, kt_file, _) = setup_bytecode_db(&[("api/NestedMarked", bytes)]);

    // 1. Strict mode (Kotlin 2.5 default).
    {
        let db = tdb.db();
        let fim = fim_of(db, kt_file);
        let ctx = scope(db, kt_file, &fim);
        let owner = cp_class_id(db, "api", "NestedMarked");
        let list_id = class_id(db, ctx.view, "java.util", "List");
        let map_id = class_id(db, ctx.view, "java.util", "Map");
        let idx = member_index(db, ctx.view, owner, "complex");
        let str_flex = kt_string(db, ctx.view, Nullability::Unknown);
        let str_nn = kt_string(db, ctx.view, Nullability::NotNull);
        let str_null = kt_string(db, ctx.view, Nullability::Nullable);
        let tp_nn = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::NotNull,
        );
        let tp_flex = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::Unknown,
        );
        let outer_flex = applied(
            db,
            list_id,
            &[TypeArg::Invariant(str_flex)],
            None,
            Nullability::Unknown,
        );

        let p0 = applied(
            db,
            list_id,
            &[
                TypeArg::Covariant(str_flex),
                TypeArg::Contravariant(str_null),
                TypeArg::Star,
            ],
            Some(outer_flex),
            Nullability::Unknown,
        );
        let p1 = applied(
            db,
            map_id,
            &[
                TypeArg::Invariant(tp_nn),
                TypeArg::Invariant(tp_flex),
                TypeArg::Invariant(Type::new_primitive(db, PrimitiveType::Int)),
                TypeArg::Invariant(Type::new_unit(db)),
                TypeArg::Invariant(Type::new_error(db)),
                TypeArg::Invariant(Type::new_never(db, Nullability::NotNull)),
            ],
            None,
            Nullability::Unknown,
        );
        let p2 = flex_java_array(db, ctx.view, str_flex);
        let p3 = Type::new(
            db,
            TypeKind::Array(Type::new(
                db,
                TypeKind::Array(str_flex),
                Nullability::Unknown,
            )),
            Nullability::Unknown,
        );
        let mut params = [p0, p1, p2, p3];
        let mut ret = Some(applied(
            db,
            list_id,
            &[TypeArg::Invariant(str_flex)],
            None,
            Nullability::Unknown,
        ));
        enhance_java_member_signature(ctx, owner, idx, &[], None, &mut params, &mut ret);

        assert_eq!(params[0].nullability(db), Nullability::NotNull);
        let TypeKind::Applied { args, outer, .. } = params[0].kind(db) else {
            panic!("expected Applied");
        };
        assert_eq!(args[0], TypeArg::Covariant(str_nn));
        assert_eq!(args[1], TypeArg::Contravariant(str_null));
        assert_eq!(args[2], TypeArg::Star);
        assert_eq!(
            *outer,
            Some(applied(
                db,
                list_id,
                &[TypeArg::Invariant(str_nn)],
                None,
                Nullability::NotNull
            ))
        );

        let TypeKind::Applied { args: map_args, .. } = params[1].kind(db) else {
            panic!("expected Applied");
        };
        assert_eq!(map_args[0], TypeArg::Invariant(tp_nn));
        assert_eq!(map_args[1], TypeArg::Invariant(tp_flex));
        assert_eq!(
            map_args[2],
            TypeArg::Invariant(Type::new_primitive(db, PrimitiveType::Int))
        );
        assert_eq!(map_args[3], TypeArg::Invariant(Type::new_unit(db)));
        assert_eq!(map_args[4], TypeArg::Invariant(Type::new_error(db)));
        assert_eq!(
            map_args[5],
            TypeArg::Invariant(Type::new_never(db, Nullability::NotNull))
        );

        assert_eq!(params[2].nullability(db), Nullability::NotNull);
        assert_eq!(array_element(db, ctx.view, params[2]), Some(str_nn));
        let inner_arr = array_element(db, ctx.view, params[3]).expect("1D");
        assert_eq!(inner_arr.nullability(db), Nullability::NotNull);
        assert_eq!(array_element(db, ctx.view, inner_arr), Some(str_nn));
        assert_eq!(
            ret,
            Some(applied(
                db,
                list_id,
                &[TypeArg::Invariant(str_nn)],
                None,
                Nullability::NotNull
            ))
        );
    }

    // 2. Warn mode (-Xjspecify-annotations=warn).
    set_kotlinc(&mut tdb, &["-Xjspecify-annotations=warn"], None);
    {
        let db = tdb.db();
        let fim = fim_of(db, kt_file);
        let ctx = scope(db, kt_file, &fim);
        let owner = cp_class_id(db, "api", "NestedMarked");
        let list_id = class_id(db, ctx.view, "java.util", "List");
        let idx = member_index(db, ctx.view, owner, "complex");
        let str_flex = kt_string(db, ctx.view, Nullability::Unknown);
        let str_nn = kt_string(db, ctx.view, Nullability::NotNull);
        let str_null = kt_string(db, ctx.view, Nullability::Nullable);
        let tp_nn = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::NotNull,
        );
        let tp_flex = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::Unknown,
        );

        let p0 = applied(
            db,
            list_id,
            &[
                TypeArg::Invariant(str_nn),
                TypeArg::Covariant(str_null),
                TypeArg::Contravariant(tp_nn),
            ],
            None,
            Nullability::NotNull,
        );
        let p1 = flex_java_array(db, ctx.view, str_nn);
        let mut params = [p0, p1, str_flex, str_flex];
        let mut ret = None;
        enhance_java_member_signature(ctx, owner, idx, &[], None, &mut params, &mut ret);

        assert_eq!(params[0].nullability(db), Nullability::Unknown);
        assert!(params[0].warning_enhancement(db).is_some());
        let TypeKind::Applied { args, .. } = params[0].kind(db) else {
            panic!("expected Applied");
        };
        let TypeArg::Invariant(arg0) = args[0] else {
            panic!("expected Invariant");
        };
        assert_eq!(arg0.nullability(db), Nullability::Unknown);
        assert_eq!(
            arg0.warning_enhancement(db),
            Some(WarningEnhancement {
                ty: str_nn,
                origin: WarningEnhancementOrigin::JavaAnnotation,
            })
        );
        assert_eq!(args[1], TypeArg::Covariant(str_null));
        assert_eq!(args[2], TypeArg::Contravariant(tp_flex));

        let elem = array_element(db, ctx.view, params[1]).expect("elem");
        assert_eq!(elem.nullability(db), Nullability::Unknown);
        assert_eq!(
            elem.warning_enhancement(db),
            Some(WarningEnhancement {
                ty: str_nn,
                origin: WarningEnhancementOrigin::JavaAnnotation,
            })
        );
    }

    // 3. Ignore mode (-Xjspecify-annotations=ignore).
    set_kotlinc(&mut tdb, &["-Xjspecify-annotations=ignore"], None);
    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);
    let owner = cp_class_id(db, "api", "NestedMarked");
    let list_id = class_id(db, ctx.view, "java.util", "List");
    let idx = member_index(db, ctx.view, owner, "complex");
    let str_nn = kt_string(db, ctx.view, Nullability::NotNull);
    let str_flex = kt_string(db, ctx.view, Nullability::Unknown);
    let str_null = kt_string(db, ctx.view, Nullability::Nullable);
    let tp_nn = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let tp_flex = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::Unknown,
    );

    let p0 = applied(
        db,
        list_id,
        &[
            TypeArg::Invariant(str_nn),
            TypeArg::Invariant(str_null),
            TypeArg::Invariant(tp_nn),
        ],
        None,
        Nullability::NotNull,
    );
    let mut params = [p0, str_flex, str_flex, str_flex];
    let mut ret = None;
    enhance_java_member_signature(ctx, owner, idx, &[], None, &mut params, &mut ret);
    assert_eq!(params[0].nullability(db), Nullability::Unknown);
    assert_eq!(params[0].warning_enhancement(db), None);
    let TypeKind::Applied { args, .. } = params[0].kind(db) else {
        panic!("expected Applied");
    };
    assert_eq!(args[0], TypeArg::Invariant(str_flex));
    assert_eq!(args[1], TypeArg::Invariant(str_null));
    assert_eq!(args[2], TypeArg::Invariant(tp_flex));
}

#[test]
fn bytecode_record_accessor_with_check_for_null_annotation_enhances_to_nullable() {
    // When `javac` compiles a `@NullMarked` record whose component carries declaration-only
    // `@CheckForNull`, `javac` copies `@CheckForNull` into `RuntimeVisibleAnnotations` on
    // the compiled accessor method, so Kotlin bytecode enhancement reads `String?`.
    let bin_record = build_class(
        &ClassSpec::new("api/BinUserRecord")
            .super_class("java/lang/Record")
            .anns(&[AnnSpec::vis(DESC_NULL_MARKED)])
            .methods(&[
                MethodSpec::new("declOnlyAnnotated", "()Ljava/lang/String;")
                    .anns(&[AnnSpec::vis(DESC_CHECK_FOR_NULL)]),
                MethodSpec::new("requiredName", "()Ljava/lang/String;"),
                MethodSpec::new("nickname", "()Ljava/lang/String;")
                    .type_anns(&[TypeAnnSpec::ret(&[], AnnSpec::vis(DESC_JSPECIFY_NULLABLE))]),
            ]),
    );

    let (tdb, kt_file, _) = setup_bytecode_db(&[("api/BinUserRecord", bin_record)]);
    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);
    let owner = cp_class_id(db, "api", "BinUserRecord");
    let str_flex = kt_string(db, ctx.view, Nullability::Unknown);

    for (accessor, expected) in [
        ("declOnlyAnnotated", Nullability::Nullable),
        ("requiredName", Nullability::NotNull),
        ("nickname", Nullability::Nullable),
    ] {
        let idx = member_index(db, ctx.view, owner, accessor);
        let mut params = [];
        let mut ret = Some(str_flex);
        enhance_java_member_signature(ctx, owner, idx, &[], None, &mut params, &mut ret);
        assert_eq!(
            ret.expect("accessor return").nullability(db),
            expected,
            "bytecode record accessor `{accessor}`"
        );
    }
}
