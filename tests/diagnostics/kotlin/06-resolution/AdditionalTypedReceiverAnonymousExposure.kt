//! verdict: kotlinc 2.5.0 accept h=5e40be41e542cfae
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

interface Value<T> { fun get(): T }
fun <T> box(value: T) = object : Value<T> {
    override fun get(): T = value
    fun hidden(): T = value
}
private fun localBox() = object : Value<String> {
    override fun get(): String = "value"
    fun extra(): String = get()
}
val publicBox = object : Value<String> {
    override fun get(): String = "value"
}
fun nestedBox() = listOf(object : Value<Int> {
    override fun get(): Int = 1
    fun hidden(): Int = get()
})
fun verify() {
    val a: Int = box(1).get()
    val b: String = localBox().extra()
    val c: String = publicBox.get()
    val d: Int = nestedBox().first().get()
    fun local() = object { fun own() = 1 }
    val e: Int = local().own()
}
