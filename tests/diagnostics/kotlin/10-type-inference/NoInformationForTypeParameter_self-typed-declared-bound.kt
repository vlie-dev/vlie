//! tests: K10003 self-typed-declared-bound
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=a4da73b6b86a65d3
// A class that bounds its own type parameter by itself promises a type, so a
// declared bound of it is enough to infer a type parameter by.
interface Node<N : Node<N>>
class Box<T>

interface Tree<N> {
    fun <T : N> box(): Box<T>
}

fun <T : Node<*>> node(): Box<T> = Box()
fun <T : Node<*>?> nullableNode(): Box<T> = Box()
fun <T : Enum<*>> constant(): Box<T> = Box()

fun use(tree: Tree<out Node<*>>, constants: Tree<out Enum<*>>) {
    val inferred: Box<Node<*>> = node()
    val first = node()
    val second = nullableNode()
    val third = constant()
    val fourth = tree.box()
    val fifth = constants.box()
}
