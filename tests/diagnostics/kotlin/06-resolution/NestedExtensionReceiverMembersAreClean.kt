//! verdict: kotlinc 2.4.20 accept h=9cf5ff255369e848
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package nestedext

import java.lang.reflect.Type

data class Box(val flag: Boolean)
fun Box.check(): Boolean = flag

fun Any.isStringEmpty(): Boolean = this is String && this.isEmpty()

fun Type.isPrimitiveClass(): Boolean = this is Class<*> && this.isPrimitive

// Top-level Redirect in the same package is shadowed by Http.Redirect inside Http.
class Redirect(val other: Int)

object Http {
    val url: Int = 0
    class Redirect(val url: String) {
        fun ping(): Int = 1
    }
    private fun Redirect.go(): String = url
    private fun Redirect.callPing(): Int = ping()
    fun run(r: Redirect): Int = r.go().length + r.callPing()
}

class Container<T> {
    class Entry<V>(val value: V)
    fun <U> Entry<U>.tag(extra: T): Pair<U, T> = Pair(value, extra)
    fun use(e: Entry<String>, t: T): Pair<String, T> = e.tag(t)
}

fun <U> Container.Entry<U>.extract(): U = value

fun useTopLevelExtensionRef(e: Container.Entry<String>): String {
    val ref = Container.Entry<String>::extract
    return ref(e)
}
