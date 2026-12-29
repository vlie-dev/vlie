//! tests: J08001 overriding-default-reached-on-a-longer-path
//! expect: none
//! from: pmd ASTModifierNode
//! verdict: javac 27.0.1.1 accept h=e1eac223c1c27a8d
interface NodeStream<T> {
    T get(int index);
}

interface Node {
    default NodeStream<? extends Node> ancestors() {
        return null;
    }
}

interface GenericNode<N extends GenericNode<N>> extends Node {
    @Override
    @SuppressWarnings("unchecked")
    default NodeStream<N> ancestors() {
        return (NodeStream<N>) Node.super.ancestors();
    }
}

abstract class AbstractNode<B extends AbstractNode<B, N>, N extends Node & GenericNode<N>>
        implements GenericNode<N> {}

interface ApexNode<T> extends GenericNode<ApexNode<?>> {}

interface AccessNode extends Node {}

abstract class AbstractApexNode extends AbstractNode<AbstractApexNode, ApexNode<?>>
        implements ApexNode<Void> {
    abstract static class Many<T extends Node> extends AbstractApexNode {}
}

final class ModifierNode extends AbstractApexNode.Many<Node> implements AccessNode {
    ApexNode<?> enclosing() {
        return ancestors().get(1);
    }
}
