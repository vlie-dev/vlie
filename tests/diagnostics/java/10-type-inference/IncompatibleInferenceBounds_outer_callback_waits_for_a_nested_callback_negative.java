//! tests: J10002 outer-callback-waits-for-a-nested-callback
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d2eaee16a839039b
// `t -> t.length()` takes `T`, which `make`'s `U` equals, and `U` is the
// output of `make`'s own callback: across the whole inference context the
// nested callback goes first, so `T` is `String` when the outer one is
// attributed, never `Object` (JLS 18.5.2.2, REQ-5832).
import java.util.List;
import java.util.function.Consumer;
import java.util.function.Function;

class OuterCallbackWaitsForANestedCallback {
    static <T> void outer(List<T> values, Consumer<T> action) {}

    static <U> List<U> make(Function<Integer, U> mapper) {
        return null;
    }

    void use() {
        outer(make(i -> "x" + i), t -> t.length());
    }
}
