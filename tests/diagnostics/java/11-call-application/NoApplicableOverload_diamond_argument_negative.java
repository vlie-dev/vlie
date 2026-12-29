//! tests: J11002 diamond-argument
//! expect: none
//! verdict: javac 27.0.1.1 accept h=550aa0563dd82cff
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collection;
import java.util.stream.Collectors;

class Node {}

class Parameter extends Node {}

class Modifier extends Node {}

class NodeList<N extends Node> extends ArrayList<N> {
    NodeList() {}

    NodeList(Collection<N> nodes) {}
}

class Declaration {
    static <T extends Node> NodeList<T> add(NodeList<T> list, T node) {
        return list;
    }

    Declaration(Object target, NodeList<Modifier> modifiers, NodeList<Parameter> parameters) {}

    Declaration(Modifier... modifiers) {
        this(
                null,
                Arrays.stream(modifiers).collect(Collectors.toCollection(() -> new NodeList<>())),
                new NodeList<>());
    }

    void run(Parameter parameter) {
        NodeList<Parameter> parameters = add(new NodeList<>(), parameter);
    }
}
