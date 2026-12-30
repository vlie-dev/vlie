//! tests: J10002 capture-meets-an-unrelated-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=13fb963ea7d511ff
import java.util.function.Function;

class UnrelatedCaptureBound {
    interface Node {}

    interface Stream<T extends Node> {
        T head();

        <R extends Node> Stream<R> flatMap(Function<? super T, ? extends Stream<? extends R>> mapper);
    }

    <B> B first(Stream<? extends B> upstream) {
        return upstream.head();
    }

    <B, R extends Node> Stream<R> join(Stream<? extends B> upstream, Function<B, Stream<R>> mapper) {
        return upstream.flatMap(mapper);
    }
}
