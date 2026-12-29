//! tests: J08001 get-class-reference-takes-the-qualifier-erasure
//! expect: none
//! verdict: javac 27.0.1.1 accept h=87de49c8079ab2f8
// A method reference to `getClass` returns `Class<? extends` the erasure of
// its qualifier's type `>`, as a `getClass()` call does (JLS 4.3.2, 15.13.2),
// so javaparser's `nodes.stream().map(Node::getClass)` collects into a
// `List<Class<? extends Node>>`.
import java.util.List;
import java.util.function.Function;
import java.util.function.Supplier;
import java.util.stream.Collectors;
import java.util.stream.Stream;

class Node {}

class Probe<T> {
    List<Class<? extends Node>> unbound(List<Node> nodes) {
        return nodes.stream().map(Node::getClass).collect(Collectors.toList());
    }

    List<Class<? extends Node>> bound(Node node) {
        return Stream.generate(node::getClass).limit(1).collect(Collectors.toList());
    }

    void targets(Node node, Probe<String> other) {
        Function<Node, Class<? extends Node>> unbound = Node::getClass;
        Supplier<Class<? extends Node>> bound = node::getClass;
        Supplier<Class<? extends Probe>> self = this::getClass;
        Supplier<Class<? extends Probe>> generic = other::getClass;
    }
}
