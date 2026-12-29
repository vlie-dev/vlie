//! tests: J11006 zero-parameter-lambda-result-rules-out-an-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f75f32476520445e
import java.util.Arrays;
import java.util.function.Supplier;

interface Seq<T> {
    Seq<T> orElse(Iterable<? extends T> other);

    Seq<T> orElse(Supplier<? extends Iterable<? extends T>> supplier);

    static void use(Seq<Integer> seq) {
        seq.orElse(() -> Arrays.asList(1, 2));
    }
}
