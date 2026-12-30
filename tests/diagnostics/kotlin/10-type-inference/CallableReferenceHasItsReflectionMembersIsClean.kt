//! tests: K06004 reflection-member
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=6fe47c80f6fdae11 RETURN_VALUE_NOT_USED_COERCION@22:64
import kotlin.reflect.KProperty

class Link(val source: String) {
    operator fun getValue(owner: Any?, property: KProperty<*>): Int = source.length

    operator fun setValue(owner: Any?, property: KProperty<*>, value: Int) {}
}

class Node {
    var children by Link("children")
    val plain: Int = 1
    var mutable: Int = 1
}

fun describe(index: Int): String = "$index"

fun delegateOf(node: Node): Any? = Node::children.getDelegate(node)

fun castDelegate(node: Node): String = (Node::children.apply { name }.getDelegate(node) as Link).source

fun readThroughLocal(node: Node): Int {
    val property = Node::plain
    return property.get(node) + property(node)
}

fun writeThroughBound(node: Node) {
    node::mutable.set(3)
}

fun ofFunction(): String {
    val function = ::describe
    return function(1) + function.name + ::describe.invoke(2)
}

fun inferred() = Node::plain

fun readInferred(node: Node): Int = inferred().get(node)

fun throughTypeParameter(node: Node): Int = with(Node::plain) { get(node) }

fun throughLambdaResult(node: Node): Int = run { Node::plain }.get(node)

fun stillAFunction(nodes: List<Node>): List<Int> {
    val property = Node::plain
    val functions: List<(Node) -> Int> = listOf(property, Node::mutable)
    return nodes.map(property) + nodes.map(functions[0])
}
