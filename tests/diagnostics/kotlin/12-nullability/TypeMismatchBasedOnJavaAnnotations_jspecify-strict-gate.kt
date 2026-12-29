//! tests: K12001 java-annotations-j-specify-strict-mode
//! tests: K12004 java-annotations-j-specify-strict-mode
//! tests: K12001 binary-annotation-strict
//! verdict: kotlinc 2.4.20 reject h=ad1e6d4bde0dc4d4 INITIALIZER_TYPE_MISMATCH@45:19 UNSAFE_CALL@47:24
//! options: -Xjspecify-annotations=strict
//! tests: K12013 jspecify-strict-gate
//! tests: K12014 jspecify-strict-gate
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

fun jspecifyStrict(m: Marked, nn: String): Int {
    m.take(nn)
    val x: String = m.maybe() //~ K12001
    val y = m.maybe()
    return x.length + y.length //~ K12004
}
