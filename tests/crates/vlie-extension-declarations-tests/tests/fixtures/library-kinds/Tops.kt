// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// A source of tests/fixtures/library-kinds.jar, compiled with
// `kotlinc Tops.kt -jvm-target 17 -module-name kinds`.
package lib.kotlin

typealias Names = List<String>

@Deprecated("Use Names") internal typealias Pairs<A, B> = Map<A, List<B>>

fun <T : Comparable<T>> List<T>.top(limit: Int): T? = null

@Deprecated("Use top") internal fun idle() {}

var count: Int = 0
