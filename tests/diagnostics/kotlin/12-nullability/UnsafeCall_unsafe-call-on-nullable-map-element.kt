//! language-version: 2.2
//! verdict: kotlinc 2.4.20 reject h=654b79ca9bd8064f UNSAFE_CALL@20:13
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
