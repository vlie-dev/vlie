//! tests: K12001 java-annotations-jsr305-strict-mode
//! tests: K12004 java-annotations-jsr305-strict-mode
//! verdict: kotlinc 2.4.20 reject h=f4b548014b9ae63f INITIALIZER_TYPE_MISMATCH@75:19 UNSAFE_CALL@77:24
//! options: -Xjsr305=strict
//! tests: K12013 jsr305-strict-gate
//! tests: K12014 jsr305-strict-gate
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

// ===== file: javax/annotation/ParametersAreNonnullByDefault.java =====
package javax.annotation;

import java.lang.annotation.*;

@Target(ElementType.TYPE)
@Retention(RetentionPolicy.RUNTIME)
public @interface ParametersAreNonnullByDefault {}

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

import javax.annotation.ParametersAreNonnullByDefault;

@ParametersAreNonnullByDefault
public class Api {
    public void accept(String s) {}
    @MyNullable
    public String maybe() { return null; }
}

// ===== file: usage.kt =====
import a.Api

fun strictErrors(api: Api, nn: String): Int {
    api.accept(nn)
    val x: String = api.maybe() //~ K12001
    val m = api.maybe()
    return x.length + m.length //~ K12004
}
