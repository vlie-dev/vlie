//! from: palatable-lambda/Tails.java
//! tests: J10002 nested-unfold-result
//! expect: none
//! verdict: javac 27.0.1.1 accept h=89e32039507246b9
import java.util.Collections;
import java.util.Map;
import java.util.Optional;
import java.util.function.BiFunction;
import java.util.function.Function;

abstract class NestedUnfoldResult {
    abstract <A> Iterable<A> append(A value, Iterable<A> source);
    abstract <A, B, C> Iterable<C> combine(BiFunction<? super A, ? super B, ? extends C> op,
                                           Iterable<A> left, Iterable<B> right);
    abstract <T, S> Iterable<T> generate(Function<? super S, Optional<Map.Entry<T, S>>> op, S start);
    abstract <A> Iterable<A> skip(int count, Iterable<A> input);

    <X> Iterable<Iterable<X>> run(Iterable<X> input) {
        return append(Collections.emptyList(), combine((value, index) -> value,
                generate(n -> Optional.of(Map.entry(skip(n, input), n + 1)), 0), input));
    }
}
