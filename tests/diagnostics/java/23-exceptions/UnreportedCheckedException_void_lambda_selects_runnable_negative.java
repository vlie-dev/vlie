//! tests: J23001 void-lambda-selects-runnable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1c5832f1d7597865
// A lambda with no parameters is explicitly typed, so it is pertinent to
// applicability, and an expression body of type `void` is compatible with no
// value result: `withLock(() -> match.set(..))` takes `withLock(Runnable)`,
// which throws nothing, not `withLock(Callable<V>)`, which throws
// `Exception` (JLS 15.12.2.2, 15.27.3, REQ-5812). jenkins's `Nodes.unload`
// is the shape.
import java.util.concurrent.Callable;
import java.util.concurrent.atomic.AtomicBoolean;

class Locks {
    static void withLock(Runnable runnable) {}

    static <V> V withLock(Callable<V> callable) throws Exception {
        return callable.call();
    }

    void unload(AtomicBoolean match, Object node, Object other) {
        withLock(() -> match.set(node == other));
    }
}
