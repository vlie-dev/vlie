//! verdict: kotlinc 2.4.20 accept h=f4395cec72f9e874
//! tests: K10001 implicit-property-reads-are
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
