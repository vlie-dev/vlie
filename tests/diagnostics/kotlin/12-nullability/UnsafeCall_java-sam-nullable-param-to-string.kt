//! tests: K12004 java-sam-nullable-param-to-string
//! verdict: kotlinc 2.4.20 accept h=baf7391d390c4d11
//! expect: none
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
class Scope

class Use : Api() {
    fun after(handler: Scope.() -> Unit): Use = this

    fun check() {
        after { ctx, value, failure -> println(value.toString()) }
    }
}
