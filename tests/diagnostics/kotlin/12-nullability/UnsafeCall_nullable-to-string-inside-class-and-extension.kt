//! tests: K12004 nullable-to-string-inside-class-and-extension
//! verdict: kotlinc 2.4.20 reject h=8fbd24dc06287710 UNSAFE_CALL@47:28 UNSAFE_CALL@57:28
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: org/jspecify/annotations/Nullable.java =====
package org.jspecify.annotations;

import java.lang.annotation.ElementType;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;

@Target(ElementType.TYPE_USE)
@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}

// ===== file: Api.java =====
import org.jspecify.annotations.Nullable;

public class Api {
    public interface After {
        void apply(String ctx, @Nullable Object value, @Nullable Throwable failure);
    }

    public Api after(After callback) {
        return this;
    }
}

// ===== file: Use.kt =====
class Probe {
    fun format(value: Any?): String = value.toString()
}

fun Map<String, Any?>.formatEntry(value: Any?): String = value.toString()

class Box {
    fun label(): Int = 1
    fun count(): Int = 2
}

fun Box?.label(): String = "nullable"
fun Box?.count(x: Int): String = "nullable"

fun checkBox(b: Box?): String {
    val wrongArity: Int = b.count() //~ K12004
    val s: String = b.label()
    return s + wrongArity
}

class Use : Api() {
    fun check() {
        after { _, value, failure ->
            println(value.toString())
            println(value.hashCode())
            println(failure.message) //~ K12004
        }
    }
}
