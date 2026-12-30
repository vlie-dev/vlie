//! verdict: kotlinc 2.5.0 reject h=7a9bcdf713a9493d UNSAFE_IMPLICIT_INVOKE_CALL@7:27 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@14:27
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun call(start: (() -> Unit)?) {
    var callback = start
    kotlin.concurrent.thread { callback = null }
    if (callback != null) callback()
                       // ^^^^^^^^ K12006 alias-written-by-closure
}

fun callExplicitType(start: (() -> Unit)?) {
    var callback: (() -> Unit)? = start
    kotlin.concurrent.thread { callback = null }
    if (callback != null) callback()
                       // ^^^^^^^^ K17006 lambda-to-library-function
}
