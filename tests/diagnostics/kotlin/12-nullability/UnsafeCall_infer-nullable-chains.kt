//! verdict: kotlinc 2.4.20 accept h=ebb1dd2f7e5c22be
//! tests: K12004 infer-nullable-chains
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
