//! tests: K06008 call-tower-review
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=8dfbb9c98f112120
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun header(sb: StringBuilder, text: String): Int = 1
class Page(private val header: StringBuilder.(String) -> Unit) {
    fun out(sb: StringBuilder) {
        val done: Unit = header(sb, "x")
        with(sb) { val implicit: Unit = header("x") }
    }
}
class Ctx
fun render(ctx: Ctx): Int = 1
fun values(ctx: Ctx, render: Ctx.() -> Unit) {
    val explicit: Unit = render(ctx)
    with(ctx) { val implicit: Unit = render() }
    val local: Ctx.() -> Unit = render
    val localExplicit: Unit = local(ctx)
}

enum class Choice { A, B, C }
fun library(s: String, t: String, a: Choice, b: Choice) {
    val x: String = maxOf(s, t)
    val y: String = minOf(s, t, "x")
    val z: Choice = maxOf(a, b, Choice.C)
    val w: Choice = minOf(a, b)
}

annotation class Table(val name: String = "")
fun Table(rows: List<String>): Int = rows.size
annotation class Marker
fun Marker(rows: List<String>): Int = rows.size
fun annotations() {
    val named: Table = Table(name = "users")
    val positional: Table = Table("users")
    val defaulted: Table = Table()
    val empty: Marker = Marker()
}

class Sink {
    fun <T> put(value: T): Int = 1
    fun put(value: Any?): String = "value"
}
fun nonGeneric(s: Sink) { val result: String = s.put("x") }

fun Item(value: Any): Int = 1
open class Base { class Inherited(val value: String) }
fun Inherited(value: Any): Int = 1
class Outer : Base() {
    class Item(val value: String)
    inner class Inner(val value: String)
    fun use() {
        val item: Item = Item("x")
        val inherited: Inherited = Inherited("x")
        val inner: Inner = Inner("x")
    }
}
fun Inner(value: Any): Int = 1

class Receiver { fun route(value: Int): Int = value }
fun captures() {
    fun pick(value: String): String = value
    fun pick(value: Any): Int = 1
    class Local(val value: String)
    fun Local(value: Any): Int = 1
    fun String.route(value: String): String = value
    fun String.route(value: Any): Int = 1
    fun Receiver.route(value: String): String = value
    val obj = object : Runnable {
        override fun run() {
            val a: String = pick("x")
            val b: Local = Local("x")
            val c: String = "receiver".route("x")
            val d: String = Receiver().route("x")
        }
    }
    class Runner {
        fun run() {
            val a: String = pick("x")
            val b: Local = Local("x")
            val c: String = "receiver".route("x")
            val d: String = Receiver().route("x")
        }
    }
}
