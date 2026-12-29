//! expect: none
//! verdict: kotlinc 2.4.20 accept h=f7b7262b806fe81c
//! language-version: 2.2
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun relativeNames(prefix: String, names: List<String>): List<String> {
    fun String.relative() = takeIf { startsWith(prefix) }?.let { it.removePrefix(prefix) }
    return names.mapNotNull { it.relative() }.sorted()
}

fun nonNullNames(names: List<String?>) = names.mapNotNull { it }.sorted()
