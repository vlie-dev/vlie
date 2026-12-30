//! tests: K12013 jsr305-argument-warn
//! tests: K12013 jsr305-boolean-operand-warn
//! tests: K12013 jsr305-initializer-assign-return-warn
//! tests: K12013 jsr305-lambda-return-warn
//! tests: K12013 jsr305-throw-warn
//! tests: K12014 jsr305-boolean-not-receiver-warn
//! tests: K12014 jsr305-member-tostring-warn
//! tests: K12014 jsr305-receiver-warn
//! tests: K12014 jsr305-unrelated-extension-warn
//! verdict: kotlinc 2.4.20 accept h=2904fe4b9f233581 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@122:16 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@123:20 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@124:14 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@128:21 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@130:9 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@131:9 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@134:16 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@135:24 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@136:17 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@137:31 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@142:12 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@146:11 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@150:16 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@151:16 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@152:15 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@155:15 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@170:16 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@176:50
//! tests: K12013 jsr305-near-miss
//! tests: K12013 suppressed-by-kotlinc-name
//! tests: K12014 jsr305-receiver-near-miss
//! tests: K12014 suppressed-by-kotlinc-name
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: javax/annotation/meta/When.java =====
package javax.annotation.meta;

public enum When { ALWAYS, UNKNOWN, MAYBE, NEVER }

// ===== file: javax/annotation/meta/TypeQualifierNickname.java =====
package javax.annotation.meta;

import java.lang.annotation.*;

@Documented
@Target(ElementType.ANNOTATION_TYPE)
@Retention(RetentionPolicy.RUNTIME)
public @interface TypeQualifierNickname {}

// ===== file: javax/annotation/meta/TypeQualifierDefault.java =====
package javax.annotation.meta;

import java.lang.annotation.*;

@Documented
@Target(ElementType.ANNOTATION_TYPE)
@Retention(RetentionPolicy.RUNTIME)
public @interface TypeQualifierDefault {
    ElementType[] value() default {};
}

// ===== file: javax/annotation/Nonnull.java =====
package javax.annotation;

import java.lang.annotation.*;
import javax.annotation.meta.When;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER, ElementType.TYPE_USE})
@Retention(RetentionPolicy.RUNTIME)
public @interface Nonnull {
    When when() default When.ALWAYS;
}

// ===== file: javax/annotation/ParametersAreNonnullByDefault.java =====
package javax.annotation;

import java.lang.annotation.*;

@Target({ElementType.PACKAGE, ElementType.TYPE})
@Retention(RetentionPolicy.RUNTIME)
public @interface ParametersAreNonnullByDefault {}

// ===== file: a/MyNonnull.java =====
package a;

import java.lang.annotation.*;
import javax.annotation.Nonnull;
import javax.annotation.meta.TypeQualifierNickname;

@TypeQualifierNickname
@Nonnull
@Retention(RetentionPolicy.RUNTIME)
public @interface MyNonnull {}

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
    public void acceptNick(@MyNonnull String s) {}
    public void pick(String s) {}
    public void pick(Integer n) {}
    @MyNullable
    public String maybe() { return null; }
    @MyNullable
    public Boolean maybeFlag() { return null; }
    @MyNullable
    public RuntimeException maybeError() { return null; }
    @MyNullable
    public String nullableField = null;
    public int primitiveInt() { return 1; }
}

// ===== file: usage.kt =====
import a.Api

fun takeFn(f: () -> String): String = f()

fun String?.substring(): String = ""
fun String?.nullableExt(): Int = 0

fun warnCalls(api: Api, s: String?, nn: String): String {
    api.accept(s) //~ K12013 jsr305-argument-warn
    api.acceptNick(s) //~ K12013 jsr305-argument-warn
    api.pick(s) //~ K12013 jsr305-argument-warn
    api.accept(nn)
    api.acceptNick(nn)

    val a: String = api.maybe() //~ K12013 jsr305-initializer-assign-return-warn
    var b: String = "ok"
    b = api.maybe() //~ K12013 jsr305-initializer-assign-return-warn
    if (api.maybeFlag()) { //~ K12013 jsr305-initializer-assign-return-warn
        b = a
    }
    val andL = api.maybeFlag() && true //~ K12013 jsr305-boolean-operand-warn
    val orR = false || api.maybeFlag() //~ K12013 jsr305-boolean-operand-warn
    val notF = !api.maybeFlag() //~ K12014 jsr305-boolean-not-receiver-warn
    val fromLambda = takeFn { api.maybe() } //~ K12013 jsr305-lambda-return-warn
    val prim: Int = api.primitiveInt()
    if (andL && orR && notF && prim > 0) {
        println(fromLambda)
    }
    return api.maybe() //~ K12013 jsr305-initializer-assign-return-warn
}

fun warnThrow(api: Api) {
    throw api.maybeError() //~ K12013 jsr305-throw-warn
}

fun warnReceiver(api: Api): Int {
    val len1 = api.maybe().length //~ K12014 jsr305-receiver-warn
    val len2 = api.nullableField.length //~ K12014 jsr305-receiver-warn
    val sub = api.maybe().substring(1) //~ K12014 jsr305-unrelated-extension-warn
    val safe = api.maybe()?.length ?: 0
    val asserted = api.maybe()!!.length
    val str = api.maybe().toString() //~ K12014 jsr305-member-tostring-warn
    val extOk = api.maybe().nullableExt()
    val v = api.maybe()
    val narrowed = if (v != null) v.length else 0
    return len1 + len2 + sub.length + safe + asserted + str.length + extOk + narrowed
}

@Suppress("TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS")
fun suppressedMismatch(api: Api, s: String?) {
    api.accept(s)
    val a: String = api.maybe()
    println(a)
}

fun unsuppressedMismatchSibling(api: Api, s: String?) {
    api.accept(s) //~ K12013
}

@Suppress("RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS")
fun suppressedReceiver(api: Api): Int = api.maybe().length

fun unsuppressedReceiverSibling(api: Api): Int = api.maybe().length //~ K12014
