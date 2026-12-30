//! tests: J11002 inexact-method-reference-meets-only-its-arity
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f11b267f88911cc0
import java.util.function.BiFunction;
import java.util.function.Function;

class Pair<A, B> {
    A first() { return null; }

    B second() { return null; }

    Pair<A, B> second(B value, B other) { return this; }

    interface Entries<K, V> {
        <K2, V2> Entries<K2, V2> map(BiFunction<? super K, ? super V, Pair<K2, V2>> mapper);

        <U> Iterable<U> map(Function<? super Pair<K, V>, ? extends U> mapper);

        default Iterable<V> values() {
            return map(Pair::second);
        }
    }
}
