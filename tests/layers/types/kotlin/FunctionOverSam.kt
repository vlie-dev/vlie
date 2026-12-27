// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun <T> choose(action: () -> T): T = action()
fun choose(action: Runnable) { action.run() }
fun text(): String = "value"
fun samOnly(action: Runnable): Int { action.run(); return 1 }
fun <T> arity(action: (Int) -> T): T = action(1)
fun arity(action: Runnable): Int { action.run(); return 1 }

fun lambda() = choose() { text() }
fun reference() = choose(::text)
fun functionValue(callback: () -> String) = choose(callback)
fun converted() = samOnly { text() }
fun onlyApplicable() = arity { -> text() }
fun direct(task: Runnable) = choose(task)
