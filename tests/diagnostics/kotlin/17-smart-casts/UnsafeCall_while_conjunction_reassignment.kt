//! verdict: kotlinc 2.4.20 accept h=5fa9573689ab708b
//! expect: none
//! tests: K12004 while-conjunction-reassignment
class Node(val parent: Node?)

fun stop(node: Node): Boolean = node.parent == null

fun find(start: Node): Node? {
    var current = start.parent
    while (current != null && !stop(current)) {
        current = current.parent
    }
    return current
}

fun singleCondition(start: Node): Node? {
    var current = start.parent
    while (current != null) {
        current = current.parent
    }
    return current
}

fun secondOperand(start: Node, keepGoing: Boolean): Node? {
    var current = start.parent
    while (keepGoing && current != null) {
        current = current.parent
    }
    return current
}

fun chainedConjunction(first: Node, second: Node): Node? {
    var current = first.parent
    var other = second.parent
    while (current != null && other != null && !stop(current)) {
        current = current.parent
        other = other.parent
    }
    return current
}

fun Node.extensionConjunction(): Node? {
    var current = parent
    while (current != null && !stop(current)) {
        current = current.parent
    }
    return current
}

fun negatedDisjunction(start: Node): Node? {
    var current = start.parent
    while (!(current == null || stop(current))) {
        current = current.parent
    }
    return current
}
