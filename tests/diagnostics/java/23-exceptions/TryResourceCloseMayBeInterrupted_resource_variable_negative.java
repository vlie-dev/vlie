//! tests: J23010 resource-close-not-interruptible
//! expect: none
//! xlint: try
//! verdict: javac 27.0.1.1 accept h=4b9db5a9715876d8
class Resources {
    static class Quiet implements AutoCloseable {
        public void close() { }
    }
    interface Generic<E extends Exception> extends AutoCloseable {
        void close() throws E;
    }

    void use(Generic<java.io.IOException> io, AutoCloseable plain) throws Exception {
        try (Quiet q = new Quiet()) {
            q.hashCode();
        }
        try (Generic<java.io.IOException> g = io) {
            g.hashCode();
        }
        try (AutoCloseable a = plain) {
            a.hashCode();
        }
    }
}
