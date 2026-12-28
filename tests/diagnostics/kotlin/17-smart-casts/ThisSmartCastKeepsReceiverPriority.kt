//! verdict: kotlinc 2.4.20 reject h=f81d4fbc4246136e UNRESOLVED_REFERENCE@73:34 INITIALIZER_TYPE_MISMATCH@83:28
// A smart cast on an outer receiver keeps its place among the receivers: a
// nearer one still answers a name it has, and a label casts only its own.
open class Node
class Binary(val left: Node) : Node() {
    fun height(): Int = 1
    fun only(): Int = 2
    val width: Int = 3
}
class Other {
    fun height(): String = ""
    val width: String = ""
}
open class Named {
    fun height(): String = ""
    val width: String = ""
}

fun Node.objectLiteral(): Any {
    if (this !is Binary) return 0
    return object {
        fun height(): String = ""
        val width: String = ""
        fun read(): String = height() + width + this.height()
        fun outer(): Int = only() + this@objectLiteral.height()
    }
}

fun Node.inheritingLiteral(): Any {
    if (this !is Binary) return 0
    return object : Named() {
        fun read(): String = height() + width
        fun outer(): Int = only()
    }
}

fun Node.lambdaReceiver(other: Other): Int {
    if (this !is Binary) return 0
    with(other) {
        val text: String = height() + width
    }
    return with(other) { only() }
}

class Holder {
    fun height(): String = ""
    val width: String = ""

    fun Node.memberExtension(): Int {
        if (this !is Binary) return 0
        val own: Int = height() + width
        val held: String = this@Holder.height()
        return own
    }
}

fun Node.labeledOuter(other: Node): Node {
    with(other) {
        if (this@labeledOuter is Binary) {
            val own: Int = this@labeledOuter.height() + only()
            this@labeledOuter.left
        }
    }
    return this
}

fun Node.labeledInner(other: Node): Node {
    with(other) {
        if (this@with is Binary) {
            left
            this.left
        }
        return this@labeledInner.left
            // ^ K06004 check-on-inner-label-only
    }
}

fun Node.nearerWins(): Any {
    if (this !is Binary) return 0
    return object {
        fun height(): String = ""
        fun read() {
            val wrong: Int = height()
                          // ^ K08001 nearer-member-wins
        }
    }
}
