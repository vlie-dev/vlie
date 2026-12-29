//! verdict: kotlinc 2.4.20 reject h=f1309cee3dff75fd UNRESOLVED_REFERENCE@59:17 UNRESOLVED_REFERENCE_WRONG_RECEIVER@65:17 UNRESOLVED_REFERENCE@73:12
// A type check on `this` smart casts the receiver, both where a name reads it
// implicitly and where `this` is written. Outside the check it does not.
open class Node
class Binary(val left: Node) : Node() {
    fun height(): Int = 1
}
val Binary.isWide: Boolean get() = true
fun Binary.width(): Int = 2

fun Node.implicitInWhen(): Int =
    when (this) {
        is Binary -> left.implicitInWhen() + height() + width()
        else -> 0
    }

fun Node.explicitInWhen(): Int =
    when (this) {
        is Binary -> this.left.explicitInWhen() + this.height() + this.width()
        else -> 0
    }

fun Node.extensionProperty(): Boolean =
    when (this) {
        is Binary -> this.isWide && isWide
        else -> false
    }

fun Node.inIf(): Node {
    if (this is Binary) return left
    return this
}

fun Node.afterGuard(): Node {
    if (this !is Binary) return this
    this.height()
    return left
}

fun Node.inConjunction(): Boolean = this is Binary && left === this.left

fun inLambdaReceiver(node: Node) {
    with(node) {
        if (this is Binary) {
            left.inIf()
            this.height()
        }
    }
}

open class Shape {
    fun measure(): Int = if (this is Circle) radius + this.radius else 0
}
class Circle(val radius: Int) : Shape()

fun Node.implicitOutside(): Int =
    when (this) {
        is Binary -> 0
        else -> left.hashCode()
             // ^ K06004 implicit-receiver-outside-type-check
    }

fun Node.explicitOutside(): Boolean {
    if (this is Binary) return true
    return this.isWide
    //     ^ K06011 explicit-this-outside-type-check
}

fun Node.otherReceiver(other: Node): Int {
    with(other) {
        if (this is Binary) return height()
    }
    return height()
        // ^ K06004 check-on-inner-receiver-only
}
