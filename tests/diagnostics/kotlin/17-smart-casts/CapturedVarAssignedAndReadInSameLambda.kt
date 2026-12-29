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
        cb(s) //~ K17005
    }
    reset()
}
