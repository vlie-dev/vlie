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
