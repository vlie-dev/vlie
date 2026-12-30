//! verdict: kotlinc 2.5.0 reject h=adbaabc46202f0da UNRESOLVED_REFERENCE@15:12 UNRESOLVED_REFERENCE@16:25
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

interface Value<T> { fun get(): T }
fun <T> box(value: T) = object : Value<T> {
    override fun get(): T = value
    fun own(): T = value
}
fun nestedBox() = listOf(object : Value<Int> {
    override fun get(): Int = 1
    fun own(): Int = get()
})
fun invalid() {
    box(1).own() //~ K06004
    nestedBox().first().own() //~ K06004
}
