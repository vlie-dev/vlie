//! language-version: 2.2
//! verdict: kotlinc 2.5.0 reject h=835c8a2be7d4832b UNSAFE_CALL@20:13
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Item(val text: String)

fun safeCastElements(values: List<Any>) {
    for (item in values.mapNotNull { it as? Item }) {
        item.text.length
    }
}

fun <R : Any> extract(transform: () -> R?): R = requireNotNull(transform())

fun extractedLength(input: String?) = extract { input }.length

fun nullableMap(values: List<Any>) {
    for (item in values.map { it as? Item }) {
        item.text.length
        //~^ K12004 unsafe-call-on-nullable-map-element
    }
}
