//! language-version: 2.4
//! tests: K12002 java-annotations-of-one-type
//! verdict: kotlinc 2.5.0 reject h=9f9193fa479483e1 NULL_FOR_NONNULL_TYPE@117:22 UNSAFE_CALL@120:10 NULL_FOR_NONNULL_TYPE@125:20 NULL_FOR_NONNULL_TYPE@131:22 UNSAFE_CALL@134:10 NULL_FOR_NONNULL_TYPE@139:20
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// The annotations of one Java type have to agree. One read strictly prevails
// over one read as a warning, and two of one strength that contradict each
// other leave the type to the default of its scope.

// ===== file: classpath/lib/javax/annotation/meta/When.java =====
package javax.annotation.meta;

public enum When { ALWAYS, UNKNOWN, MAYBE, NEVER }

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

// ===== file: classpath/lib/org/jspecify/annotations/NullnessUnspecified.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target(ElementType.TYPE_USE)
@Retention(RetentionPolicy.RUNTIME)
public @interface NullnessUnspecified {}

// ===== file: classpath/lib/javax/annotation/Nonnull.java =====
package javax.annotation;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
public @interface Nonnull {
    javax.annotation.meta.When when() default javax.annotation.meta.When.ALWAYS;
}

// ===== file: classpath/lib/androidx/annotation/RecentlyNonNull.java =====
package androidx.annotation;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
public @interface RecentlyNonNull {}

// ===== file: classpath/lib/lib/Mixed.java =====
package lib;

public interface Mixed {
    void strictWins(@io.vertx.codegen.annotations.Nullable @org.jetbrains.annotations.NotNull String s);
    void cancels(@org.jetbrains.annotations.Nullable @org.jetbrains.annotations.NotNull String s);
    @org.jetbrains.annotations.Nullable @androidx.annotation.RecentlyNonNull String maybe();
}

// ===== file: classpath/lib/lib/Marked.java =====
package lib;

@org.jspecify.annotations.NullMarked
public interface Marked {
    void vertx(@io.vertx.codegen.annotations.Nullable String s);
    void cancels(@org.jetbrains.annotations.Nullable @org.jetbrains.annotations.NotNull String s);
    void unspecified(@org.jspecify.annotations.NullnessUnspecified String s);
    void unknown(@javax.annotation.Nonnull(when = javax.annotation.meta.When.UNKNOWN) String s);
}

// ===== file: src/Mixed.java =====
package src;

public interface Mixed {
    void strictWins(@io.vertx.codegen.annotations.Nullable @org.jetbrains.annotations.NotNull String s);
    void cancels(@org.jetbrains.annotations.Nullable @org.jetbrains.annotations.NotNull String s);
    @org.jetbrains.annotations.Nullable @androidx.annotation.RecentlyNonNull String maybe();
}

// ===== file: src/Marked.java =====
package src;

@org.jspecify.annotations.NullMarked
public interface Marked {
    void vertx(@io.vertx.codegen.annotations.Nullable String s);
    void cancels(@org.jetbrains.annotations.Nullable @org.jetbrains.annotations.NotNull String s);
    void unspecified(@org.jspecify.annotations.NullnessUnspecified String s);
    void unknown(@javax.annotation.Nonnull(when = javax.annotation.meta.When.UNKNOWN) String s);
}

// ===== file: usage.kt =====
fun mixedLib(mixed: lib.Mixed) {
    mixed.strictWins(null) //~ K12002 java-annotations-of-one-type
    mixed.cancels(null)
    val maybe = mixed.maybe()
    maybe.length //~ K12004
}

fun markedLib(marked: lib.Marked) {
    marked.vertx(null)
    marked.cancels(null) //~ K12002 java-annotations-of-one-type
    marked.unspecified(null)
    marked.unknown(null)
}

fun mixedSrc(mixed: src.Mixed) {
    mixed.strictWins(null) //~ K12002 java-annotations-of-one-type
    mixed.cancels(null)
    val maybe = mixed.maybe()
    maybe.length //~ K12004
}

fun markedSrc(marked: src.Marked) {
    marked.vertx(null)
    marked.cancels(null) //~ K12002 java-annotations-of-one-type
    marked.unspecified(null)
    marked.unknown(null)
}
