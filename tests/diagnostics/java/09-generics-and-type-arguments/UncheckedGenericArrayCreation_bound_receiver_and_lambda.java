//! tests: J09016 bound-receiver-or-lambda-argument
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=da6d7feaa621e770 compiler.warn.unchecked.generic.array.creation@29:26 compiler.warn.unchecked.generic.array.creation@34:26 compiler.warn.unchecked.generic.array.creation@41:33
import java.util.Optional;
import java.util.function.Predicate;

interface HasParent<T> {
    @SuppressWarnings("unchecked")
    default <N> Optional<N> findAncestor(Class<N>... types) {
        return Optional.empty();
    }

    @SuppressWarnings("unchecked")
    default <N> Optional<N> findAncestor(Predicate<N> p, Class<N>... types) {
        return Optional.empty();
    }
}

interface Annotated<X> {}

class Node implements HasParent<Node> {}

class Unit extends Node {}

class Finds {
    // Condition: a call through a type variable, single-bounded and
    // intersection-bounded, has its bound's members.
    <T extends Node> void plain(T node) {
        node.findAncestor(Unit.class);
//                       ^ J09016 bound-receiver-or-lambda-argument
    }

    <T extends Node & Annotated<?>> void both(T node) {
        node.findAncestor(Unit.class).ifPresent(u -> {});
//                       ^ J09016 bound-receiver-or-lambda-argument
    }

    // Condition: a lambda argument doesn't keep selection from deciding the
    // one member that applies.
    boolean lambda(Node node, Node ancestor) {
        return node.findAncestor(n -> n == ancestor, Node.class).isPresent();
//                              ^ J09016 bound-receiver-or-lambda-argument
    }
}
