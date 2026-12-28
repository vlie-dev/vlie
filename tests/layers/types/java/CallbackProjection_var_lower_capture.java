import java.util.*;

class A {
    static class Sink<T> { List<? super T> list() { return null; } }
    void m(Sink<?> sink) {
        // The lower bound of the returned wildcard is the receiver capture.
        var result = sink.list();
        Object read = result;
    }
}
