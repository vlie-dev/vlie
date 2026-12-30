//! tests: J08001 exact-method-ref-enclosing-type-param
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a4fe71a1347a5b0f
import java.util.function.Function;
class Holder<D> {
    interface Given<T> {}
    static <T> Given<T> describe(Function<String, T> fn) { return null; }
    Given<D> build(Function<String, D> fn) {
        return describe(fn::apply);
    }
}
