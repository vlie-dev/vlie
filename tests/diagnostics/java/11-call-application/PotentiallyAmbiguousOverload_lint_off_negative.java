//! tests: J11009 lint-off
//! expect: none
//! verdict: javac 25.0.5 accept h=506174b569a1749f
import java.util.function.Consumer;
import java.util.function.Function;

class Off {
    void m(Consumer<String> c) {}
    void m(Function<String, Integer> f) {}
}
