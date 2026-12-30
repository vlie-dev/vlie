//! verdict: kotlinc 2.4.20 accept h=ea9be1f37f29660a
//! expect: none
//! tests: K06004 multiplatform-getter-contract
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: p/Common.kt =====
// MODULE: commonMain ->
package p
import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.contract

expect open class Base
expect class Sub : Base { fun subOnly(): Int }

@OptIn(ExperimentalContracts::class)
val Base.isSub: Boolean
    get() {
        contract { returns(true) implies (this@isSub is Sub) }
        return this is Sub
    }
// ===== file: p/Platform.kt =====
// MODULE: jvmMain -> refines:commonMain
package p
actual open class Base
actual class Sub : Base() { actual fun subOnly(): Int = 1 }
fun use(base: Base): Int = if (base.isSub) base.subOnly() else 0
