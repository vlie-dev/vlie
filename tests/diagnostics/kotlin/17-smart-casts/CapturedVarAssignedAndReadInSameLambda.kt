//! verdict: kotlinc 2.4.20 reject h=cc2e6e1eaecff780 SMARTCAST_IMPOSSIBLE@24:12
//! varies: assigned-and-read-in-same-lambda
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package capturedassign

class Session { fun close() {} }
fun <R> withTx(block: () -> R): R = block()

fun runClean(cb: (Session) -> Unit) {
    var s: Session? = null
    withTx {
        s = Session()
        cb(s)
        s.close()
    }
}

fun runWithNullingClosure(cb: (Session) -> Unit) {
    var s: Session? = null
    val reset = { s = null }
    withTx {
        s = Session()
        cb(s) //~ K17005 lambda-write
    }
    reset()
}
