//! verdict: kotlinc 2.4.20 accept h=da6cad655e93a140
//! expect: none
//! options: -Xjsr305=ignore
//! tests: K12013 jsr305-ignore-gate
//! tests: K12014 jsr305-ignore-gate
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
    public void pick(String s) {}
    public void pick(Integer n) {}
    @MyNullable
    public String maybe() { return null; }
    @MyNullable
    public Boolean maybeFlag() { return null; }
}

// ===== file: usage.kt =====
import a.Api

@Suppress("K46001")
fun ignoredClean(api: Api, s: String?): Int {
    api.accept(s)
    api.pick(s)
    val a: String = api.maybe()
    val len = api.maybe().length
    if (api.maybeFlag()) {
        println(a)
    }
    return len
}
