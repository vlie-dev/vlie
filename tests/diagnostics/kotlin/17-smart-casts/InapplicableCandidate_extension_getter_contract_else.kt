//! verdict: kotlinc 2.5.0 reject h=27b468c5bc3c1c6e ARGUMENT_TYPE_MISMATCH@25:14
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
        take(base) //~ K11003 extension-getter-contract-else
    }
}
