//! verdict: kotlinc 2.5.0 reject h=2b536e98e7c98cea UNRESOLVED_REFERENCE@29:13 OVERLOAD_RESOLUTION_AMBIGUITY@38:49
//! language-version: 2.4
//! api-version: 2.4
//! tests: K06004 nested-member-extension-field
//! tests: K06008 generic-nested-function-callback
//! tests: K11003 generic-java-callable-map-result
//! tests: K06004 same-named-threadlocal-extension
//! at: K46001@43:48 K46001@44:28 K46001@45:17
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.util.concurrent.Callable
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit.SECONDS
import kotlin.concurrent.getOrSet

class Registry {
    inner class FieldGroup {
        val names = mutableListOf<String>()
    }
    fun FieldGroup.field(value: () -> String) { names.add(value()) }
    fun group(block: FieldGroup.() -> Unit) { FieldGroup().block() }
}
fun configure(block: Registry.() -> Unit) = Registry().block()
fun names() = configure {
    group { field { "field" } }
}
fun wrongNames() = configure {
    group { missingField { "field" } } //~ K06004
}
fun <R> awaitTrigger(trigger: () -> R, callback: (triggered: () -> Unit) -> Unit): R {
    callback { }
    return trigger()
}
fun <R> triggered(trigger: () -> R): R = awaitTrigger(trigger) { done -> done() }
fun ambiguous(trigger: () -> Int, count: Int = 0): Int = trigger()
fun ambiguous(trigger: () -> Int, label: String = ""): Int = trigger()
fun invalidTriggered(trigger: () -> Int): Int = ambiguous(trigger) //~ K06008

fun <T> concurrently(read: (Int) -> T): List<T> {
    val pool = Executors.newFixedThreadPool(2)
    try {
        val reads = (0 until 2).map { index -> pool.submit(Callable { read(index) }) }
        return reads.map { it.get(1L, SECONDS) }
    } finally { pool.shutdownNow() }
}
class Storage { fun begin() {} }
private val transaction = ThreadLocal<Boolean>()
internal fun <T> Storage.transaction(block: Storage.() -> T): T {
    if (transaction.getOrSet { false }) return block()
    transaction.set(true)
    try { begin(); return block() } finally { transaction.set(false) }
}
