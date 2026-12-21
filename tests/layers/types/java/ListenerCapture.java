import java.util.concurrent.ExecutorService;
import java.util.function.Function;

class CapturedVoidReference {
    interface Listener<T> { void done(); }
    <T> void install(Function<Listener<? super T>, Listener<T>> fn) {}

    void run(ExecutorService pool) {
        this.<String>install(listener -> new Listener<String>() {
            public void done() { pool.submit(listener::done); }
        });
    }
}
