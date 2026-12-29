//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package nestedext

import java.lang.reflect.Type

data class Box(val flag: Boolean)
fun Box.check(): Boolean = flag

fun Any.isStringEmpty(): Boolean = this is String && this.isEmpty()

fun Type.isPrimitiveClass(): Boolean = this is Class<*> && this.isPrimitive

object Http {
    val url: Int = 0
    class Redirect(val url: String) {
        fun ping(): Int = 1
    }
    private fun Redirect.go(): String = url
    private fun Redirect.callPing(): Int = ping()
    fun run(r: Redirect): Int = r.go().length + r.callPing()
}
