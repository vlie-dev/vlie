//! expect: none
//! tests: K06008 generic-java-sam-list-plus-reference
//! from: cashapp/paparazzi/PaparazziPlugin.kt:196
//! verdict: kotlinc 2.4.20 accept h=a6c7a0abad4d50a2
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
// ===== file: classpath/lib/library/Values.java =====
package library;

import org.jspecify.annotations.NullMarked;
import org.jspecify.annotations.Nullable;

@NullMarked
public interface Values<T> {
    void set(@Nullable Iterable<? extends T> elements);
    void set(Value<? extends Iterable<? extends T>> value);
}
// ===== file: classpath/lib/library/ListValue.java =====
package library;

import java.util.List;
import org.jspecify.annotations.NullMarked;

@NullMarked
public interface ListValue<T> extends Value<List<T>>, Values<T> {}
// ===== file: classpath/lib/library/Registry.java =====
package library;

import org.jspecify.annotations.NullMarked;

@NullMarked
public interface Registry {
    <T> void register(Class<T> type, Configuration<? super T> configure);
}
// ===== file: classpath/lib/library/Configuration.java =====
package library;

import org.jspecify.annotations.NullMarked;

@NullMarked
public interface Configuration<T> {
    void configure(T target);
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
import library.ListValue
import library.Registry
import library.Value

class Configurator {
    private fun Value<List<String>>?.normalize(): Value<List<String>> =
        this ?: error("unavailable")

    fun combine(left: Value<List<String>>?, right: Value<List<String>>?): Value<List<String>> =
        left.normalize().combine(right.normalize(), List<String>::plus)

    fun assign(target: ListValue<String>, left: Value<List<String>>?, right: Value<List<String>>?) {
        target.set(left.normalize().combine(right.normalize(), List<String>::plus))
    }

    fun register(registry: Registry, left: Value<List<String>>?, right: Value<List<String>>?) {
        registry.register(Settings::class.java) { settings ->
            settings.values.set(left.normalize().combine(right.normalize(), List<String>::plus))
        }
    }
}

class Settings(val values: ListValue<String>)
