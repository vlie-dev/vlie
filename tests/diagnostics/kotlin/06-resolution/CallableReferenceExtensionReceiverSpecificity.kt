//! language-version: 2.2
//! verdict: kotlinc 2.4.20 reject h=e0cc90be72223167 OVERLOAD_RESOLUTION_AMBIGUITY@28:43
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

interface Label
class ExactLabel : Label

fun Label.describe(): String = "label"
fun ExactLabel.describe(): String = "exact"

fun boundLabel(value: ExactLabel): () -> String = value::describe
fun unboundLabel(): (ExactLabel) -> String = ExactLabel::describe

fun <T> Collection<T>.summary(): CharSequence = "collection"
fun <T> List<T>.summary(): String = "list"

fun summaries(groups: List<List<Int>>): List<String> {
    val result = groups.map(List<Int>::summary)
    return result
}

interface Left
interface Right
class Both : Left, Right
fun Left.label(): String = "left"
fun Right.label(): String = "right"
fun ambiguous(): (Both) -> String = Both::label
//~^ K06008 incomparable-callable-reference-receivers
