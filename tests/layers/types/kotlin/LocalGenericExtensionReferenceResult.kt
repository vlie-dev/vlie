// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun summaries(groups: List<List<Int>>) {
    fun <T> Collection<T>.summary(): CharSequence = "collection"
    fun <T> List<T>.summary(): String = "list"
    val result = groups.map(List<Int>::summary)
}
