//! verdict: kotlinc 2.4.20 reject h=a433bd54d6026661
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package c06

import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.contract

open class Base
class Sub : Base()

@OptIn(ExperimentalContracts::class)
val Base.isSub: Boolean
    get() {
        contract { returns(true) implies (this@isSub is Sub) }
        return this is Sub
    }

fun take(sub: Sub) {}

fun use(base: Base) {
    if (base.isSub) {
        take(base)
    } else {
        take(base) //~ K11003
    }
}
