//! tests: J08009 unchecked-lambda-result-erases-the-invocation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e02fd063bda6e577
// `() -> (Fx) ev()` is compatible with `Supplier<? extends Pub<T>>` only by
// unchecked conversion, so `defer` is an unchecked invocation and its type is
// the erased `Fx`; the chain after it is raw, and the block lambda's `Object`
// results fit (JLS 15.12.2.6, 18.5.2.1; spring's `CacheAspectSupport`).
import java.util.function.Function;
import java.util.function.Supplier;

class UncheckedLambdaResultErasesTheInvocation {
    interface Pub<T> {}

    abstract static class Fx<T> implements Pub<T> {
        static <T> Fx<T> error(Throwable error) {
            return null;
        }

        static <T> Fx<T> defer(Supplier<? extends Pub<T>> supplier) {
            return null;
        }

        static <T> Fx<T> just(T value) {
            return null;
        }

        abstract Fx<T> switchIfEmpty(Pub<? extends T> alternative);

        abstract <E extends Throwable> Fx<T> onErrorResume(
                Class<E> type, Function<? super E, ? extends Pub<? extends T>> fallback);
    }

    Object ev() {
        return null;
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    Object chain() {
        return Fx.just("a")
                .switchIfEmpty(Fx.defer(() -> (Fx) ev()))
                .onErrorResume(RuntimeException.class, ex -> {
                    Object e = ev();
                    return (e != null ? e : Fx.error((RuntimeException) ex));
                });
    }
}
