//! verdict: kotlinc 2.4.20 reject h=369dbf4a9f49a6f6 UNRESOLVED_REFERENCE@75:12 UNRESOLVED_REFERENCE@81:12 UNRESOLVED_REFERENCE@86:40
// What casts or null checks `this` casts the receiver, as a type test does,
// and the fact holds in the lambdas and classes written under it.
open class Node {
    fun tag(): Int = 0
}
class Binary(val left: Node, val label: String?) : Node() {
    fun height(): Int = 1
}
interface Named {
    val name: String
}
class Box<T>(val content: T) : Node()

fun Node.afterCast(): Node {
    this as Binary
    height()
    return left
}

fun Node.afterRequire(): Node {
    require(this is Binary)
    height()
    return this.left
}

fun Node.afterElvis(): Node {
    this as? Binary ?: return this
    return left
}

fun Node?.afterNullCheck(): Int {
    if (this == null) return 0
    return tag() + this.tag()
}

fun Node.unrelatedInterface(): Int =
    if (this is Named) name.length + this.name.length + tag() else 0

fun Node.generic(): Any? = if (this is Box<*>) content else null

fun Node.inNestedBodies(): Int {
    if (this !is Binary) return 0
    val later = { left.tag() + height() }
    val held = object {
        fun read(): Int = left.tag() + height()
    }
    fun local(): Int = left.tag() + height()
    return later() + held.read() + local()
}

fun Node.propertyOfTheCastReceiver(): Int {
    if (this is Binary && label != null) return label.length + this.label.length
    if (this is Binary && this.label != null) return label.length
    return 0
}

open class Shape {
    fun measure(): Int {
        if (this is Circle && note != null) return note.length + this.note.length + grow()
        return 0
    }
}
class Circle(val note: String?) : Shape() {
    fun grow(): Int = 1
}

val Node.depth: Int
    get() = if (this is Binary) left.depth + height() else 0

fun Node.joinedBranches(flag: Boolean): Node {
    if (flag) {
        this as Binary
    }
    return left
        // ^ K06004 cast-on-one-path-only
}

fun Node.safeCastAlone(): Node {
    this as? Binary
    return left
        // ^ K06004 safe-cast-proves-nothing
}

fun Node.eitherCondition(flag: Boolean): Int {
    if (this is Binary || flag) return height()
                                    // ^ K06004 disjunction-proves-nothing
    return 0
}
