//! tests: K18002 parenthesized-types
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Tag

operator fun (() -> Int).invoke(tag: Tag): String = "t"
operator fun (suspend () -> Int).times(tag: Tag): String = "t"
operator fun ((Int) -> Int)?.plus(tag: Tag): String = "t"
operator fun (Tag).compareTo(tag: Tag): (Int) {
    return 0
}
operator fun <T> (T & Any).minus(tag: Tag): String = "t"
