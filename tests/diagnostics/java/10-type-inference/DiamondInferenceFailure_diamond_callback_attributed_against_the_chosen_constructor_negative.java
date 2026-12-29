//! tests: J10001 diamond-callback-attributed-against-the-chosen-constructor
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ced242f813aad82e
// A diamond is a generic method over its class's type parameters: the
// one-parameter callback makes only `Task(Function<String, T>)` applicable,
// and the check phase attributes it against that constructor, so `T` is
// `Integer` from `s.length()` and the method reference's `Integer::valueOf`
// (JLS 15.9.3, 18.5.2.2, REQ-5832).
import java.util.function.Function;
import java.util.function.Supplier;

class DiamondCallbackAttributedAgainstTheChosenConstructor {
    static class Task<T> {
        Task(Supplier<T> source) {}

        Task(Function<String, T> source) {}

        T get() {
            return null;
        }
    }

    int use() {
        var lengths = new Task<>(s -> s.length());
        var parsed = new Task<>(Integer::valueOf);
        return lengths.get().intValue() + parsed.get().intValue();
    }
}
