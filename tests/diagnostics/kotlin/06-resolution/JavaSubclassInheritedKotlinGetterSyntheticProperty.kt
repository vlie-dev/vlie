//! verdict: kotlinc 2.4.20 reject h=1a2ee09f64390a42 INVISIBLE_REFERENCE@25:44 INVISIBLE_REFERENCE@25:56 INVISIBLE_REFERENCE@28:23 INVISIBLE_REFERENCE@29:23 INVISIBLE_REFERENCE@35:17 INVISIBLE_REFERENCE@36:17
// ===== file: repro/NodeBase.java =====
package repro;

public abstract class NodeBase {
    public abstract NodeBase getClone();
}
// ===== file: repro/CommutativeOperator.java =====
package repro;

public abstract class CommutativeOperator extends BinaryOperator {
    CommutativeOperator(NodeBase left, NodeBase right) {
        super(left, right);
    }
}
// ===== file: repro/Or.kt =====
package repro

abstract class BinaryOperator(private var left: NodeBase, private var right: NodeBase) : NodeBase() {
    fun getLeft() = left
    fun getRight() = right
}

class Or(left: NodeBase, right: NodeBase) : CommutativeOperator(left, right) {
    override fun getClone(): NodeBase = Or(left.clone, right.clone)

    fun useOther(other: Or) {
        val a = other.left
        val b = other.right
    }
}

class DirectOr(left: NodeBase, right: NodeBase) : BinaryOperator(left, right) {
    override fun getClone(): NodeBase {
        val l = left //~ K04002
        val r = right //~ K04002
        return DirectOr(l.clone, r.clone)
    }
}
