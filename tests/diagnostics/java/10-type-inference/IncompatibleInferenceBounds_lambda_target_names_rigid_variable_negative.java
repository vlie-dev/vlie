//! tests: J10002 lambda-target-names-rigid-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8a3b542969036c54
// A lambda whose target's result is the enclosing method's own type variable
// `U` is typed against that `U`: the body's capture of `? extends U` meets the
// `? extends U` result, never the `? super U` parameter, so `scanLeft` infers
// `U` consistently (vavr's `Collections.scanRight`).
import java.util.Iterator;
import java.util.function.BiFunction;
import java.util.function.Function;

class ScanRight {
    static <T, U, R extends Iterable<U>> R scanLeft(Iterable<? extends T> source, U zero,
            BiFunction<? super U, ? super T, ? extends U> operation, Function<Iterator<U>, R> finisher) {
        return null;
    }

    static <T, U, R extends Iterable<U>> R scanRight(Iterable<? extends T> source, U zero,
            BiFunction<? super T, ? super U, ? extends U> operation, Function<Iterator<U>, R> finisher) {
        return scanLeft(source, zero, (u, t) -> operation.apply(t, u), us -> finisher.apply(us));
    }

    static <T, U> U fold(Iterable<? extends T> source, U zero,
            BiFunction<? super U, ? super T, ? extends U> operation) {
        return zero;
    }

    static <T, U> U foldRight(Iterable<? extends T> source, U zero,
            BiFunction<? super T, ? super U, ? extends U> operation) {
        return fold(source, zero, (u, t) -> operation.apply(t, u));
    }
}
