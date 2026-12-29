//! language-version: 2.2
//! verdict: kotlinc 2.4.20 reject h=5434348b91c2c609 OVERLOAD_RESOLUTION_AMBIGUITY@51:18
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

interface Label
class ExactLabel : Label

fun boundLabel(value: ExactLabel): () -> String {
    fun Label.describe(): String = "label"
    fun ExactLabel.describe(): String = "exact"
    return value::describe
}

fun unboundLabel(): (ExactLabel) -> String {
    fun Label.describe(): String = "label"
    fun ExactLabel.describe(): String = "exact"
    return ExactLabel::describe
}

fun localTotals(groups: List<List<Int>>): List<Int> {
    fun Collection<Int>.total(): Number = size
    fun List<Int>.total(): Int = size
    val result = groups.map(List<Int>::total)
    return result
}

fun localSummaries(groups: List<List<Int>>): List<String> {
    fun <T> Collection<T>.summary(): CharSequence = "collection"
    fun <T> List<T>.summary(): String = "list"
    val result = groups.map(List<Int>::summary)
    return result
}

fun capturedLabel(value: ExactLabel): () -> String {
    fun Label.describe(): String = "label"
    fun ExactLabel.describe(): String = "exact"
    class Reader {
        fun read(): () -> String = value::describe
    }
    return Reader().read()
}

interface Left
interface Right
class Both : Left, Right

fun localAmbiguous(): (Both) -> String {
    fun Left.label(): String = "left"
    fun Right.label(): String = "right"
    return Both::label
    //~^ K06008 incomparable-callable-reference-receivers
}
