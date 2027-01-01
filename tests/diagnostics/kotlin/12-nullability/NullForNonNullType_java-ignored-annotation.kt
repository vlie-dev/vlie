//! language-version: 2.4
//! options: -Xnullability-annotations=@org.jetbrains.annotations:ignore
//! tests: K12002 java-ignored-annotation
//! verdict: kotlinc 2.5.0 reject h=95baae8776414af3 NULL_FOR_NONNULL_TYPE@88:20 NULL_FOR_NONNULL_TYPE@95:20
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// An annotation that the compilation ignores hides neither the default of
// `@NullMarked` nor another annotation of the type.

// ===== file: classpath/lib/org/jetbrains/annotations/Nullable.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}

// ===== file: classpath/lib/org/jetbrains/annotations/NotNull.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
public @interface NotNull {}

// ===== file: classpath/lib/io/vertx/codegen/annotations/Nullable.java =====
package io.vertx.codegen.annotations;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}

// ===== file: classpath/lib/org/jspecify/annotations/NullMarked.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
public @interface NullMarked {}

// ===== file: classpath/lib/org/jspecify/annotations/Nullable.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target(ElementType.TYPE_USE)
@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}

// ===== file: classpath/lib/lib/Marked.java =====
package lib;

@org.jspecify.annotations.NullMarked
public interface Marked {
    void ignored(@org.jetbrains.annotations.Nullable String s);
    void read(@org.jspecify.annotations.Nullable String s);
}

// ===== file: classpath/lib/lib/Plain.java =====
package lib;

public interface Plain {
    void ignored(@org.jetbrains.annotations.NotNull String s);
    void both(@org.jetbrains.annotations.NotNull @io.vertx.codegen.annotations.Nullable String s);
}

// ===== file: src/Marked.java =====
package src;

@org.jspecify.annotations.NullMarked
public interface Marked {
    void ignored(@org.jetbrains.annotations.Nullable String s);
    void read(@org.jspecify.annotations.Nullable String s);
}

// ===== file: src/Plain.java =====
package src;

public interface Plain {
    void ignored(@org.jetbrains.annotations.NotNull String s);
    void both(@org.jetbrains.annotations.NotNull @io.vertx.codegen.annotations.Nullable String s);
}

// ===== file: usage.kt =====
fun ignoredLib(marked: lib.Marked, plain: lib.Plain) {
    marked.ignored(null) //~ K12002 java-ignored-annotation
    marked.read(null)
    plain.ignored(null)
    plain.both(null)
}

fun ignoredSrc(marked: src.Marked, plain: src.Plain) {
    marked.ignored(null) //~ K12002 java-ignored-annotation
    marked.read(null)
    plain.ignored(null)
    plain.both(null)
}
