//! release: 25
//! tests: J30002 inferred-variable-type
//! xlint: deprecation
//! verdict: javac 25.0.5 accept h=c8ee484e7dfd6ef1 compiler.warn.has.been.deprecated@56:30 compiler.warn.has.been.deprecated@61:32 compiler.warn.has.been.deprecated@67:20
// ===== file: lib/Task.java =====
package lib;

@Deprecated
public interface Task<T> {
    void run(Complete<T> complete) throws Throwable;

    interface Complete<T> {
        boolean with(T value);
    }
}
// ===== file: lib/Tasks.java =====
package lib;

import java.util.function.Consumer;

@SuppressWarnings("deprecation")
public class Tasks {
    public static void each(Consumer<Task.Complete<String>> action) { }
}
// ===== file: Fut.java =====
// A lambda parameter whose inferred type is a member class of a deprecated
// class, `Task.Complete`, names the deprecated class too, because javac
// writes the type as a selection from its enclosing class, so the parameter
// is a use at its name. Calling a deprecated method of the same class is no
// use, and the deprecated methods' own signatures are exempt.
import java.util.concurrent.Executor;
import java.util.function.Consumer;
import lib.Task;
import lib.Tasks;

interface Fut<T> {
    Executor executor();

    void onComplete(Consumer<? super T> action);

    @Deprecated
    static <T> Fut<T> run(Task<? extends T> task) {
        return run(Runnable::run, task);
    }

    @Deprecated
    static <T> Fut<T> run(Executor executor, Task<? extends T> task) {
        return null;
    }

    static Fut<Void> run(Executor executor, Runnable unit) {
        return null;
    }

    static <T> Fut<T> of(Executor executor, T value) {
        return run(executor, complete -> complete.with(value));
//                           ^ J30002 inferred-variable-type
    }

    default Fut<T> orElse(Fut<? extends T> other) {
        return run(executor(), complete ->
//                             ^ J30002 inferred-variable-type
            onComplete(result -> complete.with(result)));
    }

    static void plain() {
        Tasks.each(complete -> complete.with("a"));
//                 ^ J30002 inferred-variable-type
    }
}
