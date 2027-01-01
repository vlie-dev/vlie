//! language-version: 2.4
//! tests: K12002 java-unspecified-nested-nullness
//! verdict: kotlinc 2.5.0 reject h=7150872da318bc5d NULL_FOR_NONNULL_TYPE@92:14 NULL_FOR_NONNULL_TYPE@94:15 ARGUMENT_TYPE_MISMATCH@96:13 NULL_FOR_NONNULL_TYPE@109:14 NULL_FOR_NONNULL_TYPE@111:15 ARGUMENT_TYPE_MISMATCH@114:13
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Each position of a Java type takes the nullability of the declaration it
// overrides by itself. One that an annotation or its scope leaves unspecified
// takes none, whatever the type around it states.

// ===== file: classpath/lib/org/jetbrains/annotations/NotNull.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
public @interface NotNull {}

// ===== file: classpath/lib/org/jspecify/annotations/NullUnmarked.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
public @interface NullUnmarked {}

// ===== file: classpath/lib/org/jspecify/annotations/NonNull.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target(ElementType.TYPE_USE)
@Retention(RetentionPolicy.RUNTIME)
public @interface NonNull {}

// ===== file: classpath/lib/org/jspecify/annotations/NullnessUnspecified.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target(ElementType.TYPE_USE)
@Retention(RetentionPolicy.RUNTIME)
public @interface NullnessUnspecified {}

// ===== file: src/Unmarked.java =====
package src;

import java.util.List;
import java.util.Map;
import org.jspecify.annotations.*;

@NullUnmarked
public class Unmarked implements api.Api {
    public void list(@org.jetbrains.annotations.NotNull List<String> l) {}
    public void array(String @NonNull [] a) {}
    public void map(Map<@NonNull String, @NonNull List<String>> m) {}
    public @NonNull List<String> returned() { return null; }
}

// ===== file: src/Partly.java =====
package src;

import java.util.List;
import java.util.Map;
import org.jspecify.annotations.*;

public class Partly implements api.Api {
    public void list(List<@NullnessUnspecified String> l) {}
    public void array(@NullnessUnspecified String[] a) {}
    public void map(Map<@NullnessUnspecified String, List<String>> m) {}
    public List<@NullnessUnspecified String> returned() { return null; }
}

// ===== file: Api.kt =====
package api

interface Api {
    fun list(l: List<String>)
    fun array(a: Array<String>)
    fun map(m: Map<String, List<String>>)
    fun returned(): List<String?>
}

// ===== file: usage.kt =====
fun unmarked(
    api: src.Unmarked,
    list: List<String?>,
    array: Array<String?>,
    keys: Map<String?, List<String>>,
    values: Map<String, List<String?>>,
) {
    api.list(null) //~ K12002 java-unspecified-nested-nullness
    api.list(list)
    api.array(null) //~ K12002 java-unspecified-nested-nullness
    api.array(array)
    api.map(keys) //~ K11003
    api.map(values)
    val first: String = api.returned()[0] //~ K46001
    println(first)
}

fun partly(
    api: src.Partly,
    list: List<String?>,
    array: Array<String?>,
    keys: Map<String?, List<String>>,
    values: Map<String, List<String?>>,
) {
    api.list(null) //~ K12002 java-unspecified-nested-nullness
    api.list(list)
    api.array(null) //~ K12002 java-unspecified-nested-nullness
    api.array(array)
    api.map(keys)
    api.map(values) //~ K11003
    val first: String = api.returned()[0] //~ K46001
    println(first)
}
