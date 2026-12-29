//! tests: K12013 mixed-origin-attribution-warn
//! tests: K12014 mixed-origin-receiver-warn
//! tests: K12016 explicit-nullable-type-arg-receiver-warn
//! tests: K12016 explicit-nullable-type-arg-return-warn
//! verdict: kotlinc 2.4.20 accept h=c443538a2f709a6b NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA@67:21 NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA@68:15 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@76:36 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@77:21 NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA@85:45
//! options: -XXLanguage:-DontMakeExplicitNullableJavaTypeArgumentsFlexible
//! tests: K12016 explicit-nonnull-type-arg-near-miss
//! tests: K12016 suppressed-by-kotlinc-name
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

@Target({ElementType.METHOD, ElementType.PARAMETER})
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

// ===== file: a/Box.java =====
package a;

import java.util.Collections;
import java.util.List;

public class Box {
    public static <T> T id(T value) { return value; }
    @MyNullable
    public static <T> List<T> maybeList(T value) { return Collections.singletonList(value); }
}

// ===== file: usage.kt =====
import a.Box

fun explicitNullableTypeArgWarn(): Int {
    val s: String = Box.id<String?>(null) //~ K12016 explicit-nullable-type-arg-return-warn
    val len = Box.id<String?>(null).length //~ K12016 explicit-nullable-type-arg-receiver-warn
    val ok: String = Box.id<String>("ok") //~ K46001
    val nullable: String? = Box.id<String?>(null)

    // Mixed-origin: top-level @MyNullable is a Java annotation, while the
    // nested `<String?>` is an explicit nullable type argument. The top-level
    // mismatch is caused by the Java annotation and must report K12013/K12014,
    // not be mislabeled as K12016.
    val mixedList: List<String?> = Box.maybeList<String?>(null) //~ K12013 mixed-origin-attribution-warn
    val mixedSize = Box.maybeList<String?>(null).size //~ K12014 mixed-origin-receiver-warn

    return s.length + len + ok.length + (nullable?.length ?: 0) + mixedList.size + mixedSize
}

@Suppress("NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA")
fun suppressedExplicit(): String = Box.id<String?>(null)

fun unsuppressedExplicitSibling(): String = Box.id<String?>(null) //~ K12016
