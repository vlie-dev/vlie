//! verdict: kotlinc 2.5.0 accept h=dbf18052d416edb1
//! language-version: 2.4
//! tests: K10005 forkhandles-validator
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Problem
typealias Validator<T> = (T) -> Problem?
fun <T: Comparable<T>> min(threshold: T): Validator<T?> = { value -> if (value == null || value < threshold) Problem() else null }
fun <T: Comparable<T>> max(threshold: T): Validator<T?> = { value -> if (value == null || value > threshold) Problem() else null }
infix fun <T> Validator<T>.and(other: Validator<T>): Validator<T> = { value -> this(value) ?: other(value) }
fun check() {
    val validator = min(18) and max(65)
    val result: Problem? = validator(30)
}
