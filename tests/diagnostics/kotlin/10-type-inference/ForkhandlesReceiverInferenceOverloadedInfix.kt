//! verdict: kotlinc 2.5.0 accept h=cb94ee176c23b21f
//! language-version: 2.4
//! tests: K10006 forkhandles-overloadedinfix
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

sealed class Outcome<out V, out E>
class Weather(val pressure: Int)
class Fault(val code: Int)
fun weather(): Outcome<Weather, Fault> = TODO()
infix fun <T> Outcome<T, *>.shouldSucceed(block: (T) -> Unit) {}
infix fun <T> Outcome<T, *>.shouldSucceed(value: T) {}
infix fun <E> Outcome<*, E>.shouldFail(block: (E) -> Unit) {}
infix fun <E> Outcome<*, E>.shouldFail(value: E) {}
infix fun Int.assertGreaterThan(value: Int) {}
infix fun Int.assertIn(range: IntRange) {}
fun check() {
    weather() shouldSucceed { weather -> weather.pressure assertGreaterThan 1 }
    weather() shouldFail { fault -> fault.code assertIn 400..499 }
}
