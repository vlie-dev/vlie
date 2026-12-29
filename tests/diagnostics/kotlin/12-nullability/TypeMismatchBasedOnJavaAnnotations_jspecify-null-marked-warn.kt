//! tests: K12013 jspecify-null-marked-warn
//! tests: K12014 jspecify-nullable-receiver-warn
//! verdict: kotlinc 2.4.20 accept h=a4ae10b113f36816 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@64:12 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@65:16 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@68:21 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@70:15
//! options: -Xjspecify-annotations=warn
//! tests: K12013 jspecify-nullness-unspecified-near-miss
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: org/jspecify/annotations/NullMarked.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target({ElementType.TYPE, ElementType.METHOD})
@Retention(RetentionPolicy.RUNTIME)
public @interface NullMarked {}

// ===== file: org/jspecify/annotations/NullUnmarked.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target({ElementType.TYPE, ElementType.METHOD})
@Retention(RetentionPolicy.RUNTIME)
public @interface NullUnmarked {}

// ===== file: org/jspecify/annotations/Nullable.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target(ElementType.TYPE_USE)
@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}

// ===== file: org/jspecify/annotations/NullnessUnspecified.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target(ElementType.TYPE_USE)
@Retention(RetentionPolicy.RUNTIME)
public @interface NullnessUnspecified {}

// ===== file: a/Marked.java =====
package a;

import java.util.List;
import org.jspecify.annotations.*;

@NullMarked
public class Marked {
    public void take(String s) {}
    public void takeList(List<String> xs) {}
    public void takeUnspecified(@NullnessUnspecified String s) {}
    public @Nullable String maybe() { return null; }
    public @NullnessUnspecified String unspec() { return null; }
}

// ===== file: usage.kt =====
import a.Marked

fun jspecifyWarn(m: Marked, s: String?, xs: List<String?>, ok: String): Int {
    m.take(s) //~ K12013 jspecify-null-marked-warn
    m.takeList(xs) //~ K12013 jspecify-null-marked-warn
    m.take(ok)
    m.takeUnspecified(s)
    val a: String = m.maybe() //~ K12013 jspecify-null-marked-warn
    val u: String? = m.unspec()
    val len = m.maybe().length //~ K12014 jspecify-nullable-receiver-warn
    return a.length + (u?.length ?: 0) + len
}
