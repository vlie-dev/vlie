//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e2cf8e8c91c9d33f UNNECESSARY_SAFE_CALL@55:35
// A non-null value of `x?.f()` proves that `x` isn't null, whichever way the
// code learns that the value isn't null, and one of `x?.y` that `x.y` isn't.
open class Base
class Sub : Base() {
    fun only(): Int = 1
}

class Node(val next: Node?, val name: String?, val base: Base?)
class Box(var name: String?)

fun asserted(x: String?): Int {
    x?.lowercase()!!
    return x.length
}

fun required(n: Node?): Int {
    requireNotNull(n?.name)
    return n.name.length
}

fun elvis(n: Node?): Int {
    n?.next?.name ?: return 0
    return n.next.name.length
}

fun compared(x: String?): Int = if (x?.lowercase() != null) x.length else 0
fun conjunction(n: Node?): Boolean = n?.name != null && n.name.length > 0
fun disjunction(n: Node?): Boolean = n?.name == null || n.name.length > 0
fun literal(n: Node?): Int = if (n?.name == "a") n.name.length else 0

fun tested(n: Node?): Int = if (n?.base is Sub) n.base.only() else 0
fun testedCall(x: String?): Int = if (x?.compareTo("") is Int) x.length else 0

fun cast(n: Node?): Int {
    n?.base as Sub
    return n.base.only()
}

fun entries(n: Node?): Int = when (n?.name) {
    null -> 0
    "a" -> n.name.length
    else -> n.name.length + 1
}

fun typeEntry(n: Node?): Int = when (n?.base) {
    is Sub -> n.base.only()
    else -> 0
}

// The value of `b?.name` stays nullable, so no smart cast of the mutable
// `name` is needed to pass it on.
fun mutable(b: Box?) {
    if (b?.name != null) println(b?.name)
}
