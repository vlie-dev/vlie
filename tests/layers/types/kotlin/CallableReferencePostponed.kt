package p

import kotlin.reflect.KFunction1

interface Node
class Box(val value: Int, var mutableValue: Int)
fun withDefault(x: Int, y: Int = 0): String = "$x:$y"
fun withVararg(vararg xs: Int): String = xs.size.toString()
fun nonTrail(vararg xs: Int, suffix: String): String = suffix
fun makeStr(): String = "text"
fun <T> combine(consume: (T) -> Int, produce: () -> T): Int = consume(produce())
private fun String.tr(block: Node.() -> Unit): Node = TODO()
private fun String.tr(f: KFunction1<Node, Sequence<Node>>) = f(TODO())
private fun Node.children(): Sequence<Node> = TODO()

fun test(list: List<String>, ints: List<Int>, s: String, code: String) {
    val lengths = list.map(String::length)
    val chars = ints.map(s::get)
    val defaulted = ints.map(::withDefault)
    val vararged = ints.map(::withVararg)
    val combined = combine({ it.length }, ::makeStr)
    val body = code.tr(Node::children)
    val firstChild = body.first()
    val readProp = Box::value
    val mutProp = Box::mutableValue
    val nonTrailRef = ::nonTrail
}
