//! verdict: kotlinc 2.5.0 reject h=96dcbeeadb8e5c76 UNSAFE_IMPLICIT_INVOKE_CALL@8:27 INITIALIZER_TYPE_MISMATCH@10:29 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@21:27 INITIALIZER_TYPE_MISMATCH@23:29
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun call(start: (() -> Int)?): Int {
    var callback = start
    val clear = { callback = null }
    if (callback != null) {
        val result: Int = callback()
                       // ^^^^^^^^ K12006 alias-written-by-closure
        val wrong: String = result //~ K08001
        clear()
        return result
    }
    return 0
}

fun callExplicitType(start: (() -> Int)?): Int {
    var callback: (() -> Int)? = start
    val clear = { callback = null }
    if (callback != null) {
        val result: Int = callback()
                       // ^^^^^^^^ K17006 reported-once
        val wrong: String = result //~ K08001
        clear()
        return result
    }
    return 0
}
