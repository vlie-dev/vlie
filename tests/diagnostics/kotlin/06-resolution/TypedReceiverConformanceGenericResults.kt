//! verdict: kotlinc 2.5.0 accept h=0fe54c6c44624956
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: Use.kt =====
class Repl
fun Repl.exec(code: String): Any? = error(code)
@JvmName("execTyped") inline fun <reified T : Any> Repl.exec(code: String): T = error(code)
fun Repl.html(code: String): String {
    val res = exec<Map<String, String>>(code)
    val html = res["text/html"]
    return requireNotNull(html)
}
interface H { fun ok(x: Any): Boolean = true }
object Noop : H
open class Flowing : H { override fun ok(x: Any): Boolean = false }
class S { fun subscription(): Int = 1 }
fun loop() { for (hooks in listOf(Noop, Flowing())) { hooks.ok(S::subscription) } }
fun <T> reflect(constructor: kotlin.reflect.KFunction<T>): T =
    constructor.run { callBy(parameters.associateWith { null }) }
