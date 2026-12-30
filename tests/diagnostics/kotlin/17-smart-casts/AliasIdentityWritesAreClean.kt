//! expect: none
//! verdict: kotlinc 2.5.0 accept h=8136898b352626ce
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// A write to the source keeps the facts of the value its copies hold.
fun aliases(p: String?): Int {
    var source = p
    val copy = source
    val second = copy
    if (source != null) {
        source = null
        return second.length + copy.length
    }
    return 0
}

fun guardBeforeClosure(p: Int?): Int {
    var x = p
    if (x != null) {
        class Change { fun set(n: Int) { x = n } }
        Change().set(1)
        return x.inc()
    }
    return 0
}
