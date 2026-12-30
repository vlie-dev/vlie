//! tests: J09017 inferred-formal-takes-raw
//! xlint: unchecked
//! expect: none
//! verdict: javac 27.0.1.1 accept h=347ed06f40745fc1
import java.util.List;
import java.util.Objects;

@SuppressWarnings("rawtypes")
class Calls {
    class X<T> {}

    <T> void pair(X<T> x, T t) {}

    <T> T same(T a, T b) {
        return a;
    }

    void run(List raw, X rawX) {
        Object a = Objects.requireNonNull(raw);
        pair(new X<X>(), rawX);
        Object b = same(raw, raw);
        pair(new X<Object>(), rawX);
    }
}
