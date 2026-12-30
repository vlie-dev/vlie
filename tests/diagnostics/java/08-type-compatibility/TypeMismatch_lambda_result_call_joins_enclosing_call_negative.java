//! tests: J08001 lambda-result-call-joins-enclosing-call-types
//! expect: none
//! verdict: javac 27.0.1.1 accept h=746c00db006c598d
// The joint solve gives the chain the type javac infers, so the next
// lambda's parameter has `Resp`'s members, and a lambda whose every result
// is a generic call, or that returns `null` beside one, still fits.
import java.util.function.Function;

interface Flow<T> {
    static <K> Flow<K> error(Throwable e) { return null; }

    static <K> Flow<K> just(K value) { return null; }

    <R> Flow<R> flatMap(Function<? super T, ? extends Flow<? extends R>> f);
}

class Resp {
    int code() { return 0; }
}

class LambdaResultTypes {
    Flow<Resp> send(String s) { return null; }

    void m(Flow<String> connection, boolean failed) {
        Flow<Integer> codes = connection.flatMap(s -> {
            if (failed) {
                return Flow.error(new IllegalStateException());
            }
            return send(s);
        }).flatMap(resp -> Flow.just(resp.code()));
        Flow<Integer> lengths = connection.flatMap(s -> {
            if (failed) {
                return null;
            }
            return Flow.just(s.length());
        });
        Flow<Resp> responses =
            connection.flatMap(s -> failed ? Flow.error(new IllegalStateException()) : send(s));
    }
}
