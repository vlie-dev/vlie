//! tests: J23010 type-argument-close-throws-other
//! xlint: try
//! expect: none
//! verdict: javac 27.0.1.1 accept h=69cf5c0ada208732
import java.io.IOException;

class Resources {
    static class Generic<E extends Exception> implements AutoCloseable {
        public void close() throws E { }
    }

    void use() throws Exception {
        try (Generic<IOException> g = new Generic<>()) {
            g.hashCode();
        }
        try (Generic<RuntimeException> r = new Generic<>()) {
            r.hashCode();
        }
    }
}
