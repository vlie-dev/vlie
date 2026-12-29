//! tests: J10003 nested-call-bound-meets-enclosing-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ce76488e4e818a0d
// The near miss: the enclosing call's `List<Integer>` and the nested call's
// `Integer` meet below `Number`, so the joint solve is consistent.
import java.util.List;

class NestedBoundHolds {
    interface Matcher<T> {}

    static <T> void assertThat(T actual, Matcher<? super T> matcher) {}

    static <T extends Number> Matcher<Iterable<? extends T>> num(T item) {
        return null;
    }

    static <T> Matcher<Iterable<? extends T>> one(T item) {
        return null;
    }

    void run(List<Integer> ints, List<String> strings) {
        assertThat(ints, num(1));
        assertThat(strings, one(1));
    }
}
