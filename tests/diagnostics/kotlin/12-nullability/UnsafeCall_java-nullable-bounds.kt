//! verdict: kotlinc 2.4.20 reject h=6ede653c75a335b0 UNSAFE_CALL@28:18 UNSAFE_CALL@33:18
//! tests: K12004 java-nullable-bounds
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: org/jetbrains/annotations/Nullable.java =====
package org.jetbrains.annotations;
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
@Target(ElementType.TYPE_USE)
public @interface Nullable {}

// ===== file: p/Api.java =====
package p;
import org.jetbrains.annotations.Nullable;

public class Api<T extends @Nullable CharSequence> {
    public T echo(T value) { return value; }
    public static <U extends @Nullable CharSequence> U pass(U value) { return value; }
}

// ===== file: q/Use.kt =====
package q
import p.Api

fun classBound(api: Api<String?>, value: String?): Int {
    val result = api.echo(value)
    return result.length //~ K12004
}

fun methodBound(value: String?): Int {
    val result = Api.pass(value)
    return result.length //~ K12004
}

fun guarded(api: Api<String?>, value: String?): Int =
    (api.echo(value)?.length ?: 0) + (Api.pass(value)?.length ?: 0)
