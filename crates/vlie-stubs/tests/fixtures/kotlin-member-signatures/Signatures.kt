// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// The source of tests/fixtures/kotlin-member-signatures.jar, compiled with
// `kotlinc Signatures.kt -module-name signatures -d ../kotlin-member-signatures.jar`.

@file:Suppress("INVISIBLE_MEMBER", "INVISIBLE_REFERENCE")

package lib

import kotlin.internal.LowPriorityInOverloadResolution

interface Left

interface Right

open class Base<A> {
    open fun <T : A> byClass(value: T) {}

    open fun <T> both(value: T) where T : Left, T : Right {}

    @JvmName("putNumbers")
    fun <T : Number> put(values: List<T>) {}
}

interface Named {
    fun name(): String

    fun <T : Comparable<T>> sorted(value: T): T
}

open class Titled {
    open fun name(): Any = ""
}

open class Forwarding(named: Named) : Titled(), Named by named

class Near

class Box {
    @LowPriorityInOverloadResolution
    fun open(value: Any): Near = Near()

    @LowPriorityInOverloadResolution
    fun each(block: (String) -> Unit): Near = Near()
}
