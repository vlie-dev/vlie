//! expect: none
//! options: -opt-in=kotlin.contracts.ExperimentalContracts
//! tests: K06004 source-function-contract
//! verdict: kotlinc 2.5.0 accept h=0efb39ab64b29d19
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
import kotlin.contracts.contract

open class Value<T>
class Leaf<T>: Value<T>() { fun leafOnly(): Int = 1 }
open class Owner<T> {
    fun Value<T>.verified(): Boolean {
        contract { returns(true) implies (this@verified is Leaf<T>) }
        return this is Leaf<T>
    }
}
class Concrete: Owner<String>() {
    fun read(x: Value<String>): Int = if (x.verified()) x.leafOnly() else 0
}
