//! tests: J08015 autocloseable-resources
//! expect: none
//! verdict: javac 27.0.1.1 accept h=885cfb47f58d6751
import java.io.IOException;
import java.io.StringReader;

class Session {
    static final class Handle implements AutoCloseable {
        @Override
        public void close() {
        }
    }

    void run() throws IOException {
        try (StringReader reader = new StringReader("abc"); Handle handle = new Handle()) {
            System.out.println(reader.read() + handle.hashCode());
        }
        Handle shared = new Handle();
        try (shared) {
            System.out.println(shared.hashCode());
        }
    }
}
