//! tests: J10001 mutually-f-bounded-capture-chain
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9f90a5f42d4d57a5
// Each of three parameters is bounded by a type that names all three, so the
// bound of one capture reaches another capture's bound through a third, and
// each still names the final captures (JLS 5.1.10). A wildcard's own bound
// meets such a declared bound without losing them.
class MutualCaptureChain {
    interface Node<N extends Node<N, E, G>, E extends Edge<N, E, G>, G extends Graph<N, E, G>> {}

    interface Edge<N extends Node<N, E, G>, E extends Edge<N, E, G>, G extends Graph<N, E, G>> {}

    interface Graph<N extends Node<N, E, G>, E extends Edge<N, E, G>, G extends Graph<N, E, G>> {}

    interface Named {}

    static class Walker<N extends Node<N, E, G>, E extends Edge<N, E, G>, G extends Graph<N, E, G>> {
        Walker(Graph<N, E, G> graph) {}
    }

    Walker<?, ?, ?> unbounded(Graph<?, ?, ?> graph) {
        return new Walker<>(graph);
    }

    Walker<?, ?, ?> bounded(Graph<? extends Named, ?, ?> graph) {
        return new Walker<>(graph);
    }
}
