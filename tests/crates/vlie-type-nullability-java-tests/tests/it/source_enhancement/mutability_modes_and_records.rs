// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source mutability annotations, nullability modes, Java records, and special types.

use super::*;

// ── 5. Mutability annotations (`@Unmodifiable` / `@UnmodifiableView`) ────────

#[test]
fn unmodifiable_annotations_map_collections_in_strict_warn_and_ignore_modes() {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jspecify_type_use_stubs(&mut fixture);

    let (_, java_file) = fixture.add_file_at(
        "src/p/Collections.java",
        "package p;\n\
         import java.util.*;\n\
         import org.jspecify.annotations.Nullable;\n\
         public class Collections {\n\
             @org.jetbrains.annotations.Unmodifiable public List<@Nullable String> unmodList() { return null; }\n\
             @org.jetbrains.annotations.UnmodifiableView public Set<String> unmodSet() { return null; }\n\
             @org.jetbrains.annotations.Unmodifiable public Map<String, Integer> unmodMap() { return null; }\n\
             @org.jetbrains.annotations.Unmodifiable public Collection<String> unmodCollection() { return null; }\n\
             @org.jetbrains.annotations.Unmodifiable public Iterable<String> unmodIterable() { return null; }\n\
             @org.jetbrains.annotations.Unmodifiable public Iterator<String> unmodIterator() { return null; }\n\
             @org.jetbrains.annotations.Unmodifiable public ListIterator<String> unmodListIterator() { return null; }\n\
             @org.jetbrains.annotations.NotNull @org.jetbrains.annotations.Unmodifiable public List<String> strictNullAndUnmod() { return null; }\n\
             @androidx.annotation.RecentlyNullable @org.jetbrains.annotations.Unmodifiable public List<String> warnNullAndUnmod() { return null; }\n\
             @org.jetbrains.annotations.Unmodifiable public String nonCollection() { return null; }\n\
             @org.jetbrains.annotations.Unmodifiable public List<String> unmodField;\n\
         }",
        Language::Java,
    );
    let (kt_sf, _) = fixture.add_file_at("src/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();

    // 1. Kotlin 2.5 (strict mutability): maps every supported collection to `kotlin.collections.*`.
    {
        let db = fixture.db();
        let owner = source_owner(db, java_file, "p", &["Collections"]);
        for (method, expected_ro) in [
            ("unmodList", "kotlin.collections.List"),
            ("unmodSet", "kotlin.collections.Set"),
            ("unmodMap", "kotlin.collections.Map"),
            ("unmodCollection", "kotlin.collections.Collection"),
            ("unmodIterable", "kotlin.collections.Iterable"),
            ("unmodIterator", "kotlin.collections.Iterator"),
            ("unmodListIterator", "kotlin.collections.ListIterator"),
        ] {
            let ty = enhance_method_from(db, kt_sf, owner, method).1.unwrap();
            assert_eq!(applied_base_fqn(db, ty), expected_ro, "{method}");
            assert_eq!(ty.warning_enhancement(db), None, "{method}");
        }

        let r_list = enhance_method_from(db, kt_sf, owner, "unmodList")
            .1
            .unwrap();
        let [TypeArg::Invariant(elem)] = applied_args(db, r_list) else {
            panic!("List arg");
        };
        assert_eq!(elem.nullability(db), Nullability::Nullable);

        // Strict mutability + warn nullability -> base `kotlin.collections.List!`, warning `kotlin.collections.List?`.
        let wn = enhance_method_from(db, kt_sf, owner, "warnNullAndUnmod")
            .1
            .unwrap();
        assert_eq!(applied_base_fqn(db, wn), "kotlin.collections.List");
        assert_eq!(wn.nullability(db), Nullability::Unknown);
        let ew = wn.warning_enhancement(db).expect("warning enhancement");
        assert_eq!(ew.origin, WarningEnhancementOrigin::JavaAnnotation);
        assert_eq!(applied_base_fqn(db, ew.ty), "kotlin.collections.List");
        assert_eq!(ew.ty.nullability(db), Nullability::Nullable);

        // Non-collection stays `kotlin.String`; field mutability maps to `kotlin.collections.List`.
        let str_ty = enhance_method_from(db, kt_sf, owner, "nonCollection")
            .1
            .unwrap();
        assert_eq!(applied_base_fqn(db, str_ty), "kotlin.String");
        assert_eq!(str_ty.warning_enhancement(db), None);
        assert_eq!(
            applied_base_fqn(db, enhance_field_from(db, kt_sf, owner, "unmodField")),
            "kotlin.collections.List"
        );
    }

    // 2. Kotlin 2.4 (warn mutability): base stays `java.util.List`, warning carries `kotlin.collections.List`.
    set_kotlin_version(&mut fixture, KotlinVersion::V2_4, None);
    {
        let db = fixture.db();
        let owner = source_owner(db, java_file, "p", &["Collections"]);
        for (method, exp_base_null, exp_warn_null) in [
            ("unmodList", Nullability::Unknown, Nullability::Unknown),
            (
                "strictNullAndUnmod",
                Nullability::NotNull,
                Nullability::NotNull,
            ),
            (
                "warnNullAndUnmod",
                Nullability::Unknown,
                Nullability::Nullable,
            ),
        ] {
            let ty = enhance_method_from(db, kt_sf, owner, method).1.unwrap();
            assert_eq!(applied_base_fqn(db, ty), "java.util.List", "{method}");
            assert_eq!(ty.nullability(db), exp_base_null, "{method}");
            let ew = ty.warning_enhancement(db).expect("warn mutability");
            assert_eq!(ew.origin, WarningEnhancementOrigin::JavaAnnotation);
            assert_eq!(
                applied_base_fqn(db, ew.ty),
                "kotlin.collections.List",
                "{method}"
            );
            assert_eq!(ew.ty.nullability(db), exp_warn_null, "{method}");
        }
        assert_eq!(
            enhance_method_from(db, kt_sf, owner, "nonCollection")
                .1
                .unwrap()
                .warning_enhancement(db),
            None
        );
    }

    // 3. Per-annotation ignore via `-Xnullability-annotations=@org.jetbrains.annotations.Unmodifiable:ignore`.
    set_kotlin_version(&mut fixture, KotlinVersion::V2_5, None);
    attach_kotlinc_options(
        &mut fixture,
        &["-Xnullability-annotations=@org.jetbrains.annotations.Unmodifiable:ignore"],
    );
    {
        let db = fixture.db();
        let owner = source_owner(db, java_file, "p", &["Collections"]);
        let list_ty = enhance_method_from(db, kt_sf, owner, "unmodList")
            .1
            .unwrap();
        assert_eq!(applied_base_fqn(db, list_ty), "java.util.List");
        assert_eq!(list_ty.warning_enhancement(db), None);
        assert_eq!(
            applied_base_fqn(
                db,
                enhance_method_from(db, kt_sf, owner, "unmodSet").1.unwrap()
            ),
            "kotlin.collections.Set"
        );
    }

    // 4. Older kotlinc (2.0.0) before `KotlincChange::JavaMutabilityAnnotations` ignores mutability completely.
    let fc = FileCompilations::new(fixture.db(), BTreeMap::new(), BTreeMap::new());
    fixture.db_mut().set_file_compilations(fc);
    set_kotlin_version(
        &mut fixture,
        KotlinVersion::V2_0,
        Some(KotlinCompilerVersion::new(2, 0, 0)),
    );
    {
        let db = fixture.db();
        let owner = source_owner(db, java_file, "p", &["Collections"]);
        let set_ty = enhance_method_from(db, kt_sf, owner, "unmodSet").1.unwrap();
        assert_eq!(applied_base_fqn(db, set_ty), "java.util.Set");
        assert_eq!(set_ty.warning_enhancement(db), None);
    }
}

// ── 6. Java nullability settings modes (strict / warn / ignore & versions) ───

#[test]
fn nullability_settings_strict_warn_ignore_and_language_version_defaults() {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jspecify_type_use_stubs(&mut fixture);
    add_jsr305_and_migration_stubs(&mut fixture);

    let (_, java_file) = fixture.add_file_at(
        "src/p/Modes.java",
        "package p;\n\
         import java.util.List;\n\
         import org.jspecify.annotations.*;\n\
         @NullMarked public class Modes {\n\
             public String markedField;\n\
             public List<String> markedSig(String a, @Nullable String b) { return null; }\n\
             public @jakarta.annotation.Nullable String jakartaNull() { return null; }\n\
             public @io.vertx.codegen.annotations.Nullable String vertxNull() { return null; }\n\
             public @org.springframework.lang.NonNull String springNonNull() { return null; }\n\
             public @org.jetbrains.annotations.NotNull String annNotNull() { return null; }\n\
         }",
        Language::Java,
    );
    let (kt_sf, _) = fixture.add_file_at("src/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();

    // Case A: `-Xjspecify-annotations=warn` keeps top & nested positions flexible with `WarningEnhancement`.
    attach_kotlinc_options(&mut fixture, &["-Xjspecify-annotations=warn"]);
    {
        let db = fixture.db();
        let owner = source_owner(db, java_file, "p", &["Modes"]);
        let (p, r) = enhance_method_from(db, kt_sf, owner, "markedSig");
        assert_eq!(p[0].nullability(db), Nullability::Unknown);
        assert_eq!(
            p[0].enhanced_for_warning(db).nullability(db),
            Nullability::NotNull
        );
        assert_eq!(p[1].nullability(db), Nullability::Unknown);
        assert_eq!(
            p[1].enhanced_for_warning(db).nullability(db),
            Nullability::Nullable
        );

        let list_ty = r.unwrap();
        assert_eq!(list_ty.nullability(db), Nullability::Unknown);
        assert_eq!(
            list_ty.enhanced_for_warning(db).nullability(db),
            Nullability::NotNull
        );
        let [TypeArg::Invariant(elem)] = applied_args(db, list_ty) else {
            panic!("List arg");
        };
        assert_eq!(elem.nullability(db), Nullability::Unknown);
        assert_eq!(
            elem.enhanced_for_warning(db).nullability(db),
            Nullability::NotNull
        );

        let f = enhance_field_from(db, kt_sf, owner, "markedField");
        assert_eq!(f.nullability(db), Nullability::Unknown);
        assert_eq!(
            f.enhanced_for_warning(db).nullability(db),
            Nullability::NotNull
        );
    }

    // Case B: `-Xjspecify-annotations=ignore` leaves all JSpecify positions flexible with no warning.
    attach_kotlinc_options(&mut fixture, &["-Xjspecify-annotations=ignore"]);
    {
        let db = fixture.db();
        let owner = source_owner(db, java_file, "p", &["Modes"]);
        let (p, r) = enhance_method_from(db, kt_sf, owner, "markedSig");
        for ty in [
            p[0],
            p[1],
            r.unwrap(),
            enhance_field_from(db, kt_sf, owner, "markedField"),
        ] {
            assert_eq!(ty.nullability(db), Nullability::Unknown);
            assert_eq!(ty.warning_enhancement(db), None);
        }
        let [TypeArg::Invariant(elem)] = applied_args(db, r.unwrap()) else {
            panic!("List arg");
        };
        assert_eq!(elem.nullability(db), Nullability::Unknown);
        assert_eq!(elem.warning_enhancement(db), None);
    }

    // Case C: `-Xjsr305` and `-Xnullability-annotations` per-package / per-annotation overrides.
    attach_kotlinc_options(
        &mut fixture,
        &[
            "-Xjsr305=strict",
            "-Xnullability-annotations=@jakarta.annotation:warn",
        ],
    );
    {
        let db = fixture.db();
        let owner = source_owner(db, java_file, "p", &["Modes"]);
        assert_eq!(
            enhance_method_from(db, kt_sf, owner, "springNonNull")
                .1
                .unwrap()
                .nullability(db),
            Nullability::NotNull
        );
        let j = enhance_method_from(db, kt_sf, owner, "jakartaNull")
            .1
            .unwrap();
        assert_eq!(j.nullability(db), Nullability::Unknown);
        assert_eq!(
            j.enhanced_for_warning(db).nullability(db),
            Nullability::Nullable
        );
    }

    attach_kotlinc_options(
        &mut fixture,
        &[
            "-Xjspecify-annotations=ignore",
            "-Xjsr305=ignore",
            "-Xnullability-annotations=@org.jetbrains.annotations.NotNull:ignore",
        ],
    );
    {
        let db = fixture.db();
        let owner = source_owner(db, java_file, "p", &["Modes"]);
        for m in ["springNonNull", "annNotNull"] {
            let ty = enhance_method_from(db, kt_sf, owner, m).1.unwrap();
            assert_eq!(ty.nullability(db), Nullability::Unknown, "{m}");
            assert_eq!(ty.warning_enhancement(db), None, "{m}");
        }
    }

    // Case D: Language-version defaults (Kotlin 2.0 JSpecify warn; 2.3 Jakarta/Vert.x warn; 2.4 Jakarta strict, Vert.x warn).
    attach_kotlinc_options(&mut fixture, &[]);
    set_kotlin_version(&mut fixture, KotlinVersion::V2_0, None);
    {
        let db = fixture.db();
        let owner = source_owner(db, java_file, "p", &["Modes"]);
        let f = enhance_field_from(db, kt_sf, owner, "markedField");
        assert_eq!(f.nullability(db), Nullability::Unknown);
        assert_eq!(
            f.enhanced_for_warning(db).nullability(db),
            Nullability::NotNull
        );
    }

    set_kotlin_version(&mut fixture, KotlinVersion::V2_3, None);
    {
        let db = fixture.db();
        let owner = source_owner(db, java_file, "p", &["Modes"]);
        assert_eq!(
            enhance_field_from(db, kt_sf, owner, "markedField").nullability(db),
            Nullability::NotNull
        );
        for m in ["jakartaNull", "vertxNull"] {
            let ty = enhance_method_from(db, kt_sf, owner, m).1.unwrap();
            assert_eq!(ty.nullability(db), Nullability::Unknown, "{m}");
            assert_eq!(
                ty.enhanced_for_warning(db).nullability(db),
                Nullability::Nullable,
                "{m}"
            );
        }
    }

    set_kotlin_version(&mut fixture, KotlinVersion::V2_4, None);
    {
        let db = fixture.db();
        let owner = source_owner(db, java_file, "p", &["Modes"]);
        assert_eq!(
            enhance_method_from(db, kt_sf, owner, "jakartaNull")
                .1
                .unwrap()
                .nullability(db),
            Nullability::Nullable
        );
        let v = enhance_method_from(db, kt_sf, owner, "vertxNull")
            .1
            .unwrap();
        assert_eq!(v.nullability(db), Nullability::Unknown);
        assert_eq!(
            v.enhanced_for_warning(db).nullability(db),
            Nullability::Nullable
        );
    }
}

// ── 7. REGRESSION TEST 3: Java `record` implicit accessor, field, & ctor ─────

#[test]
fn java_record_implicit_accessor_propagates_component_type_use_and_record_scope_annotations() {
    // Implicit record accessors have no own annotations in source and propagate only
    // `TYPE_USE` component annotations (matching kotlinc 2.5.0); declaration-only
    // annotations like `@CheckForNull` acquire an accessor target in javac bytecode.
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jspecify_type_use_stubs(&mut fixture);
    add_java_files(
        &mut fixture,
        &[
            (
                "stubs/org/jetbrains/annotations/Unmodifiable.java",
                "package org.jetbrains.annotations; import java.lang.annotation.*;\n\
                 @Target(ElementType.TYPE_USE) public @interface Unmodifiable {}",
            ),
            (
                "stubs/javax/annotation/CheckForNull.java",
                "package javax.annotation; import java.lang.annotation.*;\n\
                 @Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER})\n\
                 public @interface CheckForNull {}",
            ),
        ],
    );

    let (_, rec_file) = fixture.add_file_at(
        "src/p/Records.java",
        "package p;\n\
         import java.util.List;\n\
         import org.jspecify.annotations.*;\n\
         import org.jetbrains.annotations.Unmodifiable;\n\
         import javax.annotation.CheckForNull;\n\
         @NullMarked public record UserRecord(\n\
             String requiredName,\n\
             @Nullable String nickname,\n\
             @NullnessUnspecified String legacyTag,\n\
             @Nullable @Unmodifiable List<@NonNull String> roles,\n\
             @CheckForNull String declOnlyAnnotated,\n\
             @Nullable String[] nullableElements,\n\
             int age\n\
         ) {}\n\
         @NullMarked public record ExplicitAccessorRecord(@Nullable String value) {\n\
             @NonNull public String value() { return \"\"; }\n\
         }",
        Language::Java,
    );
    let (kt_sf, kt_file) = fixture.add_file_at("src/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();

    let db = fixture.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let user_rec = source_owner(db, rec_file, "p", &["UserRecord"]);

    // 1. Plain, `@Nullable`, and `@NullnessUnspecified` components under `@NullMarked`.
    for (comp, exp) in [
        ("requiredName", Nullability::NotNull),
        ("nickname", Nullability::Nullable),
        ("legacyTag", Nullability::Unknown),
    ] {
        assert_eq!(
            enhance_method_from(db, kt_sf, user_rec, comp)
                .1
                .unwrap()
                .nullability(db),
            exp,
            "{comp} accessor"
        );
        assert_eq!(
            enhance_field_from(db, kt_sf, user_rec, comp).nullability(db),
            exp,
            "{comp} field"
        );
    }

    // 2. Combined `@Nullable @Unmodifiable List<@NonNull String>` component -> `kotlin.collections.List<String>?`.
    let roles_ty = enhance_method_from(db, kt_sf, user_rec, "roles").1.unwrap();
    assert_eq!(applied_base_fqn(db, roles_ty), "kotlin.collections.List");
    assert_eq!(roles_ty.nullability(db), Nullability::Nullable);
    let [TypeArg::Invariant(role_elem)] = applied_args(db, roles_ty) else {
        panic!("List arg");
    };
    assert_eq!(role_elem.nullability(db), Nullability::NotNull);

    // 3. Declaration-only `@CheckForNull`: NOT forwarded to implicit accessor (keeps `@NullMarked`),
    //    while record field reads all component annotations (`Nullable`).
    assert_eq!(
        enhance_method_from(db, kt_sf, user_rec, "declOnlyAnnotated")
            .1
            .unwrap()
            .nullability(db),
        Nullability::NotNull
    );
    assert_eq!(
        enhance_field_from(db, kt_sf, user_rec, "declOnlyAnnotated").nullability(db),
        Nullability::Nullable
    );

    // 4. `@Nullable String[]` component under `@NullMarked`: outer `NotNull`, element `Nullable`.
    let arr_ty = enhance_method_from(db, kt_sf, user_rec, "nullableElements")
        .1
        .unwrap();
    assert_eq!(arr_ty.nullability(db), Nullability::NotNull);
    assert_eq!(
        array_element(db, view, arr_ty).unwrap().nullability(db),
        Nullability::Nullable
    );

    // 5. Primitive component `int age` stays non-null `kotlin.Int`.
    let age_ty = enhance_method_from(db, kt_sf, user_rec, "age").1.unwrap();
    assert_eq!(primitive_of(db, age_ty), Some(PrimitiveType::Int));
    assert_eq!(age_ty.nullability(db), Nullability::NotNull);
    assert_eq!(
        primitive_of(db, enhance_field_from(db, kt_sf, user_rec, "age")),
        Some(PrimitiveType::Int)
    );

    // 6. Canonical constructor enhances every parameter from component annotations + `@NullMarked`.
    let ctor_params = enhance_constructor(db, kt_sf, user_rec);
    assert_eq!(ctor_params.len(), 7);
    assert_eq!(ctor_params[0].nullability(db), Nullability::NotNull);
    assert_eq!(ctor_params[1].nullability(db), Nullability::Nullable);
    assert_eq!(ctor_params[2].nullability(db), Nullability::Unknown);
    assert_eq!(
        applied_base_fqn(db, ctor_params[3]),
        "kotlin.collections.List"
    );
    assert_eq!(ctor_params[3].nullability(db), Nullability::Nullable);
    assert_eq!(ctor_params[4].nullability(db), Nullability::Nullable);
    assert_eq!(ctor_params[5].nullability(db), Nullability::NotNull);
    assert_eq!(
        array_element(db, view, ctor_params[5])
            .unwrap()
            .nullability(db),
        Nullability::Nullable
    );
    assert_eq!(primitive_of(db, ctor_params[6]), Some(PrimitiveType::Int));

    // 7. Explicit accessor override (`m.ast_id != class_item.ast_id`) uses its own `@NonNull`, not component `@Nullable`.
    let explicit_rec = source_owner(db, rec_file, "p", &["ExplicitAccessorRecord"]);
    assert_eq!(
        enhance_method_from(db, kt_sf, explicit_rec, "value")
            .1
            .unwrap()
            .nullability(db),
        Nullability::NotNull
    );
    assert_eq!(
        enhance_field_from(db, kt_sf, explicit_rec, "value").nullability(db),
        Nullability::Nullable
    );
}

// ── 8. Constructors, fields, enum constants, primitives, Error & Never ───────

#[test]
fn constructors_fields_enum_constants_primitives_and_special_type_kinds_behave_cleanly() {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jspecify_type_use_stubs(&mut fixture);
    add_jsr305_and_migration_stubs(&mut fixture);

    let (_, java_file) = fixture.add_file_at(
        "src/p/Members.java",
        "package p;\n\
         import java.util.List;\n\
         import org.jspecify.annotations.*;\n\
         @NullMarked public class Members {\n\
             public int primField;\n\
             @Nullable public int annotatedPrimField;\n\
             public List<@Nullable String> genericField;\n\
             public Members(String required, @Nullable String optional, int count) {}\n\
             public void returnsVoid(@Nullable int a, boolean b, double c) {}\n\
             @Nullable public int returnsAnnotatedInt() { return 0; }\n\
         }\n\
         @NullMarked public enum Color { RED, GREEN; public String label() { return null; } }",
        Language::Java,
    );
    let (kt_sf, kt_file) = fixture.add_file_at("src/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();

    let db = fixture.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let kt_fim = file_import_map(db, kt_sf);
    let ctx = NullabilityScope {
        db,
        view,
        file: kt_file,
        fim: &kt_fim,
    };
    let members = source_owner(db, java_file, "p", &["Members"]);

    // 1. Constructor enhances reference params and keeps primitive param non-null.
    let ctor_params = enhance_constructor(db, kt_sf, members);
    assert_eq!(ctor_params.len(), 3);
    assert_eq!(ctor_params[0].nullability(db), Nullability::NotNull);
    assert_eq!(ctor_params[1].nullability(db), Nullability::Nullable);
    assert_eq!(primitive_of(db, ctor_params[2]), Some(PrimitiveType::Int));
    assert_eq!(ctor_params[2].nullability(db), Nullability::NotNull);

    // 2. Primitive params, void return, and `@Nullable int` return/fields stay non-null with no warning.
    let (p_void, r_void) = enhance_method_from(db, kt_sf, members, "returnsVoid");
    assert_eq!(primitive_of(db, p_void[0]), Some(PrimitiveType::Int));
    assert_eq!(p_void[0].nullability(db), Nullability::NotNull);
    assert_eq!(p_void[0].warning_enhancement(db), None);
    assert_eq!(primitive_of(db, p_void[1]), Some(PrimitiveType::Boolean));
    assert_eq!(primitive_of(db, p_void[2]), Some(PrimitiveType::Double));
    assert_eq!(applied_base_fqn(db, r_void.unwrap()), "kotlin.Unit");
    assert_eq!(r_void.unwrap().nullability(db), Nullability::NotNull);

    let int_ty = enhance_method_from(db, kt_sf, members, "returnsAnnotatedInt")
        .1
        .unwrap();
    assert_eq!(primitive_of(db, int_ty), Some(PrimitiveType::Int));
    assert_eq!(int_ty.nullability(db), Nullability::NotNull);
    assert_eq!(int_ty.warning_enhancement(db), None);

    for field_name in ["primField", "annotatedPrimField"] {
        let f = enhance_field_from(db, kt_sf, members, field_name);
        assert_eq!(
            primitive_of(db, f),
            Some(PrimitiveType::Int),
            "{field_name}"
        );
        assert_eq!(f.nullability(db), Nullability::NotNull, "{field_name}");
        assert_eq!(f.warning_enhancement(db), None, "{field_name}");
    }
    let gen_field = enhance_field_from(db, kt_sf, members, "genericField");
    assert_eq!(gen_field.nullability(db), Nullability::NotNull);
    let [TypeArg::Invariant(gf_elem)] = applied_args(db, gen_field) else {
        panic!("List arg");
    };
    assert_eq!(gf_elem.nullability(db), Nullability::Nullable);

    // 3. Raw `Primitive`, `Unit`, `Error`, `Never`, and enum constants short-circuit cleanly.
    let color = source_owner(db, java_file, "p", &["Color"]);
    let color_cls = class_item_for(db, view, color);
    let label_idx = color_cls
        .members
        .iter()
        .position(|m| matches!(m, MemberItem::Method(f) if f.name.as_str() == "label"))
        .expect("label method") as u32;
    let red_idx = color_cls
        .members
        .iter()
        .position(|m| matches!(m, MemberItem::EnumConstant(c) if c.name.as_str() == "RED"))
        .expect("RED enum constant") as u32;

    for special in [
        Type::new_primitive(db, PrimitiveType::Int),
        Type::new_unit(db),
        Type::new_error(db),
        Type::new_never(db, Nullability::Nullable),
    ] {
        let (mut params, mut ret) = ([special], Some(special));
        enhance_java_member_signature(ctx, color, label_idx, &[], None, &mut params, &mut ret);
        assert_eq!(params[0], special);
        assert_eq!(ret, Some(special));
    }

    let color_ty = Type::new(
        db,
        TypeKind::Applied {
            base: color,
            args: Box::default(),
            outer: None,
        },
        Nullability::Unknown,
    );
    let (mut ec_params, mut ec_ret) = ([color_ty], Some(color_ty));
    enhance_java_member_signature(ctx, color, red_idx, &[], None, &mut ec_params, &mut ec_ret);
    assert_eq!(ec_params[0], color_ty);
    assert_eq!(ec_ret, Some(color_ty));
    assert_eq!(
        enhance_java_field_type(ctx, color, red_idx, color_ty),
        color_ty
    );
    assert_eq!(
        enhance_method_from(db, kt_sf, color, "label")
            .1
            .unwrap()
            .nullability(db),
        Nullability::NotNull
    );
}
