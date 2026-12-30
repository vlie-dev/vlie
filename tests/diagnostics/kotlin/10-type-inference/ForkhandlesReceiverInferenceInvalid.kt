//! verdict: kotlinc 2.5.0 reject h=9ffdb3df5d514edc CANNOT_INFER_PARAMETER_TYPE@12:18 ARGUMENT_TYPE_MISMATCH@12:22
//! language-version: 2.4
//! tests: K10005 forkhandles-invalid
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Problem
class NonComparable
typealias Validator<T> = (T) -> Problem?
fun <T: Comparable<T>> min(threshold: T): Validator<T?> = { null }
fun invalid() {
    val result = min(NonComparable()) //~ K10005
}
