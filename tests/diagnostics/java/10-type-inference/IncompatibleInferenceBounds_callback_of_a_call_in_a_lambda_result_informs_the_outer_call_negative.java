//! tests: J10002 callback-of-a-call-in-a-lambda-result-informs-the-outer-call
//! expect: none
//! verdict: javac 27.0.1.1 accept h=94c1dc2081a8937e
// `make(i -> s + i)` is the first callback's result, and its own callback
// waits in the outer invocation's context: it is attributed in the same
// order as the outer callbacks, so its `String` reaches `T` through `U`
// before `t -> t.length()` is attributed (JLS 18.5.2.2, REQ-5832).
import java.util.List;
import java.util.function.Consumer;
import java.util.function.Function;

class CallbackOfACallInALambdaResultInformsTheOuterCall {
    static <T> void run(Function<String, List<T>> source, Consumer<T> action) {}

    static <U> List<U> make(Function<Integer, U> mapper) {
        return null;
    }

    void use() {
        run(s -> make(i -> s + i), t -> t.length());
    }
}
