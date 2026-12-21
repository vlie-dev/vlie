// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package org.vlie.tests

context(logger: Logger)
// <------- storage.modifier.kotlin
fun describe(n: Int): String = when (n) {
    is Int if n > 0 -> "positive"
//         ^^ keyword.control.conditional.kotlin
    else -> "other"
}

fun range(n: Int) = (0..<n).map { it }
//                    ^^^ keyword.operator.range.kotlin
//                       ^ !keyword.operator.comparison.kotlin

inline fun <reified T> only(values: List<Any?>): List<T> = values.filterIsInstance<T>()
//          ^^^^^^^ storage.modifier.kotlin !entity.name.function.kotlin
//                     ^^^^ entity.name.function.kotlin

val schema = $$"""{"$schema": "$$name", "sum": "$${1 + 1}", "cost": "$9"}"""
//           ^^^^^ string.quoted.triple.kotlin punctuation.definition.string.begin.kotlin
//                  ^^^^^^^ string.quoted.triple.kotlin !entity.string.template.element.kotlin
//                             ^^^^^^ entity.string.template.element.kotlin
//                                              ^^^ entity.string.template.element.kotlin
//                                                                   ^^ !entity.string.template.element.kotlin

val line = $$"$name costs $$price"
//         ^^^ string.quoted.double.kotlin
//            ^^^^^ !entity.string.template.element.kotlin
//                        ^^^^^^^ entity.string.template.element.kotlin

val plain = "$name and ${1 + 1}"
//           ^^^^^ entity.string.template.element.kotlin

data object Started
// <---- storage.modifier.kotlin

class Grid {
    typealias Cell = Pair<Int, Int>
//  ^^^^^^^^^ storage.type.kotlin
}

fun sum(values: List<Int>): Int {
    var total = 0
    for (value in values) {
        value.let {
            if (it < 0) break
//                      ^^^^^ keyword.control.kotlin
            total += it
        }
    }
    return total
}
