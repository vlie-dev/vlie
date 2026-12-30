//! verdict: kotlinc 2.5.0 accept h=766788b66c554a5c
//! language-version: 2.4
//! tests: K11003 forkhandles-fold
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

sealed class Outcome<out T, out E>
class Success<out T>(val value: T): Outcome<T, Nothing>()
class Failure<out E>(val reason: E): Outcome<Nothing, E>()
inline fun <T, R, E> Outcome<T, E>.map(transform: (T) -> R): Outcome<R, E> = when(this) {
    is Success -> Success(transform(value))
    is Failure -> this
}
interface Value<P: Any>
private fun <IN, DOMAIN: Value<P>, P: Any> List<IN>.convert(
    fn: (IN) -> Outcome<DOMAIN, Exception>
) = when {
    isEmpty() -> Success(emptyList())
    else -> drop(1).fold(fn(first()).map(::listOf)) { acc, next ->
        when (acc) {
            is Success -> fn(next).map { acc.value + it }
            is Failure -> acc
        }
    }
}
