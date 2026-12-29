//! tests: K06008 function-over-sam
//! verdict: kotlinc 2.4.20 accept h=e3b80acb8596ebe2
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun <T> choose(action: () -> T): T = action()
fun choose(action: Runnable) { action.run() }

fun text(): String = "value"
fun samOnly(action: Runnable): Int { action.run(); return 1 }
fun <T> arity(action: (Int) -> T): T = action(1)
fun arity(action: Runnable): Int { action.run(); return 1 }

fun test(task: Runnable) {
    val result = choose() { text() }
    val length: Int = result.length
    val reference: String = choose(::text)
    val callback: () -> String = ::text
    val functionValue: String = choose(callback)
    val converted: Int = samOnly { text() }
    val onlyApplicable: Int = arity { -> text() }
    val direct: Unit = choose(task)
}
