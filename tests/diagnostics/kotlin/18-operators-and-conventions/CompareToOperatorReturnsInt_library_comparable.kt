//! tests: K18003 library-comparable
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.math.BigDecimal

fun <T : Comparable<T>> larger(a: T, b: T) = if (a > b) a else b

fun compare(a: BigDecimal, b: BigDecimal) {
    a < b
    "a" < "b"
    larger(1, 2)
}
