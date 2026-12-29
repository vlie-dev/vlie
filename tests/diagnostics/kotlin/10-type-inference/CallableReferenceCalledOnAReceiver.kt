//! tests: K06004 member-reference-on-receiver
//! varies: only a reference to an extension function can be called on a receiver.
fun Int.repeated(text: String): String = text.repeat(this)

class Node {
    val plain: Int = 1

    fun member(text: String): String = text
}

fun extensionReference() = Int::repeated

fun onExtension(): String {
    val reference = Int::repeated
    val inferred = extensionReference()
    return 2.reference("a") + 2.inferred("b") + reference(1, "c")
}

fun onMember(node: Node): String {
    val reference = Node::member
    return node.reference("a")
    //     ^^^^^^^^^^^^^^^^^^^ K06004 member-reference-on-receiver
}

fun onProperty(node: Node): Int {
    val reference = Node::plain
    return node.reference()
    //     ^^^^^^^^^^^^^^^^ K06004 member-reference-on-receiver
}
