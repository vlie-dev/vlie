//! language-version: 2.4
//! tests: K12004 java-annotation-of-an-array
//! tests: K12002 java-annotation-of-an-array
//! verdict: kotlinc 2.5.0 reject h=cc4f236f803979dd UNSAFE_CALL@79:24 UNSAFE_CALL@81:30 NULL_FOR_NONNULL_TYPE@85:18 NULL_FOR_NONNULL_TYPE@87:17 UNSAFE_CALL@94:20 UNSAFE_CALL@96:24 UNSAFE_CALL@98:30 UNSAFE_CALL@104:22 ARGUMENT_TYPE_MISMATCH@106:20 NULL_FOR_NONNULL_TYPE@107:18 NULL_FOR_NONNULL_TYPE@109:17 ARGUMENT_TYPE_MISMATCH@110:17
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// An annotation before a Java array type is about the array when it is only
// a declaration annotation. One that is a type-use annotation is about the
// element (JLS 9.7.4), also when it is both.

// ===== file: classpath/lib/org/jetbrains/annotations/Nullable.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.PARAMETER, ElementType.TYPE_USE})
@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}

// ===== file: classpath/lib/org/jetbrains/annotations/NotNull.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.PARAMETER, ElementType.TYPE_USE})
@Retention(RetentionPolicy.RUNTIME)
public @interface NotNull {}

// ===== file: classpath/lib/androidx/annotation/Nullable.java =====
package androidx.annotation;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.PARAMETER})
@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}

// ===== file: classpath/lib/androidx/annotation/NonNull.java =====
package androidx.annotation;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.PARAMETER})
@Retention(RetentionPolicy.RUNTIME)
public @interface NonNull {}

// ===== file: classpath/lib/lib/Arrays.java =====
package lib;

public interface Arrays {
    @org.jetbrains.annotations.Nullable String[] elementOrNull();
    @androidx.annotation.Nullable String[] arrayOrNull();
    String @org.jetbrains.annotations.Nullable [] writtenOnTheArray();
    @org.jetbrains.annotations.Nullable String[][] innermostOrNull();
    void element(@org.jetbrains.annotations.NotNull String[] a);
    void array(@androidx.annotation.NonNull String[] a);
    void both(@org.jetbrains.annotations.NotNull String @org.jetbrains.annotations.NotNull [] a);
}

// ===== file: src/Arrays.java =====
package src;

public interface Arrays {
    @org.jetbrains.annotations.Nullable String[] elementOrNull();
    @androidx.annotation.Nullable String[] arrayOrNull();
    String @org.jetbrains.annotations.Nullable [] writtenOnTheArray();
    @org.jetbrains.annotations.Nullable String[][] innermostOrNull();
    void element(@org.jetbrains.annotations.NotNull String[] a);
    void array(@androidx.annotation.NonNull String[] a);
    void both(@org.jetbrains.annotations.NotNull String @org.jetbrains.annotations.NotNull [] a);
}

// ===== file: usage.kt =====
fun fromAClassFile(arrays: lib.Arrays, nulls: Array<String?>) {
    val elementOrNull = arrays.elementOrNull()
    println(elementOrNull.size) //~ K46001
    val arrayOrNull = arrays.arrayOrNull()
    println(arrayOrNull.size) //~ K12004 java-annotation-of-an-array
    val writtenOnTheArray = arrays.writtenOnTheArray()
    println(writtenOnTheArray.size) //~ K12004 java-annotation-of-an-array
    val innermostOrNull = arrays.innermostOrNull()
    println(innermostOrNull.size) //~ K46001
    arrays.element(null)
    arrays.array(null) //~ K12002 java-annotation-of-an-array
    arrays.array(nulls)
    arrays.both(null) //~ K12002 java-annotation-of-an-array
}

fun fromSource(arrays: src.Arrays, nulls: Array<String?>) {
    val elementOrNull = arrays.elementOrNull()
    println(elementOrNull.size) //~ K46001
    val element = elementOrNull[0]
    println(element.length) //~ K12004 java-annotation-of-an-array
    val arrayOrNull = arrays.arrayOrNull()
    println(arrayOrNull.size) //~ K12004 java-annotation-of-an-array
    val writtenOnTheArray = arrays.writtenOnTheArray()
    println(writtenOnTheArray.size) //~ K12004 java-annotation-of-an-array
    val innermostOrNull = arrays.innermostOrNull()
    println(innermostOrNull.size) //~ K46001
    val row = innermostOrNull[0]
    println(row.size) //~ K46001
    val innermost = row[0]
    println(innermost.length) //~ K12004 java-annotation-of-an-array
    arrays.element(null)
    arrays.element(nulls) //~ K11003
    arrays.array(null) //~ K12002 java-annotation-of-an-array
    arrays.array(nulls)
    arrays.both(null) //~ K12002 java-annotation-of-an-array
    arrays.both(nulls) //~ K11003
}
