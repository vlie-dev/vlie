//! tests: K12013 android-recently-warn
//! tests: K12013 custom-type-qualifier-default-warn
//! tests: K12013 nullability-flag-precedence-warn
//! tests: K12014 android-recently-warn
//! verdict: kotlinc 2.4.20 accept h=ef964b218da9b310 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@174:12 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@179:19 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@181:20 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@182:21
//! options: -Xnullability-annotations=@jakarta.annotation:warn -Xnullability-annotations=@jakarta.annotation.Nullable:ignore -Xjsr305=under-migration:ignore
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: javax/annotation/meta/When.java =====
package javax.annotation.meta;

public enum When { ALWAYS, UNKNOWN, MAYBE, NEVER }

// ===== file: javax/annotation/meta/TypeQualifierDefault.java =====
package javax.annotation.meta;

import java.lang.annotation.*;

@Target(ElementType.ANNOTATION_TYPE)
@Retention(RetentionPolicy.RUNTIME)
public @interface TypeQualifierDefault {
    ElementType[] value() default {};
}

// ===== file: javax/annotation/meta/TypeQualifierNickname.java =====
package javax.annotation.meta;

import java.lang.annotation.*;

@Target(ElementType.ANNOTATION_TYPE)
@Retention(RetentionPolicy.RUNTIME)
public @interface TypeQualifierNickname {}

// ===== file: javax/annotation/Nonnull.java =====
package javax.annotation;

import java.lang.annotation.*;
import javax.annotation.meta.When;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER})
@Retention(RetentionPolicy.RUNTIME)
public @interface Nonnull {
    When when() default When.ALWAYS;
}

// ===== file: kotlin/annotations/jvm/MigrationStatus.java =====
package kotlin.annotations.jvm;

public enum MigrationStatus { IGNORE, WARN, STRICT }

// ===== file: kotlin/annotations/jvm/UnderMigration.java =====
package kotlin.annotations.jvm;

import java.lang.annotation.*;

@Target(ElementType.ANNOTATION_TYPE)
@Retention(RetentionPolicy.RUNTIME)
public @interface UnderMigration {
    MigrationStatus status();
}

// ===== file: jakarta/annotation/Nonnull.java =====
package jakarta.annotation;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER})
@Retention(RetentionPolicy.RUNTIME)
public @interface Nonnull {}

// ===== file: jakarta/annotation/Nullable.java =====
package jakarta.annotation;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER})
@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}

// ===== file: androidx/annotation/RecentlyNullable.java =====
package androidx.annotation;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER})
@Retention(RetentionPolicy.RUNTIME)
public @interface RecentlyNullable {}

// ===== file: androidx/annotation/RecentlyNonNull.java =====
package androidx.annotation;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER})
@Retention(RetentionPolicy.RUNTIME)
public @interface RecentlyNonNull {}

// ===== file: a/CustomDefault.java =====
package a;

import java.lang.annotation.*;
import javax.annotation.Nonnull;
import javax.annotation.meta.TypeQualifierDefault;

@Nonnull
@TypeQualifierDefault({ElementType.METHOD, ElementType.PARAMETER})
@Retention(RetentionPolicy.RUNTIME)
public @interface CustomDefault {}

// ===== file: a/MigratingNonnull.java =====
package a;

import java.lang.annotation.*;
import javax.annotation.Nonnull;
import javax.annotation.meta.TypeQualifierNickname;
import kotlin.annotations.jvm.MigrationStatus;
import kotlin.annotations.jvm.UnderMigration;

@TypeQualifierNickname
@Nonnull
@UnderMigration(status = MigrationStatus.STRICT)
@Retention(RetentionPolicy.RUNTIME)
public @interface MigratingNonnull {}

// ===== file: a/JakartaPrecedence.java =====
package a;

import jakarta.annotation.Nonnull;
import jakarta.annotation.Nullable;

public class JakartaPrecedence {
    public void take(@Nonnull String s) {}
    @Nullable
    public String maybe() { return null; }
}

// ===== file: a/DefaultApi.java =====
package a;

@CustomDefault
public class DefaultApi {
    public void takeDefault(String s) {}
}

// ===== file: a/FamiliesApi.java =====
package a;

import androidx.annotation.RecentlyNonNull;
import androidx.annotation.RecentlyNullable;

public class FamiliesApi {
    public void takeMigrating(@MigratingNonnull String s) {}
    public void takeRecently(@RecentlyNonNull String s) {}
    @RecentlyNullable
    public String maybeRecently() { return null; }
}

// ===== file: usage.kt =====
import a.DefaultApi
import a.FamiliesApi
import a.JakartaPrecedence

@Suppress("K46001")
fun precedenceAndFamilies(
    j: JakartaPrecedence,
    d: DefaultApi,
    f: FamiliesApi,
    s: String?,
): Int {
    // Package override `@jakarta.annotation:warn` lowers the 2.4 default strict
    // mode to warn, while exact `@jakarta.annotation.Nullable:ignore` beats the
    // package override.
    j.take(s) //~ K12013 nullability-flag-precedence-warn
    val ignoredLen = j.maybe().length

    // Custom `@TypeQualifierDefault` defaults to warn; `@UnderMigration` follows
    // `-Xjsr305=under-migration:ignore`; Android `@Recently*` defaults to warn.
    d.takeDefault(s) //~ K12013 custom-type-qualifier-default-warn
    f.takeMigrating(s)
    f.takeRecently(s) //~ K12013 android-recently-warn
    val recentLen = f.maybeRecently().length //~ K12014 android-recently-warn
    return ignoredLen + recentLen
}
