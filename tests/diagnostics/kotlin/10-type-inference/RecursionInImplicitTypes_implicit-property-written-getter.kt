//! verdict: kotlinc 2.4.20 accept h=99a730a682736bf2
//! tests: K10001 implicit-property-written-getter
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Node(val parent: Node?) {
    val root get(): Node = parent?.root ?: this
    val depth get(): Int = if (parent == null) 0 else parent.depth + 1
    val label get(): String = label
    val count get(): Int { return count }
}

val typedTop get(): String = typedTop
fun read(n: Node): Int = n.root.depth + n.label.length + n.count + typedTop.length
