//! verdict: kotlinc 2.4.20 reject h=fce271e1ebc59d90 SMARTCAST_IMPOSSIBLE@35:48 SMARTCAST_IMPOSSIBLE@36:54 SPREAD_OF_NULLABLE@37:47
//! varies: java-source-unannotated-param-and-varargs
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: org/jetbrains/annotations/NotNull.java =====
package org.jetbrains.annotations;
import java.lang.annotation.*;
@Target({ElementType.METHOD, ElementType.PARAMETER, ElementType.FIELD, ElementType.TYPE_USE})
public @interface NotNull {}
// ===== file: sample/JavaApi.java =====
package sample;
import org.jetbrains.annotations.NotNull;
public class JavaApi {
    public static String accept(String value) { return value; }
    public static String acceptStrict(@NotNull String value) { return value; }
    public static void acceptVararg(String... values) {}
    public static void acceptStrictVararg(@NotNull String... values) {}
    public static void acceptNestedArrayVararg(String[]... values) {}
}
// ===== file: sample/Holder.kt =====
package sample
class Holder {
    private var name: String? = null
    private var arr: Array<String>? = null
    fun useUnannotated() {
        if (name != null) {
            JavaApi.accept(name)
            JavaApi.acceptVararg(name)
        }
        if (arr != null) {
            JavaApi.acceptNestedArrayVararg(arr)
        }
    }
    fun useStrict() {
        if (name != null) JavaApi.acceptStrict(name) //~ K17001 non-null-parameter
        if (name != null) JavaApi.acceptStrictVararg(name) //~ K17001 non-null-parameter
        if (arr != null) JavaApi.acceptVararg(*arr) //~ K17001 non-null-parameter
    }
}
