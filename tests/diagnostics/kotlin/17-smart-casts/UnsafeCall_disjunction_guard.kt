//! verdict: kotlinc 2.4.20 reject h=0c52ab78770d6284 UNSAFE_CALL@9:26 UNSAFE_CALL@18:27 UNSAFE_CALL@29:19
class Node(val parent: Node?)

fun stop(node: Node): Boolean = node.parent == null

fun disjunctionGuard(start: Node, flag: Boolean): Node? {
    var current = start.parent
    while (current != null || flag) {
        current = current.parent //~ K12004 disjunction-guard
    }
    return current
}

fun readAfterReassignment(start: Node): Node? {
    var current = start.parent
    while (current != null && !stop(current)) {
        current = current.parent
        val next = current.parent //~ K12004 after-reassignment
        current = next
    }
    return current
}

fun readAfterLoopExit(start: Node): Node? {
    var current = start.parent
    while (current != null && !stop(current)) {
        current = current.parent
    }
    return current.parent //~ K12004 after-loop-exit
}
