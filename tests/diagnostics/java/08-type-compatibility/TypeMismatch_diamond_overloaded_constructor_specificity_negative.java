//! expect: none
//! tests: J08001 diamond-infers-from-selected-constructor
//! verdict: javac 27.0.1.1 accept h=de393fe03b49dbd8
// Near miss: under JLS 15.9.3 and 18.5.4, each constructor of a generic class
// instantiated with `<>` is treated as an independent synthetic generic method
// with its own type parameters, so a more specific constructor declared later
// beats a less specific `(V)` constructor declared earlier, and overloaded
// generic/varargs/functional diamond constructors select without wildcard
// erasure ambiguity.
import java.util.List;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CompletionStage;
import java.util.function.BinaryOperator;
import java.util.function.Supplier;

class DiamondOverloadedCtorSpecificityOk {
    static class Wrapper<V> {
        private final V value;

        Wrapper(V value) {
            this.value = value;
        }

        Wrapper(CompletionStage<V> stage) {
            this.value = null;
        }

        Wrapper(CompletableFuture<V> future) {
            this.value = null;
        }

        V get() {
            return value;
        }
    }

    static class Reduced<T> {
        @SafeVarargs
        Reduced(BinaryOperator<T> fn, T... items) {}

        Reduced(BinaryOperator<T> fn, Iterable<T> items) {}
    }

    static class SingletonSupplier<T> {
        SingletonSupplier(T instance, Supplier<T> defaultSupplier) {}

        SingletonSupplier(Supplier<T> instanceSupplier, Supplier<T> defaultSupplier) {}
    }

    void test(CompletableFuture<String> cf, CompletionStage<String> cs, Supplier<String> sup) {
        Wrapper<String> w1 = new Wrapper<>(cf);
        Wrapper<String> w2 = new Wrapper<>(cs);
        Wrapper<String> w3 = new Wrapper<>("direct");
        var w4 = new Wrapper<>(cf);
        String s = w4.get();

        Reduced<Integer> r1 = new Reduced<>(Integer::max, 1, 2, 3);
        Reduced<Integer> r2 = new Reduced<>(Integer::max, List.of(1, 2, 3));
        Reduced<Integer> r3 = new Reduced<>(Integer::max, 1);

        SingletonSupplier<String> ss1 = new SingletonSupplier<>(sup, sup);
        SingletonSupplier<String> ss2 = new SingletonSupplier<>("val", sup);
    }
}
