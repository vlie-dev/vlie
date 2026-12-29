//! tests: J11002 functional-argument-result-shapes
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5cb966f61b317677
import java.util.concurrent.Callable;
import java.util.concurrent.Future;
import java.util.concurrent.atomic.AtomicInteger;

interface AsyncCallable<V> {
    Future<V> call() throws Exception;
}

class Task<V> {
    static <V> Task<V> create(AsyncCallable<V> callable) {
        return new Task<>();
    }

    static <V> Task<V> create(Callable<V> callable) {
        return new Task<>();
    }

    static <V> Task<V> create(Runnable runnable, V result) {
        return new Task<>();
    }
}

class Tasks {
    static void run(AtomicInteger counter) {
        Task<Integer> blocked = Task.create(() -> {
            try {
                Thread.sleep(1);
                throw new AssertionError();
            } catch (InterruptedException e) {
                throw e;
            } finally {
            }
        });
        Task<Integer> counted = Task.create(counter::incrementAndGet);
    }
}
