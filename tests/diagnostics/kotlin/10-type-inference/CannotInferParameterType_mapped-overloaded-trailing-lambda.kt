//! verdict: kotlinc 2.4.20 accept h=17e8cd7a1143d2e8
//! tests: K10006 mapped-overloaded-trailing-lambda
//! expect: none
// Overloaded Kotlin calls with omitted defaults, reordered named arguments,
// and non-trailing varargs compare projected argument-order parameter types
// for disagreement suppression, so shared callback targets stay available
// and distinct callback targets do not leak across overloads.

fun <R> pick(x: Int, extra: Int = 0, block: (String) -> R): R = block("a")
fun <R> pick(x: String, extra: String = "", block: (String) -> R): R = block(x)

fun <R> pickAny(x: Any, extra: Int = 0, block: (String) -> R): R = block("a")
fun <R> pickAny(x: String, extra: String = "", block: (String) -> R): R = block(x)

fun <R> collect(vararg xs: Int, block: (String) -> R): R = block("a")
fun <R> collect(vararg xs: String, block: (String) -> R): R = block(xs[0])

open class BaseSelector {
    fun <R> inheritedPick(x: String, block: (String) -> R): R = block(x)
}

class Selector : BaseSelector() {
    fun <R> select(x: Int, tag: String = "", block: (Int) -> R): R = block(x)
    fun <R> select(x: String, block: (String) -> R): R = block(x)

    fun <R> agree(x: Any, tag: String = "", block: (String) -> R): R = block("a")
    fun <R> agree(x: Int, block: (String) -> R): R = block("b")

    fun <R> inheritedPick(x: Int, tag: String = "", block: (String) -> R): R = block("a")
}

class ExtReceiver(val label: String)

fun <R> ExtReceiver.extPick(x: Any, tag: String = "", block: (String) -> R): R = block(label)
fun <R> ExtReceiver.extPick(x: Int, block: (String) -> R): R = block(label)

class Choice {
    val value: Int
    constructor(x: Any, tag: String = "", block: (String) -> Int) {
        value = block(x.toString())
    }
    constructor(x: Int, block: (String) -> Int) {
        value = block(x.toString())
    }
}

fun use(selector: Selector, receiver: ExtReceiver): Int {
    val a = pick(1) { it.length }
    val b = pick("hi") { it.length }
    val c = pickAny("hi") { it.length }
    val d = collect(1, 2) { it.length }
    val e = collect("a", "b") { it.length }
    val f = selector.select(1) { it + 1 }
    val g = selector.select("hi") { it.length }
    val h = selector.agree(1) { it.length }
    val i = selector.inheritedPick(1) { it.length }
    val j = selector.inheritedPick("hi") { it.length }
    val k = receiver.extPick(1) { it.length }
    val l = Choice(1) { it.length }.value
    val m = listOf("a", "bb").joinToString(separator = ",") { it.length.toString() }.length
    val typed: Int = a + b + c + d + e + f + g + h + i + j + k + l + m
    return typed
}
