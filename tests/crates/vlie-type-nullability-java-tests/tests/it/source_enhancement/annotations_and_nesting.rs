// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source nullability enhancement for type variables, guards, explicit annotations, and nesting.

use super::*;

// ── 1. Migrated invariant: `@NullMarked` bare type variable vs explicit `@NonNull` ─

#[test]
fn null_marked_keeps_bare_type_variable_distinct_from_explicit_non_null_and_bounds() {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jspecify_type_use_stubs(&mut fixture);
    add_jsr305_and_migration_stubs(&mut fixture);

    fixture.add_file_at(
        "src/custom/WarnNonNull.java",
        "package custom; import javax.annotation.Nonnull; import javax.annotation.meta.TypeQualifierNickname;\n\
         import kotlin.annotations.jvm.*;\n\
         @TypeQualifierNickname @Nonnull @UnderMigration(status = MigrationStatus.WARN)\n\
         public @interface WarnNonNull {}",
        Language::Java,
    );
    let (_, box_file) = fixture.add_file_at(
        "src/p/Box.java",
        "package p;\n\
         import org.jspecify.annotations.*;\n\
         import javax.annotation.ParametersAreNonnullByDefault;\n\
         import custom.WarnNonNull;\n\
         public class Bound {}\n\
         @NullMarked\n\
         public class MarkedBox<T, U extends Bound, V extends @Nullable Bound, W extends MissingBound> {\n\
             public T bareUnbounded(T x) { return x; }\n\
             public @NonNull T explicitStrict(@NonNull T x) { return x; }\n\
             public @WarnNonNull T explicitWarn(@WarnNonNull T x) { return x; }\n\
             public @Nullable T explicitNullable(@Nullable T x) { return x; }\n\
             public @NullnessUnspecified T explicitUnspecified(@NullnessUnspecified T x) { return x; }\n\
             public U bareNonNullBound(U u) { return u; }\n\
             public V bareNullableBound(V v) { return v; }\n\
             public W bareErrorBound(W w) { return w; }\n\
             public T bareField;\n\
             public U boundedField;\n\
         }\n\
         @ParametersAreNonnullByDefault\n\
         public class Jsr305Box<T> { public void take(T x) {} }",
        Language::Java,
    );
    let (kt_sf, kt_file) = fixture.add_file_at("src/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();

    // Strict JSpecify (default in Kotlin 2.1+) and default JSR-305 (Warn, `@WarnNonNull` at WARN).
    {
        let db = fixture.db();
        let view = ClassViewKey::of_file(db, kt_file);
        let marked_box = source_owner(db, box_file, "p", &["MarkedBox"]);
        let tp = |idx| {
            Type::new(
                db,
                TypeKind::TypeParam {
                    owner: marked_box,
                    index: idx,
                },
                Nullability::Unknown,
            )
        };

        let (var_t, var_u, var_v, var_w) = (tp(0), tp(1), tp(2), tp(3));
        let bare_t = var_t.with_top_nullability(db, Nullability::NotNull);
        let dnn_t = definitely_non_null(db, view, var_t);
        let dnn_u = definitely_non_null(db, view, var_u);
        let bare_v = var_v.with_top_nullability(db, Nullability::NotNull);
        let bare_w = var_w.with_top_nullability(db, Nullability::NotNull);

        // 1. `@NullMarked` bare unbounded `T` stays `T` (`NotNull`), NOT `T & Any`.
        let (p_bare, r_bare) = enhance_method_from(db, kt_sf, marked_box, "bareUnbounded");
        assert_eq!(p_bare[0], bare_t);
        assert_eq!(r_bare.unwrap(), bare_t);
        assert_ne!(bare_t, dnn_t);

        // 2. Explicit strict `@NonNull T` inside `@NullMarked` promotes to `T & Any`.
        let (p_strict, r_strict) = enhance_method_from(db, kt_sf, marked_box, "explicitStrict");
        assert_eq!(p_strict[0], dnn_t);
        assert_eq!(r_strict.unwrap(), dnn_t);

        // 3. Explicit warn-mode `@NonNull` keeps base flexible `T!` and puts `T & Any` in `WarningEnhancement`.
        let (p_warn, r_warn) = enhance_method_from(db, kt_sf, marked_box, "explicitWarn");
        for warned in [p_warn[0], r_warn.unwrap()] {
            assert_eq!(warned.without_warning_enhancement(db), var_t);
            assert_eq!(warned.enhanced_for_warning(db), dnn_t);
            assert_eq!(
                warned.warning_enhancement(db).unwrap().origin,
                WarningEnhancementOrigin::JavaAnnotation
            );
        }

        // 4. Explicit `@Nullable T` -> `T?`, explicit `@NullnessUnspecified T` -> flexible `T!`.
        let (p_null, r_null) = enhance_method_from(db, kt_sf, marked_box, "explicitNullable");
        assert_eq!(p_null[0], var_t.or_null(db));
        assert_eq!(r_null.unwrap(), var_t.or_null(db));
        let (p_unspec, r_unspec) =
            enhance_method_from(db, kt_sf, marked_box, "explicitUnspecified");
        assert_eq!(p_unspec[0], var_t);
        assert_eq!(r_unspec.unwrap(), var_t);

        // 5. Non-null source bound `<U extends Bound>` -> `U & Any`; nullable `<V extends @Nullable Bound>`
        //    and unresolved `<W extends MissingBound>` stay bare `V` / `W`.
        let (p_u, r_u) = enhance_method_from(db, kt_sf, marked_box, "bareNonNullBound");
        assert_eq!(p_u[0], dnn_u);
        assert_eq!(r_u.unwrap(), dnn_u);
        let (p_v, r_v) = enhance_method_from(db, kt_sf, marked_box, "bareNullableBound");
        assert_eq!(p_v[0], bare_v);
        assert_eq!(r_v.unwrap(), bare_v);
        let (p_w, r_w) = enhance_method_from(db, kt_sf, marked_box, "bareErrorBound");
        assert_eq!(p_w[0], bare_w);
        assert_eq!(r_w.unwrap(), bare_w);

        // 6. Fields follow the exact same distinction between unbounded `T` and bounded `U`.
        assert_eq!(
            enhance_field_from(db, kt_sf, marked_box, "bareField"),
            bare_t
        );
        assert_eq!(
            enhance_field_from(db, kt_sf, marked_box, "boundedField"),
            dnn_u
        );
    }

    // 7. JSR-305 `@ParametersAreNonnullByDefault` under `-Xjsr305=strict` (`keeps_type_variables == false`)
    //    promotes bare unbounded `T` to `T & Any`.
    attach_kotlinc_options(&mut fixture, &["-Xjsr305=strict"]);
    {
        let db = fixture.db();
        let view = ClassViewKey::of_file(db, kt_file);
        let jsr_box = source_owner(db, box_file, "p", &["Jsr305Box"]);
        let jsr_t = Type::new(
            db,
            TypeKind::TypeParam {
                owner: jsr_box,
                index: 0,
            },
            Nullability::Unknown,
        );
        let (p_jsr, _) = enhance_method_from(db, kt_sf, jsr_box, "take");
        assert_eq!(p_jsr[0], definitely_non_null(db, view, jsr_t));
    }

    // 8. Warning-mode `@NullMarked` (`-Xjspecify-annotations=warn`) makes NO claim about bare `T`.
    attach_kotlinc_options(&mut fixture, &["-Xjspecify-annotations=warn"]);
    {
        let db = fixture.db();
        let marked_box = source_owner(db, box_file, "p", &["MarkedBox"]);
        let var_t = Type::new(
            db,
            TypeKind::TypeParam {
                owner: marked_box,
                index: 0,
            },
            Nullability::Unknown,
        );
        let (p_wm, r_wm) = enhance_method_from(db, kt_sf, marked_box, "bareUnbounded");
        assert_eq!(p_wm[0], var_t);
        assert_eq!(p_wm[0].warning_enhancement(db), None);
        assert_eq!(r_wm.unwrap(), var_t);
        assert_eq!(r_wm.unwrap().warning_enhancement(db), None);
    }
}

// ── 2. Language guards & invalid-target no-ops ───────────────────────────────

#[test]
fn java_reader_kotlin_owner_and_non_matching_targets_are_no_ops() {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jspecify_type_use_stubs(&mut fixture);

    let (java_sf, java_file) = fixture.add_file_at(
        "src/p/Api.java",
        "package p;\n\
         import java.util.List;\n\
         import org.jspecify.annotations.*;\n\
         @NullMarked public class Api {\n\
             public String fieldVal;\n\
             public @org.jetbrains.annotations.Unmodifiable List<@Nullable String> get(String a) { return null; }\n\
         }",
        Language::Java,
    );
    let (kt_sf, kt_file) = fixture.add_file_at(
        "src/p/KtOwner.kt",
        "package p\nclass KtOwner { val prop: String = \"\"; fun f(x: String): String = x }",
        Language::Kotlin,
    );
    fixture.seal_workspace();

    let db = fixture.db();
    let java_owner = source_owner(db, java_file, "p", &["Api"]);
    let kt_owner = source_owner(db, kt_file, "p", &["KtOwner"]);

    // 1. Java reader (`fim.language == Language::Java`) is a complete no-op.
    let (java_params, java_ret) = enhance_method_from(db, java_sf, java_owner, "get");
    assert_eq!(java_params[0].nullability(db), Nullability::Unknown);
    assert_eq!(java_ret.unwrap().nullability(db), Nullability::Unknown);
    assert_eq!(applied_base_fqn(db, java_ret.unwrap()), "java.util.List");
    assert_eq!(
        enhance_field_from(db, java_sf, java_owner, "fieldVal").nullability(db),
        Nullability::Unknown
    );

    // 2. Kotlin owner, error origin, missing file, missing class, wrong member kind, and out-of-range index are no-ops.
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let kt_fim = file_import_map(db, kt_sf);
    let ctx = NullabilityScope {
        db,
        view: kt_view,
        file: kt_file,
        fim: &kt_fim,
    };
    let str_file = fixture
        .db()
        .workspace()
        .unwrap()
        .files(db)
        .iter()
        .copied()
        .find(|&f| {
            db.lookup_file(f)
                .is_some_and(|sf| sf.path(db).ends_with("String.java"))
        })
        .unwrap();
    let flex_str = Type::new(
        db,
        TypeKind::Applied {
            base: source_owner(db, str_file, "java.lang", &["String"]),
            args: Box::default(),
            outer: None,
        },
        Nullability::Unknown,
    );

    for bad_owner in [
        kt_owner,
        TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &["Err"])),
        TypeId::new(
            db,
            DeclOrigin::Source(FileId::new(8_888)),
            FqName::from_segments("p", &["Ghost"]),
        ),
        TypeId::new(
            db,
            DeclOrigin::Source(java_file),
            FqName::from_segments("p", &["Missing"]),
        ),
    ] {
        let (mut p, mut r) = ([flex_str], Some(flex_str));
        enhance_java_member_signature(ctx, bad_owner, 0, &[], None, &mut p, &mut r);
        assert_eq!(p[0], flex_str);
        assert_eq!(r, Some(flex_str));
        assert_eq!(
            enhance_java_field_type(ctx, bad_owner, 0, flex_str),
            flex_str
        );
    }

    for idx in [0u32, 99u32] {
        let (mut p, mut r) = ([flex_str], Some(flex_str));
        enhance_java_member_signature(ctx, java_owner, idx, &[], None, &mut p, &mut r);
        assert_eq!(p[0], flex_str);
        assert_eq!(r, Some(flex_str));
    }
    for idx in [1u32, 99u32] {
        assert_eq!(
            enhance_java_field_type(ctx, java_owner, idx, flex_str),
            flex_str
        );
    }
}

