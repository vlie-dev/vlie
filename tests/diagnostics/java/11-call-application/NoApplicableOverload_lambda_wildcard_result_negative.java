//! tests: J11002 lambda-wildcard-result
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4187c7f43b7c0491
import java.util.function.Function;
import java.util.function.Supplier;

class LambdaWildcardResult {
    static <T> void supply(Supplier<Class<T>> s) {}

    static void supply(String s) {}

    static <A, B> void map(Function<A, Class<B>> f) {}

    static void map(String s) {}

    static <A, B> void mapWithArg(A a, Function<A, Class<B>> f) {}

    static void mapWithArg(int a, String s) {}

    static <T extends Number> void supplyNumber(Supplier<Class<T>> s) {}

    static void supplyNumber(String s) {}

    interface Future<T> {
        <U> Future<U> compose(Function<T, Future<U>> mapper);

        <U> Future<U> compose(Function<T, Future<U>> onOk, Function<Throwable, Future<U>> onErr);
    }

    interface Publisher<T> {}

    interface Connection {}

    interface ConnectionFactory {
        Publisher<? extends Connection> create();
    }

    static <T> Publisher<T> defer(Supplier<? extends Publisher<T>> supplier) {
        return null;
    }

    static <D> void usingWhen(
            Publisher<D> resource,
            Function<? super D, ? extends Publisher<?>> body,
            Function<? super D, ? extends Publisher<?>> cleanup) {}

    static <D> void usingWhen(Publisher<D> resource, String label) {}

    static void valid(
            Class<?> unbounded,
            Class<? extends Integer> bounded,
            Future<String> future,
            Function<String, Future<?>> handler,
            ConnectionFactory factory) {
        supply(() -> unbounded);
        supply(() -> bounded);
        supplyNumber(() -> bounded);
        map(x -> unbounded);
        map(x -> bounded);
        mapWithArg(1, x -> unbounded);
        mapWithArg(1, x -> bounded);
        future.compose(handler::apply);
        usingWhen(defer(factory::create), c -> null, c -> null);
    }
}
