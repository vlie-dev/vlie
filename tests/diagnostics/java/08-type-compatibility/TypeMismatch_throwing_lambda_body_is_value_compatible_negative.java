//! tests: J08001 throwing-lambda-body-is-value-compatible
//! expect: none
//! verdict: javac 27.0.1.1 accept h=88d82729afac894e
import java.util.function.BiFunction;
import java.util.function.Function;
import java.util.function.Supplier;

interface Either<L, R> {
    static <L, R> Either<L, R> right(R right) { return null; }
}

class Opt<T> {
    T fold(T zero, BiFunction<? super T, ? super T, ? extends T> combine) { return null; }

    <U> U fold(Supplier<? extends U> ifNone, Function<? super T, ? extends U> f) { return null; }

    static void use(Opt<Integer> some) {
        Either<String, Integer> byReference = some.fold(() -> {
            throw new AssertionError("empty");
        }, Either::right);
        Either<String, Integer> byLambda = some.fold(() -> {
            throw new AssertionError("empty");
        }, value -> Either.right(value));
    }
}
