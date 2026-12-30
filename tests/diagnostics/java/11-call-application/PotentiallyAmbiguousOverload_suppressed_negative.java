//! tests: J11009 suppressed
//! expect: none
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=14537cd7c1dc28d2
import java.util.function.Consumer;
import java.util.function.Function;

@SuppressWarnings("overloads")
class OnClass {
    void m(Consumer<String> c) {}
    void m(Function<String, Integer> f) {}
}

class OnFirstMethod {
    @SuppressWarnings("overloads")
    void m(Consumer<String> c) {}
    void m(Function<String, Integer> f) {}
}

@SuppressWarnings("overloads")
class Outer {
    static class Nested {
        void m(Consumer<String> c) {}
        void m(Function<String, Integer> f) {}
    }
}

class Base {
    void m(Consumer<String> c) {}
}

class OwnSuppressed extends Base {
    @SuppressWarnings("overloads")
    void m(Function<String, Integer> f) {}
}
