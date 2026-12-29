//! xlint: try
//! verdict: javac 27.0.1.1 accept h=01e6abbd3cd47e2d compiler.warn.try.resource.throws.interrupted.exc@9:44
class Resources {
    static class Generic<E extends Exception> implements AutoCloseable {
        public void close() throws E { }
    }

    void use() throws Exception {
        try (Generic<InterruptedException> g = new Generic<>()) {
            //                             ^ J23010 type-argument-close-throws-interrupted
            g.hashCode();
        }
    }
}
