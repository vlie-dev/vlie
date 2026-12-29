//! tests: J10002 exact-reference-outside-a-variables-bound
//! verdict: javac 27.0.1.1 reject h=947f46573a8b0f67 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@11:36 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@16:36
// `T` has only the members of its bound, `Object` when it declares none, so
// the exact reference `String::length` takes no `T` as its receiver (JLS
// 15.13.1, 18.2.1).
import java.util.List;
import java.util.stream.Stream;

class OutsideTheBound {
    static <T> Stream<Integer> unbounded(List<T> values) {
        return values.stream().map(String::length);
            // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J10002 exact-reference-outside-a-variables-bound
    }

    static <T extends Number> Stream<Integer> bounded(List<T> values) {
        return values.stream().map(String::length);
            // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J10002 exact-reference-outside-a-variables-bound
    }
}
