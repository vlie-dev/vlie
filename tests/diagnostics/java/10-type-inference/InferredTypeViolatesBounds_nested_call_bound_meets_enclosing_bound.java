//! tests: J10003 nested-call-bound-meets-enclosing-bound
//! verdict: javac 27.0.1.1 reject h=7a2614a1998d59b8 compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.method)@20:9
// A generic call in argument position solves with the enclosing call (JLS
// 18.5.2): `num`'s `T extends Number` takes `Integer` from its argument and
// `String` from `assertThat`'s `List<String>`, which no type below `Number`
// meets, so the enclosing call reports what javac reports as
// `cant.apply.symbol` with `incompatible.bounds`.
import java.util.List;

class NestedBound {
    interface Matcher<T> {}

    static <T> void assertThat(T actual, Matcher<? super T> matcher) {}

    static <T extends Number> Matcher<Iterable<? extends T>> num(T item) {
        return null;
    }

    void run(List<String> strings) {
        assertThat(strings, num(1));
//      ^ J10003 nested-call-bound-meets-enclosing-bound
    }
}
