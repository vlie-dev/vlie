//! verdict: kotlinc 2.4.21 reject h=52415feb1fe5550f UNRESOLVED_REFERENCE@92:39 UNRESOLVED_REFERENCE@94:7 UNRESOLVED_REFERENCE@95:7 UNRESOLVED_REFERENCE@96:28 UNRESOLVED_REFERENCE@97:23 CANNOT_INFER_PARAMETER_TYPE@97:38 UNRESOLVED_REFERENCE@98:17 UNRESOLVED_REFERENCE@99:16
//! language-version: 2.1
//! options: -XXLanguage:-DontMakeExplicitNullableJavaTypeArgumentsFlexible -XXLanguage:-ProhibitReturningIncorrectNullabilityValuesFromSamConstructorLambdaOfJdkInterfaces
//! tests: K12013 unknown-type-silent
//! tests: K12014 unknown-receiver-silent
//! tests: K12014 unresolved-member-silent
//! tests: K12015 unknown-receiver-silent
//! tests: K12015 unresolved-member-silent
//! tests: K12016 unknown-type-silent
//! tests: K12017 unknown-type-silent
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

// ===== file: a/Api.java =====
package a;

import java.util.Collections;
import java.util.List;
import javax.annotation.ParametersAreNonnullByDefault;
import org.jetbrains.annotations.Unmodifiable;

@ParametersAreNonnullByDefault
public class Api {
    public void accept(String s) {}
    @MyNullable
    public String maybe() { return null; }
    public @Unmodifiable List<String> list() { return Collections.emptyList(); }
    public static <T> T id(T value) { return value; }
}

// ===== file: usage.kt =====
import a.Api
import java.util.function.Supplier

fun unknownAndUnresolved(api: Api, u: MissingType) { //~ K06001
    api.accept(u)
    u.length
    u.add("x")
    val s: String = Api.id<MissingType?>(u)
    val sup: Supplier<MissingType> = Supplier { u } //~ K06001
    api.maybe().doesNotExist() //~ K06004
    api.list().doesNotExist() //~ K06004
    println(s + sup.toString())
}
