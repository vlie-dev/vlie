//! expect: none
//! verdict: kotlinc 2.4.20 accept h=9ed270e799cd8b92
//! language-version: 2.2
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun Iterable<String>.cleaned() = map(String::trim).filter(String::isNotEmpty)

fun cleanedSequence(text: String) = text.lineSequence().map(String::trim)

fun cleanedCommas(text: String) = text.split(',').map(String::trim).filter(String::isNotEmpty)

fun cleanedList(values: List<String>?) {
    requireNotNull(values)
    values.map(String::trim).filter(String::isNotEmpty)
}
