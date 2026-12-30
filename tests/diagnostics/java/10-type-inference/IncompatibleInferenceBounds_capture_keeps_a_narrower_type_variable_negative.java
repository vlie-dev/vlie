//! tests: J10002 capture-keeps-a-narrower-type-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bf336c7a0a1c4824
import java.util.function.Function;

interface Node {}

interface Stream<T extends Node> {
    <R extends Node> Stream<R> flatMap(Function<? super T, ? extends Stream<? extends R>> mapper);

    Stream<T> cached();

    static <T extends Node, R extends Node> Stream<R> join(Stream<? extends T> upstream, Function<? super T, Stream<R>> aggregate) {
        return upstream.cached().flatMap(aggregate);
    }

    static <T extends Node, R extends Node> void each(Stream<? extends T> upstream, Function<? super T, Stream<R>> aggregate) {
        upstream.flatMap(aggregate);
    }
}
