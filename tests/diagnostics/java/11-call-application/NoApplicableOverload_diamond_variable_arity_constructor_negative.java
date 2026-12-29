//! tests: J11002 diamond-variable-arity-constructor
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4c070f5823d3331a
import java.util.Collection;

class Node {}

class Parameter extends Node {}

class NodeList<N extends Node> {
    NodeList() {}

    NodeList(Collection<N> nodes) {}

    @SafeVarargs
    NodeList(N... nodes) {}
}

class Lambda {
    Lambda(Object target, NodeList<Parameter> parameters, boolean enclosed) {}

    Lambda(Parameter parameter) {
        this(null, new NodeList<>(parameter), false);
    }

    Lambda(Parameter first, Parameter second) {
        this(null, new NodeList<>(first, second), false);
    }

    void run(Parameter parameter) {
        NodeList<Parameter> one = new NodeList<>(parameter);
    }
}
