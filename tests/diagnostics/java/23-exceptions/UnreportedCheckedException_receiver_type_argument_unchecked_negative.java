//! tests: J23001 receiver-type-argument-unchecked-or-caught
//! expect: none
//! verdict: javac 27.0.1.1 accept h=271dc860b8cb0649
import java.io.IOException;

class Closers {
    static class Generic<E extends Exception> {
        void close() throws E { }
    }

    void use(Generic<RuntimeException> r, Generic<IOException> g) {
        r.close();
        try {
            g.close();
        } catch (IOException e) {
        }
    }
}
