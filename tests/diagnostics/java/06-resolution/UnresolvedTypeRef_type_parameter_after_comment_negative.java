//! tests: J06007 type-parameter-after-comment
//! expect: none
//! from: pmd AbstractNode, checkstyle InputInvalidJavadocPosition
//! verdict: javac 27.0.1.1 accept h=79b960fd9a290d8b
interface Node {}

interface GenericNode<N> extends Node {
    N getParent();
}

abstract class AbstractNode<B extends AbstractNode<B, N>,
        // the comment belongs to the name's leading trivia
        N extends Node & GenericNode<N>> implements GenericNode<N> {
    private B parent;

    @Override
    public final N getParent() {
        return (N) parent;
    }
}

class Holder<X, /** documented */ Y extends X> {
    Y value;

    </** invalid */E extends String> Holder(E a, E b) {}
}
