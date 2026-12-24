//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package p

class A {
    val names = listOf("a")
    val items get() = names
}

val top = A().items
val computed get() = top

fun sizes(a: A): Int = a.names.size + a.items.size + top.size + computed.size
