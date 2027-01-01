//! language-version: 2.4
//! options: -Xnullability-annotations=@org.jetbrains.annotations:ignore
//! tests: K12014 java-qualifiers-warn
//! verdict: kotlinc 2.5.0 accept h=968a68fd0d0181eb RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@67:5 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@69:5 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@74:5 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@76:5
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// An annotation that only warns hides the strict default of `@NullMarked`,
// and an ignored one hides neither it nor the default.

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

// ===== file: classpath/lib/lib/Marked.java =====
package lib;

@org.jspecify.annotations.NullMarked
public interface Marked {
    @io.vertx.codegen.annotations.Nullable String warned();
    void vertx(@io.vertx.codegen.annotations.Nullable String s);
    @org.jetbrains.annotations.NotNull @io.vertx.codegen.annotations.Nullable String ignored();
    @org.jetbrains.annotations.Nullable String nonNull();
}

// ===== file: src/Marked.java =====
package src;

@org.jspecify.annotations.NullMarked
public interface Marked {
    @io.vertx.codegen.annotations.Nullable String warned();
    void vertx(@io.vertx.codegen.annotations.Nullable String s);
    @org.jetbrains.annotations.NotNull @io.vertx.codegen.annotations.Nullable String ignored();
    @org.jetbrains.annotations.Nullable String nonNull();
}

// ===== file: usage.kt =====
fun warnedLib(marked: lib.Marked) {
    marked.warned().length //~ K12014 java-qualifiers-warn
    marked.vertx(null)
    marked.ignored().length //~ K12014 java-qualifiers-warn
    marked.nonNull().length
}

fun warnedSrc(marked: src.Marked) {
    marked.warned().length //~ K12014 java-qualifiers-warn
    marked.vertx(null)
    marked.ignored().length //~ K12014 java-qualifiers-warn
    marked.nonNull().length
}
