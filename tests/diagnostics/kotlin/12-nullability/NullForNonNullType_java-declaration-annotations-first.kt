//! language-version: 2.4
//! tests: K12002 java-declaration-annotations-first
//! tests: K12004 java-declaration-annotations-first
//! verdict: kotlinc 2.5.0 reject h=66492d69c2dd4fa4 NULL_FOR_NONNULL_TYPE@78:18 UNSAFE_CALL@80:17 NULL_FOR_NONNULL_TYPE@85:18 UNSAFE_CALL@87:17
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// The annotations of a Java declaration come before those of its type, in
// source as in a class file. Two that contradict each other end the reading,
// so the order decides whether a third one still counts.

// ===== file: classpath/lib/org/jetbrains/annotations/NotNull.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER, ElementType.TYPE_USE})
@Retention(RetentionPolicy.RUNTIME)
public @interface NotNull {}

// ===== file: classpath/lib/org/jetbrains/annotations/Nullable.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER, ElementType.TYPE_USE})
@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}

// ===== file: classpath/lib/androidx/annotation/RecentlyNonNull.java =====
package androidx.annotation;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER, ElementType.TYPE_USE})
@Retention(RetentionPolicy.RUNTIME)
public @interface RecentlyNonNull {}

// ===== file: classpath/lib/androidx/annotation/RecentlyNullable.java =====
package androidx.annotation;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER, ElementType.TYPE_USE})
@Retention(RetentionPolicy.RUNTIME)
public @interface RecentlyNullable {}

// ===== file: classpath/lib/lib/Mixed.java =====
package lib;

import androidx.annotation.*;
import org.jetbrains.annotations.*;

public abstract class Mixed {
    @Nullable public java.lang.@RecentlyNullable @RecentlyNonNull String agreed;
    @RecentlyNullable @RecentlyNonNull public java.lang.@Nullable String cancelled;

    public abstract void agrees(@NotNull java.lang.@RecentlyNullable @RecentlyNonNull String s);
    public abstract void cancels(@RecentlyNullable @RecentlyNonNull java.lang.@NotNull String s);
}

// ===== file: src/Mixed.java =====
package src;

import androidx.annotation.*;
import org.jetbrains.annotations.*;

public abstract class Mixed {
    @Nullable public java.lang.@RecentlyNullable @RecentlyNonNull String agreed;
    @RecentlyNullable @RecentlyNonNull public java.lang.@Nullable String cancelled;

    public abstract void agrees(@NotNull java.lang.@RecentlyNullable @RecentlyNonNull String s);
    public abstract void cancels(@RecentlyNullable @RecentlyNonNull java.lang.@NotNull String s);
}

// ===== file: usage.kt =====
fun fromAClassFile(mixed: lib.Mixed) {
    mixed.agrees(null) //~ K12002 java-declaration-annotations-first
    mixed.cancels(null)
    mixed.agreed.length //~ K12004 java-declaration-annotations-first
    mixed.cancelled.length //~ K46001
}

fun fromSource(mixed: src.Mixed) {
    mixed.agrees(null) //~ K12002 java-declaration-annotations-first
    mixed.cancels(null)
    mixed.agreed.length //~ K12004 java-declaration-annotations-first
    mixed.cancelled.length //~ K46001
}
