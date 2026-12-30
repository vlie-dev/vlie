//! from: palatable-lambda/IterateT.java
//! tests: J10002 nested-entry-callbacks
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5bcb7c89abe57ab8
import java.util.Map.Entry;
import java.util.Optional;
import java.util.function.BiFunction;
import java.util.function.Function;

abstract class NestedEntryCallbacks {
    abstract <A, B, C> Function<Entry<A, B>, C> unpack(
            BiFunction<? super A, ? super B, ? extends C> step);

    <T> Optional<T> run(Optional<Entry<Optional<Entry<T, T>>, T>> input,
                        BiFunction<T, T, T> combine) {
        return input.flatMap(unpack((rest, seed) ->
                rest.map(unpack((left, right) -> combine.apply(seed, combine.apply(left, right))))));
    }
}
