//! tests: K06004 member-reference-on-receiver
//! varies: only a reference to an extension function can be called on a receiver.
//! verdict: kotlinc 2.4.20 reject h=1b02a3515ed843aa UNRESOLVED_REFERENCE@22:17 UNRESOLVED_REFERENCE@28:17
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
