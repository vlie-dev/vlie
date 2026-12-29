//! verdict: kotlinc 2.4.20 accept h=9ba3ca8acbd0b751
//! expect: none
//! tests: K11003 member-getter-contract
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.contract

open class Base {
    @OptIn(ExperimentalContracts::class)
    val isSub: Boolean
        get() {
            contract { returns(true) implies (this@Base is Sub) }
            return this is Sub
        }
}
class Sub : Base()
fun take(sub: Sub) {}
fun member(base: Base) { if (base.isSub) take(base) }

open class Box<T>
class Leaf<T>(val value: T) : Box<T>()

@OptIn(ExperimentalContracts::class)
val <T> Box<T>.asLeaf: Leaf<T>?
    get() {
        contract { returnsNotNull() implies (this@asLeaf is Leaf<T>) }
        return this as? Leaf<T>
    }

fun typeTest(box: Box<String>): String = if (box.asLeaf is Leaf<String>) box.value else ""

fun cast(box: Box<String>): String {
    box.asLeaf as Leaf<String>
    return box.value
}
