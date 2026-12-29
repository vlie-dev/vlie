//! tests: J11004 generic-call-as-variable-arity-element
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2c3a0dd4716bcb58
// A generic call passed in a variable-arity position is no array, so it is
// typed against the element type (JLS 15.12.2.4): `List.of(1, 2, 3)` for
// `assertResult(T...)` with `T` a `List<Object>` is a `List<Object>`, alone
// and beside another element (rxjava's `StreamableCollectorTest`).
import java.util.List;

class GenericElement {
    abstract static class Base<T, U extends Base<T, U>> {
        @SafeVarargs
        public final U assertResult(T... values) {
            return null;
        }
    }

    static final class TestSub<T> extends Base<T, TestSub<T>> {}

    void run(TestSub<List<Object>> ts, List<Integer> ints) {
        ts.assertResult(List.of(1, 2, 3));
        ts.assertResult(List.copyOf(ints));
        ts.assertResult(List.of(1), List.of(2, 3));
    }
}
