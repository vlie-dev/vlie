//! language-version: 2.3
//! kotlin-compiler: 2.3.0
//! tests: K12002 java-unread-annotation
//! verdict: kotlinc 2.3.0 reject h=7a0fac84db246139 NULL_FOR_NONNULL_TYPE@71:18 NULL_FOR_NONNULL_TYPE@72:17 NULL_FOR_NONNULL_TYPE@74:19 NULL_FOR_NONNULL_TYPE@78:18 NULL_FOR_NONNULL_TYPE@79:17 NULL_FOR_NONNULL_TYPE@81:19
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// A compiler before 2.3.20 doesn't read the annotation of Vert.x, so it
// hides neither the default of `@NullMarked` nor another annotation.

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

// ===== file: classpath/lib/lib/Marked.java =====
package lib;

@org.jspecify.annotations.NullMarked
public interface Marked {
    void vertx(@io.vertx.codegen.annotations.Nullable String s);
    void bare(String s);
}

// ===== file: classpath/lib/lib/Plain.java =====
package lib;

public interface Plain {
    void vertx(@io.vertx.codegen.annotations.Nullable String s);
    void notNull(@io.vertx.codegen.annotations.Nullable @org.jetbrains.annotations.NotNull String s);
}

// ===== file: src/Marked.java =====
package src;

@org.jspecify.annotations.NullMarked
public interface Marked {
    void vertx(@io.vertx.codegen.annotations.Nullable String s);
    void bare(String s);
}

// ===== file: src/Plain.java =====
package src;

public interface Plain {
    void vertx(@io.vertx.codegen.annotations.Nullable String s);
    void notNull(@io.vertx.codegen.annotations.Nullable @org.jetbrains.annotations.NotNull String s);
}

// ===== file: usage.kt =====
fun unreadLib(marked: lib.Marked, plain: lib.Plain) {
    marked.vertx(null) //~ K12002 java-unread-annotation
    marked.bare(null) //~ K12002 java-unread-annotation
    plain.vertx(null)
    plain.notNull(null) //~ K12002 java-unread-annotation
}

fun unreadSrc(marked: src.Marked, plain: src.Plain) {
    marked.vertx(null) //~ K12002 java-unread-annotation
    marked.bare(null) //~ K12002 java-unread-annotation
    plain.vertx(null)
    plain.notNull(null) //~ K12002 java-unread-annotation
}
