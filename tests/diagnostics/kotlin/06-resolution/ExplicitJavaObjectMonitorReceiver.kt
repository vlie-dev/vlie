//! verdict: kotlinc 2.5.0 accept h=5ac9d35e92082966
//! expect: none
//! tests: K06004 explicit-java-object-monitor
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

@file:Suppress("PLATFORM_CLASS_MAPPED_TO_KOTLIN")

class Tracker {
    private val lock = Object()
    fun await(ms: Long) = synchronized(lock) { lock.wait(ms) }
    fun signal() = synchronized(lock) { lock.notifyAll() }
    fun explicit(lock: java.lang.Object) = lock.notifyAll()
}

fun monitor() = Object()
fun notifyMonitor() = monitor().notifyAll()
fun <T> identity(value: T): T = value
fun notifyGeneric() = identity(Object()).notifyAll()
class DeclaredMonitor {
    private val lock: java.lang.Object = Object()
    fun signal() = lock.notifyAll()
    fun make(): java.lang.Object = Object()
    fun signalOther() = make().notifyAll()
}
