//! verdict: kotlinc 2.5.0 accept h=d232dd4a38caf895
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Container { fun member() {} }
class Holder(val runTask: Container)
class Outer {
    fun runTask(block: Container.() -> Unit): String = ""
}
operator fun Container.invoke(block: Container.() -> Unit): Int = 0
fun runTask(block: String.() -> Unit): String = ""
fun scope(holder: Holder): String = with(holder) { runTask { println(length) } }
fun nested(outer: Outer, holder: Holder): String = with(outer) {
    with(holder) { runTask { member() } }
}
