//! expect: none
//! verdict: kotlinc 2.5.0 accept h=965a1901895a4d42
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Matcher {
    operator fun contains(transform: (Int) -> Int): Boolean = true
}

fun included(matcher: Matcher) = ({ value -> value }) in matcher
fun excluded(matcher: Matcher) = ({ value -> value }) !in matcher
