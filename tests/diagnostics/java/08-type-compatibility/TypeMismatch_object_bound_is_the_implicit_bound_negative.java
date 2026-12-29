//! tests: J08001 object-bound-is-the-implicit-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9c723ba94deb05b7
import java.util.function.Function;
import java.util.function.Supplier;

interface Either<L, R> {
    static <L extends Object, R extends Object> Either<L, R> left(L left) { return null; }
}

interface Opt<T> {
    static <T> Opt<T> none() { return null; }

    default <U> U fold(Supplier<? extends U> ifNone, Function<? super T, ? extends U> f) { return null; }

    static void use() {
        Either<String, Integer> left = Opt.<Integer>none().fold(() -> Either.left("Empty"), ignore -> null);
    }
}
