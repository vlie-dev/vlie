//! language-version: 2.4
//! tests: K12002 java-unspecified-nullness-is-not-inherited
//! verdict: kotlinc 2.5.0 reject h=b7e454cef1f72648 ARGUMENT_TYPE_MISMATCH@92:19 NULL_FOR_NONNULL_TYPE@93:12 ARGUMENT_TYPE_MISMATCH@94:12 NULL_FOR_NONNULL_TYPE@99:28 NULL_FOR_NONNULL_TYPE@100:30
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// A Java override takes the nullability of the declaration it overrides,
// except where it or its scope leaves the type unspecified. A bare variable
// that `@NullMarked` reaches is as null as its bound lets it be.

// ===== file: classpath/lib/org/jspecify/annotations/NullMarked.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
public @interface NullMarked {}

// ===== file: classpath/lib/org/jspecify/annotations/NullUnmarked.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
public @interface NullUnmarked {}

// ===== file: classpath/lib/org/jspecify/annotations/Nullable.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target(ElementType.TYPE_USE)
@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}

// ===== file: classpath/lib/org/jspecify/annotations/NullnessUnspecified.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target(ElementType.TYPE_USE)
@Retention(RetentionPolicy.RUNTIME)
public @interface NullnessUnspecified {}

// ===== file: src/Unmarked.java =====
package src;

@org.jspecify.annotations.NullUnmarked
public class Unmarked implements api.Api {
    public String f(String s) { return s; }
    public void g(java.util.List<String> l) {}
}

// ===== file: src/Unspecified.java =====
package src;

public class Unspecified implements api.Api {
    public @org.jspecify.annotations.NullnessUnspecified String f(@org.jspecify.annotations.NullnessUnspecified String s) { return s; }
    public void g(java.util.List<String> l) {}
}

// ===== file: src/Bare.java =====
package src;

public class Bare implements api.Api {
    public String f(String s) { return s; }
    public void g(java.util.List<String> l) {}
}

// ===== file: src/Variables.java =====
package src;

@org.jspecify.annotations.NullMarked
public interface Variables {
    <T extends @org.jspecify.annotations.Nullable Object> void open(T t);
    <T extends Object> void closed(T t);
}

// ===== file: Api.kt =====
package api

interface Api {
    fun f(s: String): String?
    fun g(l: List<String>)
}

// ===== file: usage.kt =====
fun overrides(unmarked: src.Unmarked, unspecified: src.Unspecified, bare: src.Bare, nulls: List<String?>) {
    unmarked.f(null)
    unmarked.g(nulls)
    unspecified.f(null)
    unspecified.g(nulls) //~ K11003
    bare.f(null) //~ K12002 java-unspecified-nullness-is-not-inherited
    bare.g(nulls) //~ K11003
}

fun variables(variables: src.Variables) {
    variables.open<String?>(null)
    variables.open<String>(null) //~ K12002 java-unspecified-nullness-is-not-inherited
    variables.closed<String>(null) //~ K12002 java-unspecified-nullness-is-not-inherited
}
