//! tests: K10006 kotlin-callback-competing-any
//! verdict: kotlinc 2.4.20 accept h=e5275cd2bf80084c
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun interface Action { fun accept(value: String) }
fun choose(action: Action): Int = 1
fun choose(action: Any): String = ""
fun chooseFunction(action: (String) -> Unit): Int = 1
fun chooseFunction(action: Any): String = ""
class Receiver
fun Receiver.applyAction(action: Any): String = ""
fun Receiver.applyAction(action: Action): Int = 1
class Operators {
    operator fun get(action: Any): String = ""
    operator fun get(action: Action): Int = 1
}
fun test(r: Receiver, o: Operators) {
    val a: Int = choose { value -> println(value.length) }
    val b: Int = chooseFunction { value -> println(value.length) }
    val c: Int = r.applyAction { value -> println(value.length) }
    val d: Int = o[{ value -> println(value.length) }]
    val e: Int = choose { println(it.length) }
}
