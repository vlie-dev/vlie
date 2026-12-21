//! expect: none
class Node(val value: Int, val next: Node?)

fun safeAccessChain(n: Node?): Int? = n?.next?.value

fun notNullAssert(n: Node?): Int {
    return n!!.value
}

fun elvisChain(n: Node?): Int {
    return n?.value ?: 0
}

fun elvisNested(n: Node?): Node {
    return n ?: Node(0, null)
}
