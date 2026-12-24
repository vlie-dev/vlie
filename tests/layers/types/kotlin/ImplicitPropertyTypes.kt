// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package p

class Delegate {
    operator fun getValue(receiver: Any?, property: kotlin.reflect.KProperty<*>): List<String> =
        listOf("delegate")
}

class A {
    val names = listOf("a")
    val items get() = names
    val typed: List<String> = items
    val typedGetter get(): CharSequence = "a"
    val memberDelegate by Delegate()
}

var top = A().items
val computed get() = top
val topDelegate by Delegate()

fun sizes(a: A) = a.names.size + a.items.size + top.size + computed.size
fun declaredGetter(a: A) = a.typedGetter.length

fun localSize(): Int {
    class Local {
        val localNames = listOf("b")
        val localDelegate by Delegate()
    }
    return Local().localNames.size + Local().localDelegate.size
}

fun objectSize() = object { val objectNames = listOf("c") }.objectNames.size
