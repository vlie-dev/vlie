//! verdict: kotlinc 2.5.0 reject h=c27315c6626fcc12 UNSAFE_CALL@16:14 UNSAFE_CALL@33:14 UNSAFE_CALL@50:6 UNSAFE_CALL@60:6
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun stableUpdate() {
    var i: Any = 1
    if (i is Int) {
        while (i != 10) i++
    }
}

fun changedInLoop() {
    var i: Int? = 1
    if (i != null) {
        while (i != 10) {
            i++ //~ K12005 loop-back-edge-null
            i = null
        }
    }
}

fun elvisInsideDoWhile(x: String?): Int {
    do {
        x ?: x!!.length
        if (x.length == 0) break
    } while (true)
    return x.length
}

fun elvisNearMiss(x: String?, y: String?): Int {
    do {
        x ?: y!!.length
        if (x.length == 0) break //~ K12004 loop-elvis-near-miss
    } while (true)
    return 0
}

data class Node(val n: Node?) {
    fun next(): Node? = n
    fun use() {}
}

fun breakExit(start: Node) {
    var e: Node? = start
    for (i in 0..42) {
        if (e == null) break
        e.use()
        e = e.next()
    }
    e.use() //~ K12004 loop-exit-null
}

fun continueExit(start: Node) {
    var e: Node? = start
    for (i in 0..42) {
        if (e == null) continue
        e.use()
        e = e.next()
    }
    e.use() //~ K12004 loop-exit-null
}
