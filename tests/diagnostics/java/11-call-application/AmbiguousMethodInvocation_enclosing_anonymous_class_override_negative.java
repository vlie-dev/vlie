//! tests: J11006 enclosing-anonymous-class-override
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8afa0fef2d9933a6
// An unqualified call in an anonymous class nested in another anonymous
// class is invoked on that enclosing anonymous class when it has the method
// (JLS 15.12.1), whose type arguments its supertypes then take, so its own
// `successors(N)` and the `Graph<N>.successors(N)` it overrides are one
// signature, not two overloads (REQ-5811). guava's `AbstractNetwork.asGraph`
// is the shape.
import java.util.AbstractSet;
import java.util.Iterator;
import java.util.Set;

class Networks {
    interface Graph<N> {
        Set<N> successors(N node);
    }

    abstract static class AbstractGraph<N> implements Graph<N> {}

    abstract static class Network<N> {
        abstract Set<N> successors(N node);

        Graph<N> asGraph() {
            return new AbstractGraph<N>() {
                @Override
                public Set<N> successors(N node) {
                    return Network.this.successors(node);
                }

                Set<Object> edges() {
                    return new AbstractSet<Object>() {
                        @Override
                        public Iterator<Object> iterator() {
                            return null;
                        }

                        @Override
                        public int size() {
                            return 0;
                        }

                        @SuppressWarnings("unchecked")
                        @Override
                        public boolean contains(Object o) {
                            return successors((N) o).contains(o);
                        }
                    };
                }
            };
        }
    }
}
