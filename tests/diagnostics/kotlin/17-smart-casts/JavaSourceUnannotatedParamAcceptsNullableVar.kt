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
}
// ===== file: sample/Holder.kt =====
package sample
class Holder {
    private var name: String? = null
    fun useUnannotated() {
        if (name != null) JavaApi.accept(name)
    }
    fun useStrict() {
        if (name != null) JavaApi.acceptStrict(name) //~ K17001
    }
}
