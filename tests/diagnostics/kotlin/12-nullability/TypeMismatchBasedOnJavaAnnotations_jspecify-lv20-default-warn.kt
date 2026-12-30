//! tests: K12013 jspecify-lv20-default-warn
//! tests: K12014 jspecify-lv20-default-warn
//! verdict: kotlinc 2.4.20 accept h=03bd356df80b6496 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@41:12 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@42:12
//! language-version: 2.0
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: org/jspecify/annotations/NullMarked.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target(ElementType.TYPE)
@Retention(RetentionPolicy.RUNTIME)
public @interface NullMarked {}

// ===== file: org/jspecify/annotations/Nullable.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target(ElementType.TYPE_USE)
@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}

// ===== file: a/Marked.java =====
package a;

import org.jspecify.annotations.*;

@NullMarked
public class Marked {
    public void take(String s) {}
    public @Nullable String maybe() { return null; }
}

// ===== file: usage.kt =====
import a.Marked

fun lv20DefaultsToWarn(m: Marked, s: String?): Int {
    m.take(s) //~ K12013 jspecify-lv20-default-warn
    return m.maybe().length //~ K12014 jspecify-lv20-default-warn
}
