//! tests: J08001 lambda-result-call-joins-enclosing-call
//! verdict: javac 27.0.1.1 reject h=bc7645d278e0b471 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@27:28 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@31:34
// A lambda's result expressions each bound the function type's result
// (JLS 18.2.1), and a generic call among them is solved in the enclosing
// call's bound set: `flatMap`'s `R` takes `Resp` from `send(s)`, and
// `Flow.error`'s `K` meets it (micronaut's `ExecutionFlow` chains).
import java.util.function.Function;

interface Flow<T> {
    static <K> Flow<K> error(Throwable e) { return null; }

    <R> Flow<R> flatMap(Function<? super T, ? extends Flow<? extends R>> f);
}

class Resp { }

class LambdaResult {
    Flow<Resp> send(String s) { return null; }

    void m(Flow<String> connection, boolean failed) {
        var block = connection.flatMap(s -> {
            if (failed) {
                return Flow.error(new IllegalStateException());
            }
            return send(s);
        });
        String blockText = block;
//                         ^ J08001 lambda-result-call-joins-enclosing-call
        var conditional =
            connection.flatMap(s -> failed ? Flow.error(new IllegalStateException()) : send(s));
        String conditionalText = conditional;
//                               ^ J08001 lambda-result-call-joins-enclosing-call
    }
}
