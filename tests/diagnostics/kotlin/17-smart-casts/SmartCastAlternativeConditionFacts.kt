//! verdict: kotlinc 2.4.20 reject h=498404b1a6139b24 UNSAFE_CALL@27:52 UNSAFE_CALL@32:52 UNSAFE_CALL@48:72
open class Node { val next: Node? = null }
class Left : Node()
class Right : Node()

fun either(node: Node?): Node? {
    if (node is Left || node is Right) return node.next
    return null
}

fun neither(node: Node?): Node? {
    if (node !is Left && node !is Right) return null
    return node.next
}

fun nested(node: Node?, flag: Boolean): Node? {
    if ((node is Left && flag) || node is Right) return node.next
    return null
}

fun mixed(node: Node?): Node? {
    if (node is Left || node != null) return node.next
    return null
}

fun nullableAlternative(node: Node?): Node? {
    if (node is Left || node is Right?) return node.next //~ K12004 nullable-alternative
    return null
}

fun differentTargets(node: Node?, other: Node?): Node? {
    if (node is Left || other is Right) return node.next //~ K12004 different-targets
    return null
}

fun stop(node: Node): Boolean = node.next == null

fun conjunctionLoop(start: Node?): Node? {
    var current = start
    while (current != null && !stop(current)) {
        current = current.next
    }
    return current
}

fun writtenAfterTest(start: Node?): Node? {
    var current = start
    if (current is Left && run { current = null; true }) return current.next //~ K12004 written-after-test
    return null
}
