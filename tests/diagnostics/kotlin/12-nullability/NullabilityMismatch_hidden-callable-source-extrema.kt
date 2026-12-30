//! tests: K12001 hidden-callable-source-extrema
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=1fd18dac5bb801db
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class SBox {
    @Deprecated("old", level = DeprecationLevel.HIDDEN)
    fun high(): Long? = null
}
fun SBox.high(): Long = 1L
@Deprecated("old", level = DeprecationLevel.HIDDEN)
@JvmName("stopOld")
fun stop(b: SBox): Long? = null
fun stop(b: SBox): Long = 1L
fun check(b: SBox) {
    val a: Long = b.high()
    val c: Long = stop(b)
}
open class Base { open fun high(): Long? = null }
class Derived : Base() {
    @Deprecated("old", level = DeprecationLevel.HIDDEN)
    override fun high(): Long? = null
}
fun Derived.high(): Long = 1L
fun check(d: Derived) { val x: Long = d.high() }
