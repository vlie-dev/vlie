//! tests: J08001 captures-meet-narrowed-and-nested-targets
//! expect: none
//! verdict: javac 27.0.1.1 accept h=74c6282a5be0634e
// A capture converts to its bound however the target's nullness was
// narrowed, here by a loop's `b != null`, since a Java type has none (JLS
// 4.1); and a diamond inside a generic call whose result meets the target
// infers from the target, past a capture its argument carries (JLS 18.5.2).
import java.util.function.Function;

class CapturedTargets {
    abstract static class Job<J extends Job<J, R>, R extends Run<J, R>> {
        R last() {
            return null;
        }
    }

    abstract static class Run<J extends Job<J, R>, R extends Run<J, R>> {
        R previous() {
            return null;
        }
    }

    static class Maybe<T> {}

    static final class OnErrorReturn<T> extends Maybe<T> {
        OnErrorReturn(Object source, Function<? super Throwable, ? extends T> supplier) {}
    }

    static <T> Maybe<T> onAssembly(Maybe<T> source) {
        return source;
    }

    void walk(Job<?, ?> job, Run<?, ?> run) {
        for (Run<?, ?> b = job.last(); b != null; b = b.previous()) {}
        while (run != null) {
            run = run.previous();
        }
    }

    <T> Maybe<T> onErrorReturn(Function<? super Throwable, ? extends T> itemSupplier) {
        return onAssembly(new OnErrorReturn<>(this, itemSupplier));
    }
}
