//! verdict: kotlinc 2.4.20 reject h=d72aded04cdb1585 UNSAFE_CALL@44:19
//! tests: K12004 annotated-array-element-nullability
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: Nullable.java =====
package org.jetbrains.annotations;

import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER, ElementType.TYPE_USE})
public @interface Nullable {}

// ===== file: Arrays.java =====
import org.jetbrains.annotations.Nullable;

public class Arrays {
    public @Nullable String[] field = {};
    public @Nullable String[] values() { return field; }
}

// ===== file: Entries.java =====
public record Entries(@org.jetbrains.annotations.Nullable String... entries) {}

// ===== file: usage.kt =====
fun recordSize(value: Entries): Int {
    val entries = value.entries()
    return entries.size //~ K46001
}

fun methodSize(value: Arrays): Int {
    val entries = value.values()
    return entries.size //~ K46001
}

fun fieldSize(value: Arrays): Int {
    val entries = value.field
    return entries.size //~ K46001
}

fun elementLength(value: Entries): Int {
    val element = value.entries()!![0]
    return element.length //~ K12004
}
