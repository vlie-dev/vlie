//! verdict: kotlinc 2.4.20 reject h=deed4cc0433948be UNSAFE_CALL@25:17
//! tests: K12004 java-annotation-family-nullability
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: androidx/annotation/Nullable.java =====
package androidx.annotation;
public @interface Nullable {}

// ===== file: com/example/Nullable.java =====
package com.example;
public @interface Nullable {}

// ===== file: Api.java =====
import androidx.annotation.*;

public class Api {
    @Nullable public String maybe() { return null; }
    @com.example.Nullable public String platform() { return ""; }
}

// ===== file: Usage.kt =====
fun length(api: Api): Int {
    val maybe = api.maybe()
    return maybe.length //~ K12004
}

fun platformLength(api: Api): Int {
    val platform = api.platform()
    return platform.length //~ K46001
}