// ── 3. Explicit nullability annotations across every supported ecosystem ─────

#[test]
fn explicit_annotations_cover_all_supported_families_and_jsr305_when_arguments() {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jspecify_type_use_stubs(&mut fixture);
    add_jsr305_and_migration_stubs(&mut fixture);

    let (_, java_file) = fixture.add_file_at(
        "src/p/AllFamilies.java",
        "package p;\n\
         import javax.annotation.Nonnull;\n\
         import javax.annotation.meta.When;\n\
         @org.jspecify.annotations.NullMarked\n\
         public class AllFamilies {\n\
             public @org.jspecify.annotations.Nullable String jspecifyNull() { return null; }\n\
             public @org.jspecify.nullness.Nullable String jspecifyLegacyNull() { return null; }\n\
             public @org.jspecify.annotations.NonNull String jspecifyNonNull() { return null; }\n\
             public @org.jspecify.annotations.NullnessUnspecified String jspecifyUnspec() { return null; }\n\
             public @org.jspecify.nullness.NullnessUnspecified String jspecifyLegacyUnspec() { return null; }\n\
             public @javax.annotation.Nullable String jsrNullable() { return null; }\n\
             public @javax.annotation.CheckForNull String jsrCheckForNull() { return null; }\n\
             public @Nonnull String jsrNonnullDefault() { return null; }\n\
             public @Nonnull(when = When.ALWAYS) String jsrNonnullAlways() { return null; }\n\
             public @Nonnull(when = When.MAYBE) String jsrNonnullMaybe() { return null; }\n\
             public @Nonnull(when = When.NEVER) String jsrNonnullNever() { return null; }\n\
             public @Nonnull(when = When.UNKNOWN) String jsrNonnullUnknown() { return null; }\n\
             public @Nonnull(When.MAYBE) String jsrNonnullPositionalMaybe() { return null; }\n\
             public @Nonnull(when = When.OTHER) String jsrNonnullOther() { return null; }\n\
             public @org.jetbrains.annotations.Nullable String annNull() { return null; }\n\
             public @org.jetbrains.annotations.NotNull String annNonNull() { return null; }\n\
             public @jakarta.annotation.Nullable String jakartaNull() { return null; }\n\
             public @jakarta.annotation.Nonnull String jakartaNonNull() { return null; }\n\
             public @android.annotation.Nullable String androidNull() { return null; }\n\
             public @android.annotation.NonNull String androidNonNull() { return null; }\n\
             public @androidx.annotation.Nullable String androidxNull() { return null; }\n\
             public @androidx.annotation.NonNull String androidxNonNull() { return null; }\n\
             public @androidx.annotation.RecentlyNullable String recentlyNull() { return null; }\n\
             public @androidx.annotation.RecentlyNonNull String recentlyNonNull() { return null; }\n\
             public @android.support.annotation.Nullable String supportNull() { return null; }\n\
             public @android.support.annotation.NonNull String supportNonNull() { return null; }\n\
             public @com.android.annotations.Nullable String comAndroidNull() { return null; }\n\
             public @com.android.annotations.NonNull String comAndroidNonNull() { return null; }\n\
             public @edu.umd.cs.findbugs.annotations.Nullable String fbNull() { return null; }\n\
             public @edu.umd.cs.findbugs.annotations.CheckForNull String fbCheck() { return null; }\n\
             public @edu.umd.cs.findbugs.annotations.PossiblyNull String fbPossibly() { return null; }\n\
             public @edu.umd.cs.findbugs.annotations.NonNull String fbNonNull() { return null; }\n\
             public @org.eclipse.jdt.annotation.Nullable String eclipseNull() { return null; }\n\
             public @org.eclipse.jdt.annotation.NonNull String eclipseNonNull() { return null; }\n\
             public @org.checkerframework.checker.nullness.qual.Nullable String checkerNull() { return null; }\n\
             public @org.checkerframework.checker.nullness.qual.NonNull String checkerNonNull() { return null; }\n\
             public @org.checkerframework.checker.nullness.compatqual.NullableDecl String checkerCompatNull() { return null; }\n\
             public @org.checkerframework.checker.nullness.compatqual.NonNullDecl String checkerCompatNonNull() { return null; }\n\
             public @io.reactivex.rxjava3.annotations.Nullable String rx3Null() { return null; }\n\
             public @io.reactivex.rxjava3.annotations.NonNull String rx3NonNull() { return null; }\n\
             public @io.reactivex.annotations.Nullable String rx2Null() { return null; }\n\
             public @io.reactivex.annotations.NonNull String rx2NonNull() { return null; }\n\
             public @io.vertx.codegen.annotations.Nullable String vertxNull() { return null; }\n\
             public @org.springframework.lang.Nullable String springNull() { return null; }\n\
             public @org.springframework.lang.NonNull String springNonNull() { return null; }\n\
             public @lombok.NonNull String lombokNonNull() { return null; }\n\
         }",
        Language::Java,
    );
    let (kt_sf, _) = fixture.add_file_at("src/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();

    let db = fixture.db();
    let owner = source_owner(db, java_file, "p", &["AllFamilies"]);

    for m in [
        "jspecifyNull",
        "jspecifyLegacyNull",
        "jsrNullable",
        "jsrCheckForNull",
        "jsrNonnullMaybe",
        "jsrNonnullNever",
        "jsrNonnullPositionalMaybe",
        "annNull",
        "jakartaNull",
        "androidNull",
        "androidxNull",
        "supportNull",
        "comAndroidNull",
        "fbNull",
        "fbCheck",
        "fbPossibly",
        "eclipseNull",
        "checkerNull",
        "checkerCompatNull",
        "rx3Null",
        "rx2Null",
        "vertxNull",
    ] {
        let ty = enhance_method_from(db, kt_sf, owner, m).1.unwrap();
        assert_eq!(ty.nullability(db), Nullability::Nullable, "{m}");
        assert_eq!(ty.warning_enhancement(db), None, "{m}");
    }

    for m in [
        "jspecifyNonNull",
        "jsrNonnullDefault",
        "jsrNonnullAlways",
        "jsrNonnullOther",
        "annNonNull",
        "jakartaNonNull",
        "androidNonNull",
        "androidxNonNull",
        "supportNonNull",
        "comAndroidNonNull",
        "fbNonNull",
        "eclipseNonNull",
        "checkerNonNull",
        "checkerCompatNonNull",
        "rx3NonNull",
        "rx2NonNull",
        "lombokNonNull",
    ] {
        let ty = enhance_method_from(db, kt_sf, owner, m).1.unwrap();
        assert_eq!(ty.nullability(db), Nullability::NotNull, "{m}");
        assert_eq!(ty.warning_enhancement(db), None, "{m}");
    }

    for m in [
        "jspecifyUnspec",
        "jspecifyLegacyUnspec",
        "jsrNonnullUnknown",
    ] {
        let ty = enhance_method_from(db, kt_sf, owner, m).1.unwrap();
        assert_eq!(ty.nullability(db), Nullability::Unknown, "{m}");
        assert_eq!(ty.warning_enhancement(db), None, "{m}");
    }

    for (m, expected_warn) in [
        ("recentlyNull", Nullability::Nullable),
        ("recentlyNonNull", Nullability::NotNull),
        ("springNull", Nullability::Nullable),
        ("springNonNull", Nullability::NotNull),
    ] {
        let ty = enhance_method_from(db, kt_sf, owner, m).1.unwrap();
        assert_eq!(ty.nullability(db), Nullability::Unknown, "{m}");
        assert_eq!(
            ty.enhanced_for_warning(db).nullability(db),
            expected_warn,
            "{m}"
        );
    }
}

#[test]
fn conflicting_and_mixed_strength_annotations_resolve_per_qualifier_agreement_rules() {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jspecify_type_use_stubs(&mut fixture);

    let (_, java_file) = fixture.add_file_at(
        "src/p/Conflicts.java",
        "package p; import org.jspecify.annotations.NullMarked;\n\
         public class Conflicts {\n\
             @org.jetbrains.annotations.Nullable @org.jetbrains.annotations.NotNull public String equalConflict() { return null; }\n\
             @org.jetbrains.annotations.NotNull @androidx.annotation.RecentlyNullable public String strictNonNullWins() { return null; }\n\
             @androidx.annotation.RecentlyNonNull @org.jetbrains.annotations.Nullable public String strictNullableWins() { return null; }\n\
             @NullMarked public static class MarkedConflicts {\n\
                 @org.jetbrains.annotations.Nullable @org.jetbrains.annotations.NotNull public String fallbackToMarked() { return null; }\n\
             }\n\
         }",
        Language::Java,
    );
    let (kt_sf, _) = fixture.add_file_at("src/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();

    let db = fixture.db();
    let owner = source_owner(db, java_file, "p", &["Conflicts"]);
    let marked = source_owner(db, java_file, "p", &["Conflicts", "MarkedConflicts"]);

    let r_eq = enhance_method_from(db, kt_sf, owner, "equalConflict")
        .1
        .unwrap();
    assert_eq!(r_eq.nullability(db), Nullability::Unknown);
    assert_eq!(r_eq.warning_enhancement(db), None);

    assert_eq!(
        enhance_method_from(db, kt_sf, marked, "fallbackToMarked")
            .1
            .unwrap()
            .nullability(db),
        Nullability::NotNull
    );

    let r_snn = enhance_method_from(db, kt_sf, owner, "strictNonNullWins")
        .1
        .unwrap();
    assert_eq!(r_snn.nullability(db), Nullability::NotNull);
    assert_eq!(r_snn.warning_enhancement(db), None);

    let r_sn = enhance_method_from(db, kt_sf, owner, "strictNullableWins")
        .1
        .unwrap();
    assert_eq!(r_sn.nullability(db), Nullability::Nullable);
    assert_eq!(r_sn.warning_enhancement(db), None);
}

// ── 4. Nested type arguments, wildcards, enclosing types, and arrays ─────────

#[test]
fn nested_type_arguments_wildcards_and_enclosing_outer_types_enhance_recursively() {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jspecify_type_use_stubs(&mut fixture);

    let (_, java_file) = fixture.add_file_at(
        "src/p/Generics.java",
        "package p;\n\
         import java.util.*;\n\
         import org.jspecify.annotations.*;\n\
         public class Outer<T> { public class Inner<U> {} }\n\
         public class Generics {\n\
             public List<@Nullable String> listOfNullable() { return null; }\n\
             public Map<@NonNull String, List<@Nullable Integer>> nestedMap() { return null; }\n\
             public List<? extends @Nullable String> covWildcard() { return null; }\n\
             public List<? super @NonNull String> contraWildcard() { return null; }\n\
             public List<?> starWildcard() { return null; }\n\
             public Outer<@Nullable String>.Inner<@NonNull Integer> enclosingArgs() { return null; }\n\
             public List<@Nullable Outer.Inner> outwardAnnotated() { return null; }\n\
             public List<Outer.@Nullable Inner> innerAnnotated() { return null; }\n\
             public List rawList() { return null; }\n\
             @NullMarked public static class MarkedGenerics {\n\
                 public Map<String, List<@Nullable Integer>> markedMap(\n\
                     List<? extends String> cov,\n\
                     List<? super String> contra,\n\
                     List<?> star,\n\
                     List<@NullnessUnspecified String> unspec\n\
                 ) { return null; }\n\
                 public Outer<String>.Inner<Integer> markedEnclosing() { return null; }\n\
             }\n\
         }",
        Language::Java,
    );
    let (kt_sf, _) = fixture.add_file_at("src/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();

    let db = fixture.db();
    let owner = source_owner(db, java_file, "p", &["Generics"]);
    let marked = source_owner(db, java_file, "p", &["Generics", "MarkedGenerics"]);

    let list_ty = enhance_method_from(db, kt_sf, owner, "listOfNullable")
        .1
        .unwrap();
    assert_eq!(list_ty.nullability(db), Nullability::Unknown);
    let [TypeArg::Invariant(elem)] = applied_args(db, list_ty) else {
        panic!("List arg");
    };
    assert_eq!(elem.nullability(db), Nullability::Nullable);

    let map_ty = enhance_method_from(db, kt_sf, owner, "nestedMap")
        .1
        .unwrap();
    let [TypeArg::Invariant(k), TypeArg::Invariant(v)] = applied_args(db, map_ty) else {
        panic!("Map args");
    };
    assert_eq!(k.nullability(db), Nullability::NotNull);
    assert_eq!(v.nullability(db), Nullability::Unknown);
    let [TypeArg::Invariant(inner_int)] = applied_args(db, *v) else {
        panic!("List<Integer> arg");
    };
    assert_eq!(inner_int.nullability(db), Nullability::Nullable);
    assert_eq!(applied_base_fqn(db, *inner_int), "kotlin.Int");

    let [TypeArg::Covariant(cov_ty)] = applied_args(
        db,
        enhance_method_from(db, kt_sf, owner, "covWildcard")
            .1
            .unwrap(),
    ) else {
        panic!("cov wildcard");
    };
    assert_eq!(cov_ty.nullability(db), Nullability::Nullable);

    let [TypeArg::Contravariant(contra_ty)] = applied_args(
        db,
        enhance_method_from(db, kt_sf, owner, "contraWildcard")
            .1
            .unwrap(),
    ) else {
        panic!("contra wildcard");
    };
    assert_eq!(contra_ty.nullability(db), Nullability::NotNull);
    assert_eq!(
        applied_args(
            db,
            enhance_method_from(db, kt_sf, owner, "starWildcard")
                .1
                .unwrap()
        ),
        &[TypeArg::Star]
    );

    // Enclosing parameterized outer type: `Outer<@Nullable String>.Inner<@NonNull Integer>`.
    let enc_ty = enhance_method_from(db, kt_sf, owner, "enclosingArgs")
        .1
        .unwrap();
    let TypeKind::Applied { args, outer, .. } = enc_ty.kind(db) else {
        panic!("Applied");
    };
    let [TypeArg::Invariant(inner_u)] = args.as_ref() else {
        panic!("Inner arg");
    };
    assert_eq!(inner_u.nullability(db), Nullability::NotNull);
    let [TypeArg::Invariant(outer_t)] = applied_args(db, outer.expect("outer")) else {
        panic!("Outer arg");
    };
    assert_eq!(outer_t.nullability(db), Nullability::Nullable);

    // `outward == 1` (`@Nullable Outer.Inner`) is skipped for `Inner`; `outward == 0` (`Outer.@Nullable Inner`) applies.
    let [TypeArg::Invariant(outward_inner)] = applied_args(
        db,
        enhance_method_from(db, kt_sf, owner, "outwardAnnotated")
            .1
            .unwrap(),
    ) else {
        panic!("outward arg");
    };
    assert_eq!(outward_inner.nullability(db), Nullability::Unknown);
    let [TypeArg::Invariant(inner_ann)] = applied_args(
        db,
        enhance_method_from(db, kt_sf, owner, "innerAnnotated")
            .1
            .unwrap(),
    ) else {
        panic!("inner arg");
    };
    assert_eq!(inner_ann.nullability(db), Nullability::Nullable);

    let raw_list = enhance_method_from(db, kt_sf, owner, "rawList").1.unwrap();
    assert_eq!(raw_list.nullability(db), Nullability::Unknown);
    assert!(applied_args(db, raw_list).is_empty());

    // `@NullMarked` enhances nested args, wildcard bounds, and enclosing outer type args.
    let (p_m, r_m) = enhance_method_from(db, kt_sf, marked, "markedMap");
    let [TypeArg::Covariant(m_cov)] = applied_args(db, p_m[0]) else {
        panic!("cov");
    };
    assert_eq!(m_cov.nullability(db), Nullability::NotNull);
    let [TypeArg::Contravariant(m_contra)] = applied_args(db, p_m[1]) else {
        panic!("contra");
    };
    assert_eq!(m_contra.nullability(db), Nullability::NotNull);
    assert_eq!(applied_args(db, p_m[2]), &[TypeArg::Star]);
    let [TypeArg::Invariant(m_unspec)] = applied_args(db, p_m[3]) else {
        panic!("unspec");
    };
    assert_eq!(m_unspec.nullability(db), Nullability::Unknown);

    let m_ret = r_m.unwrap();
    assert_eq!(m_ret.nullability(db), Nullability::NotNull);
    let [TypeArg::Invariant(mk), TypeArg::Invariant(mv)] = applied_args(db, m_ret) else {
        panic!("Map");
    };
    assert_eq!(mk.nullability(db), Nullability::NotNull);
    assert_eq!(mv.nullability(db), Nullability::NotNull);
    let [TypeArg::Invariant(m_int)] = applied_args(db, *mv) else {
        panic!("List");
    };
    assert_eq!(m_int.nullability(db), Nullability::Nullable);

    let m_enc = enhance_method_from(db, kt_sf, marked, "markedEnclosing")
        .1
        .unwrap();
    let TypeKind::Applied {
        args: m_args,
        outer: m_outer,
        ..
    } = m_enc.kind(db)
    else {
        panic!("Applied");
    };
    let [TypeArg::Invariant(mu)] = m_args.as_ref() else {
        panic!("Inner");
    };
    let [TypeArg::Invariant(mt)] = applied_args(db, m_outer.expect("outer")) else {
        panic!("Outer");
    };
    assert_eq!(mu.nullability(db), Nullability::NotNull);
    assert_eq!(mt.nullability(db), Nullability::NotNull);
}

#[test]
fn arrays_and_multidimensional_arrays_separate_type_use_and_declaration_annotations_and_update_flexible_bounds()
 {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jspecify_type_use_stubs(&mut fixture);
    add_jsr305_and_migration_stubs(&mut fixture);

    // Make `org.jetbrains.annotations.Nullable` explicitly declaration-only (`@Target({METHOD, PARAMETER, FIELD})`).
    fixture.add_file_at(
        "stubs/org/jetbrains/annotations/Nullable.java",
        "package org.jetbrains.annotations; import java.lang.annotation.*;\n\
         @Target({ElementType.METHOD, ElementType.PARAMETER, ElementType.FIELD})\n\
         public @interface Nullable {}",
        Language::Java,
    );

    let (_, java_file) = fixture.add_file_at(
        "src/p/Arrays.java",
        "package p;\n\
         import org.jspecify.annotations.*;\n\
         public class Arrays {\n\
             @Nullable public String[] typeUseOnElement() { return null; }\n\
             @org.jetbrains.annotations.Nullable public String[] declOnlyOnArray() { return null; }\n\
             public String @Nullable [] bracketNullable() { return null; }\n\
             @Nullable public String @NonNull [] nullableElemNonNullArr() { return null; }\n\
             public String @Nullable [] @NonNull [] multiDimBrackets() { return null; }\n\
             @Nullable public String[][] multiDimTypeUse() { return null; }\n\
             public int @Nullable [] nullablePrimitiveArray() { return null; }\n\
             @NullMarked public static class MarkedArrays {\n\
                 public String[][] markedMatrix() { return null; }\n\
                 public int[] markedIntArray() { return null; }\n\
             }\n\
         }",
        Language::Java,
    );
    let (kt_sf, kt_file) = fixture.add_file_at("src/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();

    let db = fixture.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let owner = source_owner(db, java_file, "p", &["Arrays"]);
    let marked = source_owner(db, java_file, "p", &["Arrays", "MarkedArrays"]);

    let assert_flex = |ty: Type<'_>, top: Nullability, lo: Nullability, hi: Nullability| {
        assert_eq!(ty.nullability(db), top);
        let TypeKind::Flexible { lower, upper } = ty.kind(db) else {
            panic!(
                "expected Kotlin flexible reference array, got {:?}",
                ty.kind(db)
            );
        };
        assert_eq!(lower.nullability(db), lo);
        assert_eq!(upper.nullability(db), hi);
    };

    // 1. `@Nullable String[]` (type-use): outer flexible `(NotNull..Nullable)`, element `Nullable`.
    let a1 = enhance_method_from(db, kt_sf, owner, "typeUseOnElement")
        .1
        .unwrap();
    assert_flex(
        a1,
        Nullability::Unknown,
        Nullability::NotNull,
        Nullability::Nullable,
    );
    assert_eq!(
        array_element(db, view, a1).unwrap().nullability(db),
        Nullability::Nullable
    );

    // 2. Declaration-only `@Nullable String[]` & `String @Nullable []`: outer `Nullable` on both bounds, element `Unknown`.
    for m in ["declOnlyOnArray", "bracketNullable"] {
        let a = enhance_method_from(db, kt_sf, owner, m).1.unwrap();
        assert_flex(
            a,
            Nullability::Nullable,
            Nullability::Nullable,
            Nullability::Nullable,
        );
        assert_eq!(
            array_element(db, view, a).unwrap().nullability(db),
            Nullability::Unknown,
            "{m}"
        );
    }

    // 3. `@Nullable String @NonNull []`: outer `NotNull` on both bounds, element `Nullable`.
    let a4 = enhance_method_from(db, kt_sf, owner, "nullableElemNonNullArr")
        .1
        .unwrap();
    assert_flex(
        a4,
        Nullability::NotNull,
        Nullability::NotNull,
        Nullability::NotNull,
    );
    assert_eq!(
        array_element(db, view, a4).unwrap().nullability(db),
        Nullability::Nullable
    );

    // 4. `String @Nullable [] @NonNull []`: outer `Nullable`, inner `NotNull`, leaf `Unknown`.
    let a5 = enhance_method_from(db, kt_sf, owner, "multiDimBrackets")
        .1
        .unwrap();
    assert_flex(
        a5,
        Nullability::Nullable,
        Nullability::Nullable,
        Nullability::Nullable,
    );
    let inner5 = array_element(db, view, a5).unwrap();
    assert_flex(
        inner5,
        Nullability::NotNull,
        Nullability::NotNull,
        Nullability::NotNull,
    );
    assert_eq!(
        array_element(db, view, inner5).unwrap().nullability(db),
        Nullability::Unknown
    );

    // 5. `@Nullable String[][]`: outer & inner flexible, leaf `Nullable`.
    let a6 = enhance_method_from(db, kt_sf, owner, "multiDimTypeUse")
        .1
        .unwrap();
    assert_flex(
        a6,
        Nullability::Unknown,
        Nullability::NotNull,
        Nullability::Nullable,
    );
    let inner6 = array_element(db, view, a6).unwrap();
    assert_flex(
        inner6,
        Nullability::Unknown,
        Nullability::NotNull,
        Nullability::Nullable,
    );
    assert_eq!(
        array_element(db, view, inner6).unwrap().nullability(db),
        Nullability::Nullable
    );

    // 6. `int @Nullable []`: `kotlin.IntArray?`, primitive element stays `kotlin.Int`.
    let a7 = enhance_method_from(db, kt_sf, owner, "nullablePrimitiveArray")
        .1
        .unwrap();
    assert_eq!(applied_base_fqn(db, a7), "kotlin.IntArray");
    assert_eq!(a7.nullability(db), Nullability::Nullable);
    let elem7 = array_element(db, view, a7).unwrap();
    assert_eq!(primitive_of(db, elem7), Some(PrimitiveType::Int));
    assert_eq!(elem7.nullability(db), Nullability::NotNull);

    // 7. `@NullMarked`: every dimension and element of `String[][]` is `NotNull`; `int[]` is non-null `kotlin.IntArray`.
    let am = enhance_method_from(db, kt_sf, marked, "markedMatrix")
        .1
        .unwrap();
    assert_flex(
        am,
        Nullability::NotNull,
        Nullability::NotNull,
        Nullability::NotNull,
    );
    let inner_m = array_element(db, view, am).unwrap();
    assert_flex(
        inner_m,
        Nullability::NotNull,
        Nullability::NotNull,
        Nullability::NotNull,
    );
    assert_eq!(
        array_element(db, view, inner_m).unwrap().nullability(db),
        Nullability::NotNull
    );

    let int_arr = enhance_method_from(db, kt_sf, marked, "markedIntArray")
        .1
        .unwrap();
    assert_eq!(applied_base_fqn(db, int_arr), "kotlin.IntArray");
    assert_eq!(int_arr.nullability(db), Nullability::NotNull);
}
