//! tests: K46001 warning-enhancement
//! verdict: kotlinc 2.4.20 accept h=6dac36a2e967c0df TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@59:21 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@60:16
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: javax/annotation/meta/When.java =====
package javax.annotation.meta;

public enum When { ALWAYS, UNKNOWN, MAYBE, NEVER }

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

// ===== file: a/MyNullable.java =====
package a;

import java.lang.annotation.*;
import javax.annotation.Nonnull;
import javax.annotation.meta.TypeQualifierNickname;
import javax.annotation.meta.When;

@TypeQualifierNickname
@Nonnull(when = When.MAYBE)
@Retention(RetentionPolicy.RUNTIME)
public @interface MyNullable {}

// ===== file: a/JavaApi.java =====
package a;

public class JavaApi {
    @MyNullable
    public String annotatedWarn() { return null; }
    public String unannotatedPlatform() { return ""; }
}

// ===== file: usage.kt =====
import a.JavaApi

fun warningEnhancedDefersToTheme12(api: JavaApi): Int {
    // Warning-enhanced Java return reports K12013/K12014 and defers K46001.
    val a: String = api.annotatedWarn() //~ K12013
    val len1 = api.annotatedWarn().length //~ K12014

    // Ordinary unannotated Java platform return reports K46001 as usual.
    val b: String = api.unannotatedPlatform() //~ K46001
    val len2 = api.unannotatedPlatform().length //~ K46001
    return a.length + b.length + len1 + len2
}
