//! tests: K10003 nullable-postponed-receiver-sam-bounds
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=6279911748ca74f7
//! language-version: 2.2
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Slot<T : Any> {
    fun offer(value: T?) {}
}

fun <T : Any> slot(block: Slot<T>.() -> Unit): T = error("no value")

fun builderLength(input: String?) = slot { offer(input) }.length

fun interface Producer<out R> {
    fun produce(): R
}

fun <R : Any> extract(producer: Producer<R?>): R = requireNotNull(producer.produce())

fun samLength(input: String?) = extract { input }.length

fun <T> definite(values: List<T>) = values.mapNotNull { it }.map { it.hashCode() }

fun <T> nonNullElements(values: List<T>): List<T & Any> = values.mapNotNull { it }
