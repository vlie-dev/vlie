//! tests: K06008 expect-actual-alias-signature
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=f0e957eb6fcb707a
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: p/Calls.kt =====
// MODULE: commonMain ->
package p

expect fun launch(n: Int): Int
expect fun String.move(): Int
expect fun result(): List<Int>
expect fun <T> wrap(n: List<T>): List<T>

// ===== file: p/Calls.jvm.kt =====
// MODULE: jvmMain -> refines:commonMain
package p

typealias Count = Int
typealias Text = String
typealias Items<T> = List<T>
actual fun launch(n: Count): Int = n
fun launch(n: String): String = n
actual fun Text.move(): Int = length
actual fun result(): Items<Count> = emptyList()
actual fun <T> wrap(n: Items<T>): Items<T> = n

// ===== file: app/Client.kt =====
// MODULE: client -> jvmMain, commonMain
package app

import p.launch
import p.move
import p.result
import p.wrap

fun use() {
    val a: Int = launch(2)
    val b: String = launch("name")
    val c: Int = "text".move()
    val d: List<Int> = result()
    val e: List<Int> = wrap(d)
}
