//! verdict: kotlinc 2.4.20 reject h=99561798c1b6172a ARGUMENT_TYPE_MISMATCH@10:23 ARGUMENT_TYPE_MISMATCH@17:23 ARGUMENT_TYPE_MISMATCH@26:23 ARGUMENT_TYPE_MISMATCH@31:28 UNSAFE_CALL@41:26 UNSAFE_CALL@46:26 ARGUMENT_TYPE_MISMATCH@52:22
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package storedfactsnearmiss

fun take(name: String) {}

fun mutableBooleanLocal(name: String?) {
    var hasName = name != null
    if (hasName) take(name) //~ K11003
}

fun reassignedCheckedLocal(name0: String?) {
    var name = name0
    val hasName = name != null
    name = null
    if (hasName) take(name) //~ K11003
}

fun conditionallyReassignedCheckedLocal(name0: String?, flag: Boolean) {
    var name = name0
    val hasName = name != null
    if (flag) {
        name = null
    }
    if (hasName) take(name) //~ K11003
}

fun explicitTypeAliasDoesNotNarrowOriginal(x: String?) {
    val copy: String? = x
    if (copy != null) take(x) //~ K11003
}

class Node(val prev: Node?)
fun Node.use() = Unit

fun safeCallSourceReassigned(n0: Node?) {
    var n = n0
    val before = n?.prev
    n = null
    if (before != null) n.use() //~ K12004
}

fun safeCallNullResultDoesNotProveReceiver(n: Node?) {
    val before = n?.prev
    if (before == null) n.use() //~ K12004
}

fun subjectfulWhenOnMutableBoolean(name: String?) {
    var hasName = name != null
    when (hasName) {
        true -> take(name) //~ K11003
        false -> Unit
    }
}
