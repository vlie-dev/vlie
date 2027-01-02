//! language-version: 2.1
//! kotlin-compiler: 2.1.21
//! options: -Xnullability-annotations=@org.jetbrains.annotations:warn
//! tests: K12013 nested-lambda-return-gate
//! expect: none
//! verdict: kotlinc 2.1.21 accept h=7a4bb3b0762ad779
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
inline fun visit(action: () -> Unit): Unit = action()

fun accepted(api: Api, flag: Boolean): String = produce outer@{
    if (flag) visit { return@outer api.maybe() }
    "ok"
}
