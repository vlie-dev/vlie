// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// The source of tests/fixtures/kotlin-overrides.jar, compiled with
// `kotlinc Overrides.kt -module-name overrides -d ../kotlin-overrides.jar`.
// Each `protected` member is declared after a `public` one of its name that
// an override of it must not take.
package lib.overrides

abstract class Base {
    open fun boxed(x: Int) {}
    protected open fun boxed(x: Int?) {}

    open fun primitive(x: Int?) {}
    protected open fun primitive(x: Int) {}

    open fun load(x: Int, y: String) {}
    protected open suspend fun load(x: Int) {}

    open val String.label: String get() = this
    protected open val label: String = ""

    open fun mix(n: Int, a: String, b: Long) {}
    context(a: String)
    protected open fun Int.mix(b: Long) {}

    open fun fill(x: IntArray) {}
    protected open fun fill(x: Array<*>) {}

    open fun drain(x: Array<String>) {}
    protected open fun drain(x: Array<in String>) {}

    open fun on(action: () -> Unit) {}
    protected open fun on(action: (String) -> Unit) {}
}

abstract class Cell<T> {
    open fun set(x: Long) {}
    protected open fun set(x: T) {}
}
