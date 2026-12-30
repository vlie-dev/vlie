//! expect: none
//! tests: K06008 generic-java-sam-list-plus-reference
//! verdict: kotlinc 2.4.20 accept h=9d81cad847b8fc60
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: classpath/lib/library/Value.java =====
package library;

import java.util.function.BiFunction;
import org.jspecify.annotations.NullMarked;
import org.jspecify.annotations.Nullable;

@NullMarked
public interface Value<T> {
    <U, R> Value<R> combine(Value<U> other,
        BiFunction<? super T, ? super U, ? extends @Nullable R> operation);
}
// ===== file: classpath/lib/org/jspecify/annotations/NullMarked.java =====
package org.jspecify.annotations;
import java.lang.annotation.*;
@Target({ElementType.TYPE, ElementType.PACKAGE})
@Retention(RetentionPolicy.RUNTIME)
public @interface NullMarked {}
// ===== file: classpath/lib/org/jspecify/annotations/Nullable.java =====
package org.jspecify.annotations;
import java.lang.annotation.*;
@Target(ElementType.TYPE_USE)
@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}
// ===== file: Use.kt =====
import library.Value

class Configurator {
    private fun Value<List<String>>?.normalize(): Value<List<String>> =
        this ?: error("unavailable")

    fun combine(left: Value<List<String>>?, right: Value<List<String>>?): Value<List<String>> =
        left.normalize().combine(right.normalize(), List<String>::plus)
}
