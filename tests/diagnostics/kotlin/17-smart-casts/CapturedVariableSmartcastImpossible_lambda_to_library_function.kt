//! verdict: kotlinc 2.5.0 reject h=9d2b2d5de1ea5e61 SMARTCAST_IMPOSSIBLE@7:31 UNSAFE_CALL@15:36
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun read(start: String?): Int {
    var value: String? = start
    kotlin.concurrent.thread { value = null }
    if (value != null) return value.length
                           // ^^^^^ K17005 lambda-to-library-function
    return 0
}

fun readAlias(start: String?): Int {
    var value = start
    kotlin.concurrent.thread { value = null }
    if (value != null) return value.length
                           // ^^^^^ K12004 alias-written-by-closure
    return 0
}
