// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scope defaults, custom JSR-305 qualifiers, and `is_type_use_annotation` tests.

use super::*;

// ── 4. Scope-level defaults through member/field enhancement ─────────────────

#[test]
fn scope_defaults_cascade_across_module_package_class_method_and_parameter() {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jspecify_stubs(&mut fixture);
    add_jsr305_and_migration_stubs(&mut fixture);

    add_java_files(
        &mut fixture,
        &[
            (
                "modS/module-info.java",
                "@org.jspecify.annotations.NullMarked\nmodule mod.s {}",
            ),
            (
                "modS/p/sub/package-info.java",
                "@org.jspecify.annotations.NullUnmarked\npackage p.sub;",
            ),
        ],
    );
    let (_, direct_mod_file) = fixture.add_file_at(
        "modS/p/direct/DirectMod.java",
        "package p.direct;\n\
         import java.util.List;\n\
         public class DirectMod {\n\
             public String fieldVal;\n\
             public List<String> work(String a) { return null; }\n\
         }",
        Language::Java,
    );
    let (_, java_file) = fixture.add_file_at(
        "modS/p/sub/Cascade.java",
        "package p.sub;\n\
         import java.util.List;\n\
         import org.jspecify.annotations.*;\n\
         import javax.annotation.ParametersAreNonnullByDefault;\n\
         public class Cascade {\n\
             public String pkgUnmarked(String a) { return a; }\n\
             @NullMarked public String methodMarked(String a, @NullUnmarked String b) { return a; }\n\
             @NullMarked public static class MarkedClass {\n\
                 public String fieldVal;\n\
                 @NullUnmarked public String unmarkedField;\n\
                 public List<String> allMarked(String a) { return null; }\n\
                 @NullUnmarked public String methodOptOut(String a, @NullMarked String b) { return a; }\n\
                 @NullUnmarked public String paramJsr305(@ParametersAreNonnullByDefault String a, String b) { return a; }\n\
             }\n\
         }",
        Language::Java,
    );
    let (kt_sf, _) = fixture.add_file_at("app/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();
    attach_kotlinc_options(&mut fixture, &["-Xjsr305=strict"]);

    let db = fixture.db();
    let direct_mod = source_owner(db, direct_mod_file, "p.direct", &["DirectMod"]);
    let cascade = source_owner(db, java_file, "p.sub", &["Cascade"]);
    let marked_cls = source_owner(db, java_file, "p.sub", &["Cascade", "MarkedClass"]);

    // `module-info.java` `@NullMarked` directly marks params, return, nested args, and fields.
    let (pd, rd) = enhance_method(db, kt_sf, direct_mod, "work");
    assert_eq!(pd[0].nullability(db), Nullability::NotNull);
    assert_eq!(rd.unwrap().nullability(db), Nullability::NotNull);
    assert_eq!(
        first_type_arg(db, rd.unwrap()).nullability(db),
        Nullability::NotNull
    );
    assert_eq!(
        enhance_field(db, kt_sf, direct_mod, "fieldVal").nullability(db),
        Nullability::NotNull
    );

    // Package `@NullUnmarked` overrides module `@NullMarked`.
    let (p0, r0) = enhance_method(db, kt_sf, cascade, "pkgUnmarked");
    assert_eq!(p0[0].nullability(db), Nullability::Unknown);
    assert_eq!(r0.unwrap().nullability(db), Nullability::Unknown);

    // Method `@NullMarked` marks its return and first param; `@NullUnmarked` on second param opts out.
    let (p1, r1) = enhance_method(db, kt_sf, cascade, "methodMarked");
    assert_eq!(p1[0].nullability(db), Nullability::NotNull);
    assert_eq!(p1[1].nullability(db), Nullability::Unknown);
    assert_eq!(r1.unwrap().nullability(db), Nullability::NotNull);

    // Class `@NullMarked` marks fields, params, return, and nested args; `@NullUnmarked` field opts out.
    let (p2, r2) = enhance_method(db, kt_sf, marked_cls, "allMarked");
    assert_eq!(p2[0].nullability(db), Nullability::NotNull);
    assert_eq!(r2.unwrap().nullability(db), Nullability::NotNull);
    assert_eq!(
        first_type_arg(db, r2.unwrap()).nullability(db),
        Nullability::NotNull
    );
    assert_eq!(
        enhance_field(db, kt_sf, marked_cls, "fieldVal").nullability(db),
        Nullability::NotNull
    );
    assert_eq!(
        enhance_field(db, kt_sf, marked_cls, "unmarkedField").nullability(db),
        Nullability::Unknown
    );

    // Method `@NullUnmarked` opts out of class `@NullMarked`; parameter defaults override per parameter.
    let (p3, r3) = enhance_method(db, kt_sf, marked_cls, "methodOptOut");
    assert_eq!(p3[0].nullability(db), Nullability::Unknown);
    assert_eq!(p3[1].nullability(db), Nullability::NotNull);
    assert_eq!(r3.unwrap().nullability(db), Nullability::Unknown);

    let (p4, r4) = enhance_method(db, kt_sf, marked_cls, "paramJsr305");
    assert_eq!(p4[0].nullability(db), Nullability::NotNull);
    assert_eq!(p4[1].nullability(db), Nullability::Unknown);
    assert_eq!(r4.unwrap().nullability(db), Nullability::Unknown);
}

#[test]
fn builtin_jsr305_and_spring_scope_defaults_target_only_their_declared_positions() {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jsr305_and_migration_stubs(&mut fixture);
    add_java_files(
        &mut fixture,
        &[
            (
                "stubs/org/springframework/lang/NonNullApi.java",
                "package org.springframework.lang; public @interface NonNullApi {}",
            ),
            (
                "stubs/org/springframework/lang/NonNullFields.java",
                "package org.springframework.lang; public @interface NonNullFields {}",
            ),
        ],
    );

    let (_, java_file) = fixture.add_file_at(
        "src/p/ScopePositions.java",
        "package p;\n\
         import java.util.List;\n\
         import javax.annotation.*;\n\
         import org.springframework.lang.*;\n\
         @ParametersAreNonnullByDefault public class ParamsNonNull { public String f; public String work(List<String> xs) { return null; } }\n\
         @ParametersAreNullableByDefault class ParamsNullable { public String f; public String work(String a) { return a; } }\n\
         @NonNullApi class SpringApi { public String f; public String work(String a) { return a; } }\n\
         @NonNullFields class SpringFields { public String f; public String work(String a) { return a; } }",
        Language::Java,
    );
    let (kt_sf, _) = fixture.add_file_at("src/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();
    attach_kotlinc_options(&mut fixture, &["-Xjsr305=strict"]);

    let db = fixture.db();
    for (cls_name, exp_param, exp_ret, exp_field) in [
        (
            "ParamsNonNull",
            Nullability::NotNull,
            Nullability::Unknown,
            Nullability::Unknown,
        ),
        (
            "ParamsNullable",
            Nullability::Nullable,
            Nullability::Unknown,
            Nullability::Unknown,
        ),
        (
            "SpringApi",
            Nullability::NotNull,
            Nullability::NotNull,
            Nullability::Unknown,
        ),
        (
            "SpringFields",
            Nullability::Unknown,
            Nullability::Unknown,
            Nullability::NotNull,
        ),
    ] {
        let owner = source_owner(db, java_file, "p", &[cls_name]);
        let (p, r) = enhance_method(db, kt_sf, owner, "work");
        assert_eq!(p[0].nullability(db), exp_param, "{cls_name} param");
        assert_eq!(r.unwrap().nullability(db), exp_ret, "{cls_name} return");
        assert_eq!(
            enhance_field(db, kt_sf, owner, "f").nullability(db),
            exp_field,
            "{cls_name} field"
        );
        if cls_name == "ParamsNonNull" {
            assert_eq!(
                first_type_arg(db, p[0]).nullability(db),
                Nullability::Unknown
            );
        }
    }
}

// ── 5. Custom JSR-305 `@TypeQualifierNickname` and `@TypeQualifierDefault` ──

#[test]
fn custom_type_qualifier_nicknames_handle_when_variants_and_under_migration() {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jspecify_stubs(&mut fixture);
    add_jsr305_and_migration_stubs(&mut fixture);

    fixture.add_file_at(
        "src/custom/Nicknames.java",
        "package custom;\n\
         import javax.annotation.*;\n\
         import javax.annotation.meta.*;\n\
         import kotlin.annotations.jvm.*;\n\
         @TypeQualifierNickname @Nonnull public @interface MyNonNull {}\n\
         @TypeQualifierNickname @Nullable public @interface MyNullable {}\n\
         @TypeQualifierNickname @Nonnull(when = When.MAYBE) public @interface MyMaybeNull {}\n\
         @TypeQualifierNickname @Nonnull(when = When.UNKNOWN) public @interface MyUnknownNull {}\n\
         @TypeQualifierNickname @Nonnull(when = When.NEVER) public @interface MyNeverNonNull {}\n\
         @TypeQualifierNickname @Nonnull @UnderMigration(status = MigrationStatus.STRICT) public @interface MigratingStrict {}\n\
         @TypeQualifierNickname @Nonnull @UnderMigration(status = MigrationStatus.WARN) public @interface MigratingWarn {}\n\
         @TypeQualifierNickname @Nonnull @UnderMigration(status = MigrationStatus.IGNORE) public @interface MigratingIgnore {}\n\
         @TypeQualifierNickname @Nonnull @UnderMigration(status = MigrationStatus.BOGUS) public @interface MigratingBogus {}\n\
         @Nonnull public @interface NotANickname {}\n\
         @TypeQualifierNickname public @interface EmptyNickname {}",
        Language::Java,
    );
    let (_, api_file) = fixture.add_file_at(
        "src/api/NicknameApi.java",
        "package api;\n\
         import custom.*;\n\
         import org.jspecify.annotations.NullMarked;\n\
         public class NicknameApi {\n\
             public @MyNonNull String plainNonNull(@MyNullable String p) { return null; }\n\
             public @MyMaybeNull String maybeNull(@MyNeverNonNull String p) { return null; }\n\
             public @MigratingStrict String strictMig(@MigratingWarn String w, @MigratingIgnore String ig) { return null; }\n\
             public @MigratingBogus String bogusMig(@NotANickname String raw, @EmptyNickname String empty) { return null; }\n\
             @MigratingStrict public String strictField;\n\
             @MigratingWarn public String warnField;\n\
             @MigratingIgnore public String ignoreField;\n\
             @NullMarked public static class MarkedHost {\n\
                 public @MyUnknownNull String optOut() { return null; }\n\
                 public @MigratingIgnore String ignoreFallsBackToScope() { return null; }\n\
             }\n\
         }",
        Language::Java,
    );
    let (kt_sf, _) = fixture.add_file_at("src/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();

    // Default JSR-305 mode is Warn (no `-Xjsr305` flag set).
    let db = fixture.db();
    let api = source_owner(db, api_file, "api", &["NicknameApi"]);
    let marked_host = source_owner(db, api_file, "api", &["NicknameApi", "MarkedHost"]);

    let (p, r) = enhance_method(db, kt_sf, api, "plainNonNull");
    let ret = r.unwrap();
    assert_eq!(ret.nullability(db), Nullability::Unknown);
    assert_eq!(
        ret.warning_enhancement(db).unwrap().origin,
        WarningEnhancementOrigin::JavaAnnotation
    );
    assert_eq!(
        ret.enhanced_for_warning(db).nullability(db),
        Nullability::NotNull
    );
    assert_eq!(p[0].nullability(db), Nullability::Unknown);
    assert_eq!(
        p[0].enhanced_for_warning(db).nullability(db),
        Nullability::Nullable
    );

    // `@Nonnull(when = When.MAYBE)` and `When.NEVER` both produce Nullable (warn-level by default).
    let (p, r) = enhance_method(db, kt_sf, api, "maybeNull");
    assert_eq!(r.unwrap().nullability(db), Nullability::Unknown);
    assert_eq!(
        r.unwrap().enhanced_for_warning(db).nullability(db),
        Nullability::Nullable
    );
    assert_eq!(p[0].nullability(db), Nullability::Unknown);
    assert_eq!(
        p[0].enhanced_for_warning(db).nullability(db),
        Nullability::Nullable
    );

    // `@UnderMigration(STRICT)` promotes to strict; `WARN` warns; `IGNORE` drops the qualifier.
    let (p, r) = enhance_method(db, kt_sf, api, "strictMig");
    assert_eq!(r.unwrap().nullability(db), Nullability::NotNull);
    assert_eq!(r.unwrap().warning_enhancement(db), None);
    assert_eq!(p[0].nullability(db), Nullability::Unknown);
    assert_eq!(
        p[0].enhanced_for_warning(db).nullability(db),
        Nullability::NotNull
    );
    assert_eq!(p[1].nullability(db), Nullability::Unknown);
    assert_eq!(p[1].warning_enhancement(db), None);

    assert_eq!(
        enhance_field(db, kt_sf, api, "strictField").nullability(db),
        Nullability::NotNull
    );
    let warn_f = enhance_field(db, kt_sf, api, "warnField");
    assert_eq!(warn_f.nullability(db), Nullability::Unknown);
    assert_eq!(
        warn_f.enhanced_for_warning(db).nullability(db),
        Nullability::NotNull
    );
    let ig_f = enhance_field(db, kt_sf, api, "ignoreField");
    assert_eq!(ig_f.nullability(db), Nullability::Unknown);
    assert_eq!(ig_f.warning_enhancement(db), None);

    // Unknown `@UnderMigration` status falls back to Warn; non-nickname and empty nickname are ignored.
    let (p, r) = enhance_method(db, kt_sf, api, "bogusMig");
    assert_eq!(r.unwrap().nullability(db), Nullability::Unknown);
    assert_eq!(
        r.unwrap().enhanced_for_warning(db).nullability(db),
        Nullability::NotNull
    );
    assert_eq!(p[0].warning_enhancement(db), None);
    assert_eq!(p[1].warning_enhancement(db), None);

    // Inside `@NullMarked`, `@MigratingIgnore` falls back to `@NullMarked`, while `@MyUnknownNull` opts out.
    let (_, r_fb) = enhance_method(db, kt_sf, marked_host, "ignoreFallsBackToScope");
    assert_eq!(r_fb.unwrap().nullability(db), Nullability::NotNull);
    let (_, r_unk) = enhance_method(db, kt_sf, marked_host, "optOut");
    assert_eq!(r_unk.unwrap().nullability(db), Nullability::Unknown);
    assert_eq!(r_unk.unwrap().warning_enhancement(db), None);
}

#[test]
fn custom_type_qualifier_nicknames_honor_strict_and_user_defined_jsr305_cli_overrides() {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jsr305_and_migration_stubs(&mut fixture);

    fixture.add_file_at(
        "src/custom/Nick.java",
        "package custom;\n\
         import javax.annotation.Nonnull;\n\
         import javax.annotation.meta.TypeQualifierNickname;\n\
         import kotlin.annotations.jvm.*;\n\
         @TypeQualifierNickname @Nonnull public @interface PlainNick {}\n\
         @TypeQualifierNickname @Nonnull @UnderMigration(status = MigrationStatus.WARN) public @interface WarnMigNick {}\n\
         @TypeQualifierNickname @Nonnull @UnderMigration(status = MigrationStatus.IGNORE) public @interface IgnoredMigNick {}",
        Language::Java,
    );
    let (_, api_file) = fixture.add_file_at(
        "src/api/UseNick.java",
        "package api; import custom.*;\n\
         public class UseNick {\n\
             public @PlainNick String a(@WarnMigNick String b, @IgnoredMigNick String c) { return b; }\n\
         }",
        Language::Java,
    );
    let (kt_sf, _) = fixture.add_file_at("src/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();
    attach_kotlinc_options(
        &mut fixture,
        &[
            "-Xjsr305=under-migration:strict",
            "-Xjsr305=@custom.PlainNick:strict",
            "-Xjsr305=@custom.IgnoredMigNick:ignore",
        ],
    );

    let db = fixture.db();
    let owner = source_owner(db, api_file, "api", &["UseNick"]);
    let (p, r) = enhance_method(db, kt_sf, owner, "a");
    assert_eq!(r.unwrap().nullability(db), Nullability::NotNull);
    assert_eq!(p[0].nullability(db), Nullability::NotNull);
    assert_eq!(p[1].nullability(db), Nullability::Unknown);
    assert_eq!(p[1].warning_enhancement(db), None);
}

#[test]
fn custom_type_qualifier_defaults_cover_every_element_type_array_nickname_and_migration() {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jsr305_and_migration_stubs(&mut fixture);

    fixture.add_file_at(
        "src/custom/Defaults.java",
        "package custom;\n\
         import java.lang.annotation.ElementType;\n\
         import javax.annotation.*;\n\
         import javax.annotation.meta.*;\n\
         import kotlin.annotations.jvm.*;\n\
         @TypeQualifierNickname @Nonnull public @interface NickNonNull {}\n\
         @TypeQualifierDefault(ElementType.PARAMETER) @Nonnull public @interface ParamDefault {}\n\
         @TypeQualifierDefault(ElementType.METHOD) @Nonnull public @interface MethodDefault {}\n\
         @TypeQualifierDefault(ElementType.FIELD) @Nonnull public @interface FieldDefault {}\n\
         @TypeQualifierDefault(ElementType.TYPE_USE) @Nonnull public @interface TypeUseDefault {}\n\
         @TypeQualifierDefault({ElementType.PARAMETER, ElementType.METHOD}) @Nullable public @interface ParamAndMethodNullable {}\n\
         @TypeQualifierDefault(ElementType.PARAMETER) @NickNonNull public @interface NickBasedDefault {}\n\
         @TypeQualifierDefault(ElementType.METHOD) @Nonnull @UnderMigration(status = MigrationStatus.STRICT) public @interface StrictMigDef {}\n\
         @TypeQualifierDefault(ElementType.METHOD) @Nonnull @UnderMigration(status = MigrationStatus.WARN) public @interface WarnMigDef {}\n\
         @TypeQualifierDefault(ElementType.METHOD) @Nonnull @UnderMigration(status = MigrationStatus.IGNORE) public @interface IgnoreMigDef {}\n\
         @TypeQualifierDefault(ElementType.LOCAL_VARIABLE) @Nonnull public @interface UnmappedTargetDefault {}",
        Language::Java,
    );
    fixture.add_file_at(
        "src/pkgdef/package-info.java",
        "@custom.MethodDefault\npackage pkgdef;",
        Language::Java,
    );
    let (_, pkg_def_file) = fixture.add_file_at(
        "src/pkgdef/FromPkg.java",
        "package pkgdef; public class FromPkg { public String m(String p) { return p; } }",
        Language::Java,
    );
    let (_, api_file) = fixture.add_file_at(
        "src/api/DefaultUsers.java",
        "package api;\n\
         import java.util.List;\n\
         import custom.*;\n\
         @ParamDefault public class OnlyParam { public String f; public String m(List<String> xs) { return null; } }\n\
         @MethodDefault class OnlyMethod { public String f; public String m(String p) { return p; } }\n\
         @FieldDefault class OnlyField { public String f; public String m(String p) { return p; } }\n\
         @TypeUseDefault class AllTypeUse { public List<String> f; public List<String> m(List<String> p) { return p; } }\n\
         @ParamAndMethodNullable class ArrayTargets { public String f; public String m(String p) { return p; } }\n\
         @NickBasedDefault class ViaNickname { public String m(String p) { return p; } }\n\
         @UnmappedTargetDefault class UnmappedTarget { public String m(String p) { return p; } }\n\
         class MigrationHost {\n\
             @StrictMigDef public String strictM() { return null; }\n\
             @WarnMigDef public String warnM() { return null; }\n\
             @IgnoreMigDef public String ignoreM() { return null; }\n\
         }",
        Language::Java,
    );
    let (kt_sf, _) = fixture.add_file_at("src/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();

    // First verify default JSR-305 (no `-Xjsr305` flag): each `@UnderMigration` status governs itself.
    {
        let db = fixture.db();
        let mig_host = source_owner(db, api_file, "api", &["MigrationHost"]);
        let (_, rs) = enhance_method(db, kt_sf, mig_host, "strictM");
        assert_eq!(rs.unwrap().nullability(db), Nullability::NotNull);
        assert_eq!(rs.unwrap().warning_enhancement(db), None);

        let (_, rw) = enhance_method(db, kt_sf, mig_host, "warnM");
        assert_eq!(rw.unwrap().nullability(db), Nullability::Unknown);
        assert_eq!(
            rw.unwrap().enhanced_for_warning(db).nullability(db),
            Nullability::NotNull
        );

        let (_, ri) = enhance_method(db, kt_sf, mig_host, "ignoreM");
        assert_eq!(ri.unwrap().nullability(db), Nullability::Unknown);
        assert_eq!(ri.unwrap().warning_enhancement(db), None);
    }

    // Under `-Xjsr305=strict`, every element type target works strictly and global strict overrides `@UnderMigration`.
    attach_kotlinc_options(&mut fixture, &["-Xjsr305=strict"]);
    let db = fixture.db();

    // `package-info.java` custom `@TypeQualifierDefault(METHOD)`.
    let from_pkg = source_owner(db, pkg_def_file, "pkgdef", &["FromPkg"]);
    let (p, r) = enhance_method(db, kt_sf, from_pkg, "m");
    assert_eq!(p[0].nullability(db), Nullability::Unknown);
    assert_eq!(r.unwrap().nullability(db), Nullability::NotNull);

    for (cls_name, exp_p, exp_r, exp_f) in [
        (
            "OnlyParam",
            Nullability::NotNull,
            Nullability::Unknown,
            Nullability::Unknown,
        ),
        (
            "OnlyMethod",
            Nullability::Unknown,
            Nullability::NotNull,
            Nullability::Unknown,
        ),
        (
            "OnlyField",
            Nullability::Unknown,
            Nullability::Unknown,
            Nullability::NotNull,
        ),
        (
            "AllTypeUse",
            Nullability::NotNull,
            Nullability::NotNull,
            Nullability::NotNull,
        ),
        (
            "ArrayTargets",
            Nullability::Nullable,
            Nullability::Nullable,
            Nullability::Unknown,
        ),
    ] {
        let owner = source_owner(db, api_file, "api", &[cls_name]);
        let (p, r) = enhance_method(db, kt_sf, owner, "m");
        assert_eq!(p[0].nullability(db), exp_p, "{cls_name} param");
        assert_eq!(r.unwrap().nullability(db), exp_r, "{cls_name} return");
        let f = enhance_field(db, kt_sf, owner, "f");
        assert_eq!(f.nullability(db), exp_f, "{cls_name} field");
        if cls_name == "OnlyParam" {
            assert_eq!(
                first_type_arg(db, p[0]).nullability(db),
                Nullability::Unknown
            );
        }
        if cls_name == "AllTypeUse" {
            assert_eq!(
                first_type_arg(db, p[0]).nullability(db),
                Nullability::NotNull
            );
            assert_eq!(
                first_type_arg(db, r.unwrap()).nullability(db),
                Nullability::NotNull
            );
            assert_eq!(first_type_arg(db, f).nullability(db), Nullability::NotNull);
        }
    }

    // Indirect nickname nullness and unmapped target (`LOCAL_VARIABLE`).
    let via_nick = source_owner(db, api_file, "api", &["ViaNickname"]);
    let (p, r) = enhance_method(db, kt_sf, via_nick, "m");
    assert_eq!(p[0].nullability(db), Nullability::NotNull);
    assert_eq!(r.unwrap().nullability(db), Nullability::Unknown);

    let unmapped = source_owner(db, api_file, "api", &["UnmappedTarget"]);
    let (p, r) = enhance_method(db, kt_sf, unmapped, "m");
    assert_eq!(p[0].nullability(db), Nullability::Unknown);
    assert_eq!(r.unwrap().nullability(db), Nullability::Unknown);

    // Global `-Xjsr305=strict` overrides `WARN` and `IGNORE` migration statuses.
    let mig_host = source_owner(db, api_file, "api", &["MigrationHost"]);
    for m in ["strictM", "warnM", "ignoreM"] {
        let (_, r) = enhance_method(db, kt_sf, mig_host, m);
        assert_eq!(r.unwrap().nullability(db), Nullability::NotNull, "{m}");
    }
}

// ── 6. `is_type_use_annotation`: source & bytecode on arrays and records ────

#[test]
fn is_type_use_annotation_distinguishes_type_use_declaration_only_and_untargeted_on_arrays_and_records()
 {
    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    add_jsr305_and_migration_stubs(&mut fixture);

    add_java_files(
        &mut fixture,
        &[
            (
                "stubs/org/jspecify/annotations/Nullable.java",
                "package org.jspecify.annotations; import java.lang.annotation.*;\n\
                 @Target(ElementType.TYPE_USE) public @interface Nullable {}",
            ),
            (
                "stubs/org/eclipse/jdt/annotation/Nullable.java",
                "package org.eclipse.jdt.annotation; import java.lang.annotation.*;\n\
                 @Target({ElementType.METHOD, ElementType.TYPE_USE}) public @interface Nullable {}",
            ),
            (
                "stubs/javax/annotation/CheckForNull.java",
                "package javax.annotation; import java.lang.annotation.*;\n\
                 @Target(ElementType.METHOD) public @interface CheckForNull {}",
            ),
            (
                "stubs/org/jetbrains/annotations/Nullable.java",
                "package org.jetbrains.annotations; public @interface Nullable {}",
            ),
        ],
    );

    let (_, arrays_file) = fixture.add_file_at(
        "src/p/ArrayTargets.java",
        "package p;\n\
         public class ArrayTargets {\n\
             @org.jspecify.annotations.Nullable public String[] singleTypeUse() { return null; }\n\
             @org.eclipse.jdt.annotation.Nullable public String[] arrayTypeUse() { return null; }\n\
             @javax.annotation.CheckForNull public String[] declOnly() { return null; }\n\
             @org.jetbrains.annotations.Nullable public String[] untargeted() { return null; }\n\
         }",
        Language::Java,
    );
    let (_, records_file) = fixture.add_file_at(
        "src/p/RecordTargets.java",
        "package p;\n\
         public record RecordTargets(\n\
             @org.jspecify.annotations.Nullable String typeUseSingle,\n\
             @org.eclipse.jdt.annotation.Nullable String typeUseArray,\n\
             @javax.annotation.CheckForNull String declOnly,\n\
             @org.jetbrains.annotations.Nullable String untargeted\n\
         ) {}",
        Language::Java,
    );
    let (kt_sf, kt_file) = fixture.add_file_at("src/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();

    let db = fixture.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let arrays_owner = source_owner(db, arrays_file, "p", &["ArrayTargets"]);

    // Type-use annotations (single and array `@Target`) forward from declaration to array element.
    for method in ["singleTypeUse", "arrayTypeUse"] {
        let (_, ret) = enhance_method(db, kt_sf, arrays_owner, method);
        let arr = ret.unwrap();
        assert_eq!(arr.nullability(db), Nullability::Unknown, "{method} outer");
        assert_eq!(
            array_element(db, view, arr).unwrap().nullability(db),
            Nullability::Nullable,
            "{method} elem"
        );
    }
    // Declaration-only (`@Target(METHOD)`) and untargeted annotations apply to the array itself.
    for method in ["declOnly", "untargeted"] {
        let (_, ret) = enhance_method(db, kt_sf, arrays_owner, method);
        let arr = ret.unwrap();
        assert_eq!(arr.nullability(db), Nullability::Nullable, "{method} outer");
        assert_eq!(
            array_element(db, view, arr).unwrap().nullability(db),
            Nullability::Unknown,
            "{method} elem"
        );
    }

    // Record implicit accessors receive ONLY `TYPE_USE` component annotations; fields read all of them.
    let rec_owner = source_owner(db, records_file, "p", &["RecordTargets"]);
    for accessor in ["typeUseSingle", "typeUseArray"] {
        let (_, ret) = enhance_method(db, kt_sf, rec_owner, accessor);
        assert_eq!(
            ret.unwrap().nullability(db),
            Nullability::Nullable,
            "{accessor}"
        );
    }
    for accessor in ["declOnly", "untargeted"] {
        let (_, ret) = enhance_method(db, kt_sf, rec_owner, accessor);
        assert_eq!(
            ret.unwrap().nullability(db),
            Nullability::Unknown,
            "{accessor} accessor"
        );
        assert_eq!(
            enhance_field(db, kt_sf, rec_owner, accessor).nullability(db),
            Nullability::Nullable,
            "{accessor} field"
        );
    }
}

#[test]
fn is_type_use_annotation_reads_bytecode_target_attribute_for_classpath_annotations() {
    let ann_flags = ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT | ACC_ANNOTATION;
    let type_use_target = [(
        "value",
        AnnValue::Enum("Ljava/lang/annotation/ElementType;", "TYPE_USE"),
    )];
    let method_target = [(
        "value",
        AnnValue::Enum("Ljava/lang/annotation/ElementType;", "METHOD"),
    )];

    let classes = vec![
        (
            "org/jspecify/annotations/Nullable",
            ClassFileBuilder::build(
                &ClassSpec::new("org/jspecify/annotations/Nullable")
                    .access(ann_flags)
                    .anns(&[AnnSpec::vis_values(
                        "Ljava/lang/annotation/Target;",
                        &type_use_target,
                    )]),
            ),
        ),
        (
            "javax/annotation/Nullable",
            ClassFileBuilder::build(
                &ClassSpec::new("javax/annotation/Nullable")
                    .access(ann_flags)
                    .anns(&[AnnSpec::vis_values(
                        "Ljava/lang/annotation/Target;",
                        &method_target,
                    )]),
            ),
        ),
        (
            "org/jetbrains/annotations/Nullable",
            ClassFileBuilder::build(
                &ClassSpec::new("org/jetbrains/annotations/Nullable").access(ann_flags),
            ),
        ),
    ];

    let mut fixture = TestDb::new();
    add_core_java_stubs(&mut fixture);
    let (_, java_file) = fixture.add_file_at(
        "src/p/BytecodeTargets.java",
        "package p;\n\
         public class BytecodeTargets {\n\
             @org.jspecify.annotations.Nullable public String[] fromTypeUseBytecode() { return null; }\n\
             @javax.annotation.Nullable public String[] fromDeclOnlyBytecode() { return null; }\n\
             @org.jetbrains.annotations.Nullable public String[] fromUntargetedBytecode() { return null; }\n\
         }",
        Language::Java,
    );
    let (kt_sf, kt_file) = fixture.add_file_at("src/Use.kt", "fun use() {}", Language::Kotlin);
    fixture.seal_workspace();
    install_bytecode(&mut fixture, &classes);

    let db = fixture.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let owner = source_owner(db, java_file, "p", &["BytecodeTargets"]);

    for (method, exp_arr, exp_elem) in [
        (
            "fromTypeUseBytecode",
            Nullability::Unknown,
            Nullability::Nullable,
        ),
        (
            "fromDeclOnlyBytecode",
            Nullability::Nullable,
            Nullability::Unknown,
        ),
        (
            "fromUntargetedBytecode",
            Nullability::Nullable,
            Nullability::Unknown,
        ),
    ] {
        let (_, ret) = enhance_method(db, kt_sf, owner, method);
        let arr = ret.unwrap();
        assert_eq!(arr.nullability(db), exp_arr, "{method} outer");
        assert_eq!(
            array_element(db, view, arr).unwrap().nullability(db),
            exp_elem,
            "{method} elem"
        );
    }
}
