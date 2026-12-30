//! verdict: kotlinc 2.5.0 reject h=af63a233f43da1ec UNSAFE_CALL@17:13
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun exhaustive(x: String?, b: Boolean): Int {
    when (b) {
        true -> if (x == null) return 0
        false -> return 0
    }
    return x.length
}

fun liveNullablePath(x: String?, b: Boolean): Int {
    when (b) {
        true -> if (x == null) return 0
        false -> Unit
    }
    return x.length //~ K12004 nullable-when-exit
}
