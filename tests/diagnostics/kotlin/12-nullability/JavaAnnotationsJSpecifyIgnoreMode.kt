//! verdict: kotlinc 2.4.20 accept h=e246ed71d6b3aae6
//! expect: none
//! options: -Xjspecify-annotations=ignore
//! tests: K12013 jspecify-ignore-gate
//! tests: K12014 jspecify-ignore-gate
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

import java.util.List;
import org.jspecify.annotations.*;

@NullMarked
public class Marked {
    public void take(String s) {}
    public void takeList(List<String> xs) {}
    public void pick(String s) {}
    public void pick(Integer n) {}
    public @Nullable String maybe() { return null; }
}

// ===== file: usage.kt =====
import a.Marked

@Suppress("K46001")
fun jspecifyIgnored(m: Marked, s: String?, xs: List<String?>): Int {
    m.take(s)
    m.takeList(xs)
    m.pick(s)
    val a: String = m.maybe()
    val len = m.maybe().length
    return a.length + len
}
