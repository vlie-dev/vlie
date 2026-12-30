//! verdict: kotlinc 2.4.20 accept h=ca0efb66a6a8c28f
//! tests: K06008 call-tower-priority
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: explicit/Explicit.kt =====
package explicit

fun pick(value: Any): String = "explicit"
fun String.route(value: Int): String = "explicit"
class Build(val value: Any)
class Factory(val value: String)
fun Factory(value: Any): Int = 1

// ===== file: wildcard/Wildcard.kt =====
package wildcard

fun pick(value: String): Int = 1
fun String.route(value: String): String = value
fun Build(value: String): Int = 1

// ===== file: use/Use.kt =====
package use

import explicit.pick
import explicit.route
//~^ K50001
import explicit.Build
import wildcard.*

class Receiver {
    fun choose(vararg values: String): String = "member"
}
fun Receiver.choose(value: String): Int = 1

fun specific(value: String): String = value
fun specific(vararg values: String): Int = 1
fun defaulted(value: String, extra: Int = 0): Int = extra
fun defaulted(value: String): String = value
class Outer { class Nested(val value: String) }

fun test(receiver: Receiver) {
    val member: String = receiver.choose("value")
    val imported: String = pick("value")
    val applicableExtension: String = "receiver".route("value")
    fun pick(value: Any): Boolean = true
    val local: Boolean = pick("value")
    val constructed: Build = Build("value")
    val qualified: explicit.Factory = explicit.Factory("value")
    val nested: Outer.Nested = Outer.Nested("value")
    val fixed: String = specific("value")
    val noDefault: String = defaulted("value")
    fun select(value: String): String = value
    fun select(value: Any): Int = 1
    val localOverload: String = select("value")
}

fun localConstructors() {
    class Build(val value: String) { fun onlyLocal(): String = value }
    val local: String = Build("value").onlyLocal()
}

fun localExtensions() {
    fun String.route(value: String): String = value
    fun String.route(value: Any): Int = 1
    val specific: String = "receiver".route("value")
}

fun nestedLocals(condition: Boolean) {
    fun select(value: String): Int = 1
    if (condition) {
        fun select(value: Any): String = "inner"
        val selected: String = select("value")
    }
}
