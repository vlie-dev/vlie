//! verdict: kotlinc 2.4.20 accept h=1f8d3b2e3d13f850
//! expect: none
//! tests: K10003 supertype-delegate
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Names : List<String> by emptyList()
class Counts : MutableMap<String, Int> by mutableMapOf()
class Generic<T> : Collection<List<T>> by listOf()
class Starred : Collection<List<*>> by listOf()
val literal = object : List<Int> by listOf() {}

fun <T> same(value: T): T = value
class Nested : Comparable<String> by same(TODO())
