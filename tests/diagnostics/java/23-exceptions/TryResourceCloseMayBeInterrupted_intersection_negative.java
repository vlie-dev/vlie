//! tests: J23010 intersection-close-not-interruptible
//! expect: none
//! xlint: try
//! verdict: javac 27.0.1.1 accept h=fd7f9d3f36c949ef
import java.io.Closeable;

// Intersections whose most specific `close()` throws `IOException`, one
// `AutoCloseable` bound alone, and one bound that isn't an `AutoCloseable`
// but declares its own `close()`.
class Plain {
    public void close() {}
}

interface Runner {}

class NotInterrupted {
    <C extends Object & Closeable> C closeable(C c) {
        return c;
    }

    <C extends AutoCloseable & Closeable> C both(C c) {
        return c;
    }

    <C extends AutoCloseable> C single(C c) {
        return c;
    }

    <C extends Plain & AutoCloseable> C ownClose(C c) {
        return c;
    }

    <C extends Runner & Closeable> C runner(C c) {
        return c;
    }
}
