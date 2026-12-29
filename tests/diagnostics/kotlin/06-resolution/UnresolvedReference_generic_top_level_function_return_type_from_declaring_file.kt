//! verdict: kotlinc 2.4.20 accept h=d410eda9ffc4d4d2
//! tests: K06004 generic-top-level-function-return-type-from-declaring-file
//! expect: none
// ===== file: x/Node.kt =====
package x

class Node {
    fun xOnly(): Int = 1
}
// ===== file: y/Node.kt =====
package y

class Node {
    fun yOnly(): Int = 2
}
// ===== file: m/A.kt =====
package m

import x.Node

fun <T> mk(t: T): Node = Node()
// ===== file: m/B.kt =====
package m

import y.Node

// A generic top-level function's `Node` is the one its own file imports.
fun use(): Int = mk(1).xOnly()

fun other(n: Node): Int = n.yOnly()
