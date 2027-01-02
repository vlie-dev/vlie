//! options: -Xnullability-annotations=@org.jetbrains.annotations:warn
//! tests: K12013 nested-lambda-return-near-miss
//! verdict: kotlinc 2.5.0 accept h=1e70ec69209bbf21 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@29:36
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: org/jetbrains/annotations/Nullable.java =====
package org.jetbrains.annotations;

public @interface Nullable {}

// ===== file: a/Api.java =====
package a;

import org.jetbrains.annotations.Nullable;

public class Api {
    @Nullable public String maybe() { return null; }
}

// ===== file: usage.kt =====
import a.Api

inline fun produce(block: () -> String): String = block()
inline fun nullable(block: () -> String?): String? = block()
inline fun visit(action: () -> Unit): Unit = action()

fun reported(api: Api, flag: Boolean): String = produce outer@{
    if (flag) visit { return@outer api.maybe() } //~ K12013 nested-lambda-return
    "ok"
}

fun accepted(api: Api, flag: Boolean): String? = nullable outer@{
    if (flag) visit { return@outer api.maybe() }
    null
}
