//! verdict: kotlinc 2.4.21 accept h=6cb859fae7857622
//! expect: none
//! language-version: 2.1
//! options: -nowarn -XXLanguage:-DontMakeExplicitNullableJavaTypeArgumentsFlexible -XXLanguage:-ProhibitReturningIncorrectNullabilityValuesFromSamConstructorLambdaOfJdkInterfaces
//! tests: K12013 nowarn-configured-off
//! tests: K12014 nowarn-configured-off
//! tests: K12015 nowarn-configured-off
//! tests: K12016 nowarn-configured-off
//! tests: K12017 nowarn-configured-off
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

// ===== file: javax/annotation/ParametersAreNonnullByDefault.java =====
package javax.annotation;

import java.lang.annotation.*;

@Target(ElementType.TYPE)
@Retention(RetentionPolicy.RUNTIME)
public @interface ParametersAreNonnullByDefault {}

// ===== file: org/jetbrains/annotations/Unmodifiable.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.TYPE_USE})
@Retention(RetentionPolicy.RUNTIME)
public @interface Unmodifiable {}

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

// ===== file: a/AllApi.java =====
package a;

import java.util.Collections;
import java.util.List;
import javax.annotation.ParametersAreNonnullByDefault;
import org.jetbrains.annotations.Unmodifiable;

@ParametersAreNonnullByDefault
public class AllApi {
    public void accept(String s) {}
    @MyNullable
    public String maybe() { return null; }
    public @Unmodifiable List<String> list() { return Collections.emptyList(); }
    public static <T> T id(T value) { return value; }
}

// ===== file: usage.kt =====
import a.AllApi
import java.util.function.Supplier

fun maybe(): String? = null

fun allWarningsSilencedByNowarn(api: AllApi, s: String?) {
    api.accept(s)
    val len = api.maybe().length
    api.list().add("x")
    val x: String = AllApi.id<String?>(null)
    val sup: Supplier<String> = Supplier { maybe() }
    println(len + x.length + sup.get().length)
}
