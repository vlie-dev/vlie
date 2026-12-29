//! verdict: kotlinc 2.4.20 accept h=c6b7a1bbb8f91bc4
//! expect: none
class Box<T>(val value: T)
fun Box<String>.textLength(): Int = value.length

typealias Factory = () -> Box<String>
typealias SuspendFactory = suspend () -> Box<String>

fun <F : () -> Box<String>> F.boundLength(): Int = invoke().textLength()

fun <F : Factory> F.aliasBoundLength(): Int = invoke().textLength()

fun accept(factory: () -> Box<String>): Int = factory().textLength()

fun <F : Factory> F.passFactory(): Int = accept(this)

suspend fun (suspend () -> Box<String>).suspendLength(): Int = invoke().textLength()

suspend fun <F : SuspendFactory> F.suspendBoundLength(): Int = invoke().textLength()

fun <F : () -> Box<String>, G : F> G.transitiveLength(): Int = invoke().textLength()
