//! tests: K18002 step-result
//! varies: the operator is a member of an object expression
//! verdict: kotlinc 2.5.0 reject h=f5d5f5603c0a780e INAPPLICABLE_OPERATOR_MODIFIER@13:9 INAPPLICABLE_OPERATOR_MODIFIER@14:9
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
open class Step

class Holder {
    val kept = object : Step() {
        operator fun inc() = this
    }
    val widened = object : Step() {
        operator fun inc(): Step = this //~ K18002 step-result
        operator fun dec(): Holder = Holder() //~ K18002 step-result
    }
    val lazily = run {
        object : Step() {
            operator fun inc() = this
        }
    }

    operator fun dec(): Holder = this
}
